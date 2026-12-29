//! Fixed-origin GET only. Neither redirects nor automatic retries are
//! allowed. Never forward the provider response body or errors to a worker.
use super::{
    Result, Transfer, invalid, now_ms,
    wire::{Provider, Report, Selection},
};
use reqwest::{
    Client, Request, StatusCode,
    header::{self, HeaderValue},
};
use serde_json::Value;
use std::time::Duration;
use zeroize::Zeroizing;

const MAX_BODY: usize = 1024 * 1024;
type Read<T> = std::result::Result<T, &'static str>;

pub(super) fn validate_key(provider: Provider, key: &str) -> Result<()> {
    let prefix = match provider {
        Provider::Openai => "sk-admin-",
        Provider::Anthropic => "sk-ant-admin01-",
    };
    let payload = key.strip_prefix(prefix).ok_or_else(invalid)?;
    if !(8..=498).contains(&payload.len())
        || !payload
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err(invalid());
    }
    Ok(())
}

fn build(client: &Client, selection: &Selection, key: &str, page: Option<&str>) -> Result<Request> {
    validate_key(selection.provider, key)?;
    let mut builder = client
        .get(selection.url(page)?)
        .header(
            header::USER_AGENT,
            concat!("Taomni/", env!("CARGO_PKG_VERSION")),
        )
        .header(header::ACCEPT, "application/json")
        .header(header::ACCEPT_ENCODING, "identity")
        .header(header::CACHE_CONTROL, "no-store");
    let (name, mut value) = match selection.provider {
        Provider::Openai => {
            let bearer = Zeroizing::new(format!("Bearer {key}"));
            (
                "authorization",
                HeaderValue::from_str(&bearer).map_err(|_| invalid())?,
            )
        }
        Provider::Anthropic => {
            builder = builder
                .header("anthropic-beta", "analytics-usage-cost-2026-08-24")
                .header("anthropic-version", "2026-10-21");
            (
                "x-api-key",
                HeaderValue::from_str(key).map_err(|_| invalid())?,
            )
        }
    };
    value.set_sensitive(true);
    builder.header(name, value).build().map_err(|_| invalid())
}

fn verify_headers(
    status: StatusCode,
    headers: &header::HeaderMap,
    received: usize,
) -> Read<Option<usize>> {
    match status.as_u16() {
        200 => {}
        401 | 403 => return Err("permission"),
        429 => return Err("limited"),
        407 => return Err("route"),
        _ => return Err("service"),
    }
    if headers.get_all(header::CONTENT_TYPE).iter().count() != 1
        || !headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"))
        || headers.contains_key(header::CONTENT_RANGE)
        || headers
            .get_all(header::CONTENT_ENCODING)
            .iter()
            .any(|v| !v.as_bytes().eq_ignore_ascii_case(b"identity"))
        || headers.get_all(header::CONTENT_LENGTH).iter().count() > 1
        || (headers.contains_key(header::CONTENT_LENGTH)
            && headers.contains_key(header::TRANSFER_ENCODING))
    {
        return Err("invalid");
    }
    headers
        .get(header::CONTENT_LENGTH)
        .map(|v| {
            let raw = v.to_str().map_err(|_| "invalid")?;
            if !raw.bytes().all(|b| b.is_ascii_digit()) {
                return Err("invalid");
            }
            let added = raw.parse::<usize>().map_err(|_| "invalid")?;
            received
                .checked_add(added)
                .filter(|&n| added > 0 && n <= MAX_BODY)
                .ok_or("invalid")
        })
        .transpose()
}

fn check(op: &Transfer) -> Read<()> {
    if op.stop.is_cancelled() {
        return Err("cancelled");
    }
    let host = op.owner.upgrade().ok_or("cancelled")?;
    if host.capture_request_epoch(super::COMMAND).ok() != Some(op.epoch) {
        return Err("cancelled");
    }
    op.route.check().map_err(|_| "route")
}

async fn fetch(op: &Transfer, key: &str) -> Read<Value> {
    let mut report = Report::default();
    let mut page = None;
    let mut received = 0usize;
    loop {
        let request =
            build(&op.route.client, &op.selection, key, page.as_deref()).map_err(|_| "invalid")?;
        check(op)?;
        let mut response = op
            .route
            .client
            .execute(request)
            .await
            .map_err(|_| "route")?;
        let total = verify_headers(response.status(), response.headers(), received)?;
        op.update(|job| job.total = total)
            .map_err(|_| "cancelled")?;
        let mut bytes = Zeroizing::new(Vec::new());
        while let Some(chunk) = response.chunk().await.map_err(|_| "route")? {
            received = received
                .checked_add(chunk.len())
                .filter(|&n| n <= total.unwrap_or(MAX_BODY))
                .ok_or("invalid")?;
            bytes.extend_from_slice(&chunk);
            op.update(|job| job.bytes = received)
                .map_err(|_| "cancelled")?;
        }
        if total.is_some_and(|size| size != received) {
            return Err("invalid");
        }
        check(op)?;
        page = report
            .accept(&op.selection, &bytes, now_ms())
            .map_err(|_| "invalid")?;
        op.update(|job| {
            job.pages += 1;
            if page.is_some() {
                job.total = None;
            }
        })
        .map_err(|_| "cancelled")?;
        if page.is_none() {
            break;
        }
    }
    report.summary(&op.selection).map_err(|_| "invalid")
}

