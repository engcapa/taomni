//! Read only explicit retry instructions from the approved upstream. A
//! bucket reset is not a retry instruction and zero capacity is not a bill.
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Copy, Clone, PartialEq, Eq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::orchestration::model_gateway) enum Kind {
    Unknown,
    ResourceQuota,
    Quota,
    Rate,
}

#[derive(Clone)]
pub(in crate::orchestration::model_gateway) struct Signal {
    pub(super) at: i64,
    pub(super) after: Option<i64>,
}

fn single<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?.to_str().ok()?;
    if values.next().is_some() || value.len() > 64 || value.trim() != value {
        return None;
    }
    Some(value)
}

fn number(raw: &str) -> Option<i64> {
    if !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<i64>().ok().filter(|v| *v > 0)
}

fn delay(headers: &HeaderMap, responses: bool, now: i64) -> Option<i64> {
    if responses && headers.contains_key("retry-after-ms") {
        return now.checked_add(number(single(headers, "retry-after-ms")?)?);
    }
    standard_delay(headers, responses, now)
}

fn standard_delay(headers: &HeaderMap, allow_date: bool, now: i64) -> Option<i64> {
    let value = single(headers, "retry-after")?;
    if let Some(seconds) = number(value) {
        return now.checked_add(seconds.checked_mul(1000)?);
    }
    if !allow_date || !value.ends_with(" GMT") {
        return None;
    }
    let date = chrono::DateTime::parse_from_rfc2822(value).ok()?;
    let rendered = date.format("%a, %d %b %Y %H:%M:%S GMT").to_string();
    (rendered == value).then_some(date.timestamp_millis())
}

// HTTP 503 can carry seconds or an HTTP-date on every endpoint. For
// Responses, a second explicit millisecond delay cannot shorten that wait.
pub(super) fn service_delay(headers: &HeaderMap, responses: bool, now: i64) -> Option<i64> {
    let bounded = |at: &i64| *at > now && at.checked_sub(now).is_some_and(|v| v <= 31 * 86_400_000);
    let standard = standard_delay(headers, true, now).filter(bounded);
    if responses && headers.contains_key("retry-after-ms") {
        standard.max(delay(headers, true, now).filter(bounded))
    } else {
        standard
    }
}

impl Signal {
    pub(in crate::orchestration::model_gateway) fn read(
        headers: &HeaderMap,
        responses: bool,
        now: i64,
    ) -> Self {
        let after = delay(headers, responses, now)
            .filter(|at| *at > now && at.checked_sub(now).is_some_and(|v| v <= 31 * 86_400_000));
        Self { at: now, after }
    }
}

pub(super) fn classify(body: &[u8], responses: bool) -> Kind {
    #[derive(Deserialize)]
    struct Reply {
        error: Detail,
    }
    #[derive(Deserialize)]
    struct Detail {
        #[serde(rename = "type")]
        name: Option<String>,
        code: Option<String>,
        details: Option<Details>,
    }
    #[derive(Deserialize)]
    struct Details {
        error_code: Option<String>,
    }
    let Ok(Reply { error }) = serde_json::from_slice::<Reply>(body) else {
        return Kind::Unknown;
    };
    let code = error.code.as_deref();
    let name = error.name.as_deref();
    if responses {
        match (code, name) {
            (
                Some(
                    "insufficient_quota"
                    | "credit_balance_exhausted"
                    | "organization_spend_limit_exceeded"
                    | "project_spend_limit_exceeded"
                    | "api_key_spend_limit_exceeded"
                    | "organization_usage_limit_exceeded",
                ),
                _,
            )
            | (_, Some("insufficient_quota")) => Kind::Quota,
            (Some("rate_limit_exceeded"), _)
            | (None | Some("slow_down"), Some("rate_limit_error")) => Kind::Rate,
            _ => Kind::Unknown,
        }
    } else {
        let detail = error.details.as_ref().and_then(|v| v.error_code.as_deref());
        match (code, name, detail) {
            (_, _, Some("enforced_spend_limit_reached")) | (_, Some("billing_error"), _) => {
                Kind::Quota
            }
            (
                None,
                Some("rate_limit_error"),
                None | Some("schema_compilation_rate_limit_exceeded"),
            ) => Kind::Rate,
            _ => Kind::Unknown,
        }
    }
}

pub(in crate::orchestration::model_gateway) async fn reason(
    response: &mut reqwest::Response,
    responses: bool,
) -> Kind {
    body(response)
        .await
        .as_deref()
        .map_or(Kind::Unknown, |bytes| classify(bytes, responses))
}

// Both paths use the same byte limit, MIME check and deadline. The
// response is never logged, forwarded, or deserialized as an API success.
pub(super) async fn body(response: &mut reqwest::Response) -> Option<zeroize::Zeroizing<Vec<u8>>> {
    const MAX: usize = 16 * 1024;
    if response.headers().contains_key("content-encoding")
        || single(response.headers(), "content-type")
            .is_none_or(|s| s.split(';').next() != Some("application/json"))
        || response
            .content_length()
            .is_some_and(|size| size > MAX as u64)
    {
        return None;
    }
    let read = async {
        let mut buf = zeroize::Zeroizing::new(Vec::new());
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) if buf.len() + chunk.len() <= MAX => buf.extend_from_slice(&chunk),
                Ok(None) => return Some(buf),
                _ => return None,
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(2), read)
        .await
        .ok()
        .flatten()
}
