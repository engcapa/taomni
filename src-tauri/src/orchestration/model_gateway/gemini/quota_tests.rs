//! In-memory HTTP responses on the same accepted Gemini operation as a
//! production relay. No network, real credential, or separate process.
use super::*;

fn reply(status: u16, body: String) -> reqwest::Response {
    axum::http::Response::builder()
        .status(status)
        .header("content-type", "application/json; charset=UTF-8")
        .header("retry-after", "1")
        .body(body)
        .unwrap()
        .into()
}

fn account(f: &Fixture) -> Value {
    accounts::execute(
        &f.owner,
        "main",
        f.state.epoch,
        serde_json::from_value(json!({"provider":GOOGLE,"generation":"g"})).unwrap(),
    )
    .unwrap()
}

fn details() -> String {
    json!({"error":{"code":429,"status":"RESOURCE_EXHAUSTED",
    "message":"PRIVATE-GOOGLE-PROJECT",
    "details":[
        {"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"123.000000001s"},
        {"@type":"type.googleapis.com/google.rpc.QuotaFailure",
         "violations":[{"quotaMetric":"PRIVATE-QUOTA-METRIC","quotaValue":"10"}]}
    ]}})
    .to_string()
}

#[tokio::test]
async fn r1031_429_publishes_one_failure_and_only_a_bounded_quota_hint_without_billing_or_retry() {
    let f = bound().await;
    let (registration, mut receipt) = accept(&f).await;
    let mut response = reply(429, details());
    relay::google_limit(&mut receipt, &mut response)
        .await
        .unwrap();
    assert!(
        relay::google_limit(&mut receipt, &mut response)
            .await
            .is_err()
    );
    drop(registration);
    let view = account(&f);
    let limit = &view["items"][0]["limit"];
    assert_eq!(limit["cause"], "resourceQuota");
    assert_eq!(limit["phase"], "waiting");
    assert_eq!(limit["source"], "generateContent");
    assert!(
        limit["retryAtMs"].as_i64().unwrap() - limit["observedAtMs"].as_i64().unwrap() >= 123001
    );
    assert_eq!(f.call("main", Value::Null).unwrap()["status"], "failed");
    assert!(review::request(f.state.clone(), projected(message()).unwrap()).is_err());
    let s = f.owner.store_guard().unwrap();
    assert!(
        s.conn
            .query_row(
                "SELECT (SELECT count(*) FROM effects WHERE kind='model.request')=1
             AND EXISTS(SELECT 1 FROM effects WHERE kind='model.request' AND state='failed')
             AND NOT EXISTS(SELECT 1 FROM gemini_response_usage)
             AND EXISTS(SELECT 1 FROM budget_reservations WHERE dispatch_id=?1 AND state='reserved')
             AND NOT EXISTS(SELECT 1 FROM settings WHERE value_json LIKE '%PRIVATE-%')
             AND NOT EXISTS(SELECT 1 FROM events WHERE projection_json LIKE '%PRIVATE-%')",
                [&f.state.dispatch],
                |r| r.get::<_, bool>(0),
            )
            .unwrap()
    );
    assert!(!view.to_string().contains("PRIVATE-"));
}

#[tokio::test]
async fn r1031_truncated_encoded_ambiguous_and_oversized_errors_keep_the_original_header_hold() {
    for case in 0..5 {
        let f = bound().await;
        let (registration, mut receipt) = accept(&f).await;
        let mut response = reply(
            429,
            match case {
                0 => details() + " ",
                1 => details() + &" ".repeat(16 * 1024),
                2 => "{".to_owned(),
                _ => details(),
            },
        );
        match case {
            0 => {
                response
                    .headers_mut()
                    .insert("content-encoding", HeaderValue::from_static("gzip"));
            }
            3 => {
                response
                    .headers_mut()
                    .append("content-type", HeaderValue::from_static("text/plain"));
            }
            4 => {
                response.headers_mut().remove("content-type");
            }
            _ => (),
        }
        relay::google_limit(&mut receipt, &mut response)
            .await
            .unwrap();
        drop(registration);
        let view = account(&f);
        let limit = &view["items"][0]["limit"];
        assert_eq!(limit["cause"], "unknown");
        assert_eq!(
            limit["retryAtMs"].as_i64().unwrap() - limit["observedAtMs"].as_i64().unwrap(),
            1000
        );
        assert!(review::request(f.state.clone(), projected(message()).unwrap()).is_err());
    }
}

#[tokio::test]
async fn r1031_a_status_inside_a_success_body_cannot_impersonate_an_actual_http_limit() {
    let f = bound().await;
    let (registration, mut receipt) = accept(&f).await;
    for code in [200, 400, 503] {
        assert!(
            relay::google_limit(&mut receipt, &mut reply(code, details()))
                .await
                .is_err()
        );
        assert!(account(&f)["items"][0]["limit"].is_null());
    }
    receipt.finalize("failed").unwrap();
    drop(registration);
    assert_eq!(f.call("main", Value::Null).unwrap()["status"], "failed");
}