async fn watch(op: &Transfer) -> &'static str {
    loop {
        tokio::time::sleep(Duration::from_millis(200)).await;
        if let Err(reason) = check(op) {
            return reason;
        }
    }
}

pub(super) async fn run(op: Transfer, key: Zeroizing<String>) {
    let result = tokio::select! {
        biased;
        _=op.stop.cancelled()=>Err("cancelled"),
        _=tokio::time::sleep(Duration::from_secs(45))=>Err("timeout"),
        reason=watch(&op)=>Err(reason),
        result=fetch(&op,&key)=>result,
    };
    drop(key);
    op.finish(result);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn r212_cost_requests_pin_origin_scope_units_and_credential_channel() {
        let client = Client::builder()
            .no_proxy()
            .https_only(true)
            .build()
            .unwrap();
        for (provider, project, token, host, path) in [
            (
                "openai",
                "proj_demo",
                "sk-admin-unit_only",
                "api.openai.com",
                "/v1/organization/costs",
            ),
            (
                "anthropic",
                "wrkspc_demo",
                "sk-ant-admin01-unit_only",
                "api.anthropic.com",
                "/v1/organizations/analytics/cost",
            ),
        ] {
            let plan: Selection =
                serde_json::from_value(json!({"provider":provider,"project":project,
                "startMs":1796083200000i64,"endMs":1796169600000i64}))
                .unwrap();
            plan.validate(1796170000000).unwrap();
            let req = build(&client, &plan, token, Some("page=&secret")).unwrap();
            let url = req.url();
            assert_eq!(url.scheme(), "https");
            assert_eq!(url.host_str(), Some(host));
            assert_eq!(url.path(), path);
            assert_eq!(req.method(), reqwest::Method::GET);
            assert!(req.body().is_none());
            assert!(!url.as_str().contains(token));
            let args: std::collections::BTreeMap<_, _> = url.query_pairs().collect();
            assert_eq!(args["page"], "page=&secret");
            let headers = req.headers();
            if provider == "openai" {
                assert_eq!(args["project_ids"], project);
                assert_eq!(args["group_by"], "project_id");
                assert_eq!(args["start_time"], "1796083200");
                assert_eq!(headers["authorization"], "Bearer sk-admin-unit_only");
                assert!(headers["authorization"].is_sensitive());
                assert!(!headers.contains_key("x-api-key"));
                assert!(build(&client, &plan, "sk-ant-admin01-unit_only", None).is_err());
            } else {
                assert_eq!(args["workspace_ids[]"], project);
                assert_eq!(args["group_by[]"], "workspace_id");
                assert_eq!(args["starting_at"], "2026-12-01T00:00:00Z");
                assert_eq!(headers["x-api-key"], token);
                assert!(headers["x-api-key"].is_sensitive());
                assert!(!headers.contains_key("authorization"));
                assert!(build(&client, &plan, "sk-admin-unit_only", None).is_err());
            }
            assert!(build(&client, &plan, "sk-admin-header\nignored", None).is_err());
        }
    }

    #[test]
    fn r212_cost_transport_rejects_partial_mixed_oversize_and_redirected_bodies() {
        let mut headers = header::HeaderMap::new();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        );
        assert_eq!(verify_headers(StatusCode::OK, &headers, 0), Ok(None));
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from_static("100"));
        assert_eq!(verify_headers(StatusCode::OK, &headers, 50), Ok(Some(150)));
        assert_eq!(
            verify_headers(StatusCode::OK, &headers, MAX_BODY - 99),
            Err("invalid")
        );
        for (status, reason) in [
            (403, "permission"),
            (302, "service"),
            (206, "service"),
            (429, "limited"),
            (407, "route"),
        ] {
            assert_eq!(
                verify_headers(StatusCode::from_u16(status).unwrap(), &headers, 0),
                Err(reason)
            );
        }
        for (name, value) in [
            (header::TRANSFER_ENCODING, "chunked"),
            (header::CONTENT_RANGE, "bytes 0-1/2"),
            (header::CONTENT_ENCODING, "gzip"),
            (header::CONTENT_TYPE, "text/html"),
            (header::CONTENT_LENGTH, "20"),
        ] {
            let mut altered = headers.clone();
            altered.append(name, HeaderValue::from_static(value));
            assert!(verify_headers(StatusCode::OK, &altered, 0).is_err());
        }
    }
}
