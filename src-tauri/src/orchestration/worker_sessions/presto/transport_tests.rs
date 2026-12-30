use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::json;

fn target() -> Target {
    serde_json::from_value(super::super::example()).unwrap()
}
#[tokio::test]
async fn r1116_presto_every_post_preserves_original_auth_scope_timeout_and_transaction() {
    let t = target();
    let password = "synthetic-login:material";
    let (tx, w) = (Uuid::new_v4(), Uuid::new_v4());
    for query in [
        Query::Begin,
        Query::Attest,
        Query::Columns,
        Query::Rollback,
        Query::Released,
    ] {
        let transaction = (query != Query::Begin).then_some(tx);
        let r = request(&t, Step::Start(query, transaction, w), password).unwrap();
        assert_eq!(r.uri().to_string(), "/v1/statement");
        assert_eq!(r.headers()["host"], "presto.invalid:8443");
        assert_eq!(r.method(), Method::POST);
        assert_eq!(r.headers()["x-presto-user"], "ps_reader");
        assert_eq!(r.headers()["x-presto-catalog"], "sandbox");
        assert_eq!(r.headers()["x-presto-schema"], "geometry");
        assert_eq!(
            r.headers()["x-presto-session"],
            "query_max_run_time=6s,query_max_execution_time=5s"
        );
        let expected = if matches!(query, Query::Begin | Query::Released) {
            "NONE".to_owned()
        } else {
            tx.to_string()
        };
        assert_eq!(r.headers()["x-presto-transaction-id"], expected.as_str());
        assert!(r.headers()["authorization"].is_sensitive());
        assert!(
            !r.headers()
                .keys()
                .any(|k| k.as_str().starts_with("x-trino-")
                    || matches!(
                        k.as_str(),
                        "proxy-authorization"
                            | "cookie"
                            | "x-presto-role"
                            | "x-presto-extra-credential"
                    ))
        );
        assert!(!format!("{r:?}").contains(&STANDARD.encode(format!("ps_reader:{password}"))));
        let bytes = verified_http::collect(r.into_body()).await.unwrap();
        assert_eq!(
            bytes.as_slice(),
            query.command(&t, transaction, w).unwrap().as_bytes()
        );
    }
    for bad in ["", "\r\nother", "a\tb", &"a".repeat(4097)] {
        assert!(request(&t, Step::Start(Query::Begin, None, w), bad).is_err());
    }
}
#[test]
fn r1116_presto_get_and_delete_consume_only_the_last_verified_same_coordinator_cursor() {
    let t = target();
    let mut pages = Pages::default();
    let password = "synthetic";
    assert!(request(&t, Step::Next(&pages), password).is_err());
    assert!(request(&t, Step::Delete(&pages), password).is_err());
    let id = "20261230_132254_00003_ran32";
    let path = format!(
        "/v1/statement/queued/{id}/1?slug=x{}",
        Uuid::new_v4().simple()
    );
    let response = json!({"id":id,"stats":{"state":"QUEUED"},"infoUri":"https://bad.example","warnings":[],
           "nextUri":format!("https://presto.invalid:8443{path}")});
    let mut seen = Queries::default();
    assert!(
        !pages
            .push(
                &t,
                Query::Columns,
                &mut seen,
                protocol::Header::Continue,
                response.to_string().as_bytes()
            )
            .unwrap()
    );
    for (step, method) in [
        (Step::Next(&pages), Method::GET),
        (Step::Delete(&pages), Method::DELETE),
    ] {
        let r = request(&t, step, password).unwrap();
        assert_eq!(r.method(), method);
        assert_eq!(r.uri().to_string(), path);
        assert_eq!(r.headers()["host"], "presto.invalid:8443");
        assert!(r.headers()["authorization"].is_sensitive());
        assert!(!r.headers().contains_key("x-presto-transaction-id"));
        assert!(hyper::body::Body::is_end_stream(r.body()));
    }
    assert!(
        pages
            .push(
                &t,
                Query::Columns,
                &mut seen,
                protocol::Header::Continue,
                response.to_string().as_bytes()
            )
            .is_err()
    );
    assert!(request(&t, Step::Delete(&pages), password).is_err());
}

#[tokio::test]
async fn r1116_presto_empty_stop_never_counts_as_a_metadata_page_and_payloads_stay_bounded() {
    for size in [0, 1, verified_http::MAX_BYTES, verified_http::MAX_BYTES + 1] {
        let result = verified_http::collect(Body::from(vec![1u8; size])).await;
        assert_eq!(
            result.is_ok(),
            (1..=verified_http::MAX_BYTES).contains(&size)
        );
    }
}
