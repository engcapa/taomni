use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use hyper::header::HeaderValue;
use serde_json::{Value, json};

#[tokio::test]
async fn r1096_starrocks_only_sends_the_approved_path_and_one_fixed_query_with_sensitive_authenticated_headers()
 {
    let t: Target = serde_json::from_value(super::super::example()).unwrap();
    let password = "synthetic-login:material";
    for action in [Query::Reader, Query::Public, Query::Columns] {
        let r = request(&t, action, password).unwrap();
        assert_eq!(r.method(), Method::POST);
        assert_eq!(
            r.uri().to_string(),
            "/api/v1/catalogs/default_catalog/databases/geometry/sql"
        );
        assert_eq!(r.headers()["host"], "catalog.invalid:8443");
        assert_eq!(r.headers()["connection"], "close");
        assert!(r.headers()["authorization"].is_sensitive());
        assert!(!r.headers().contains_key("proxy-authorization"));
        assert!(!r.headers().contains_key("cookie"));
        assert!(!format!("{r:?}").contains(&STANDARD.encode(format!("sr_reader:{password}"))));
        let bytes = verified_http::collect(r.into_body()).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            body,
            json!({"query":action.command(&t).unwrap(),"sessionVariables":{
                "query_timeout":"3","query_mem_limit":"134217728","sql_select_limit":"33","enable_query_cache":"false"
            }})
        );
        assert!(!body.to_string().contains(password));
    }
    for bad in ["", "\r\nother", "a\tb", &"s".repeat(4097)] {
        assert!(request(&t, Query::Reader, bad).is_err());
    }
}

#[test]
fn r1096_starrocks_rejects_redirects_reused_server_query_ids_and_incomplete_or_ambiguous_framing() {
    let id = Uuid::new_v4();
    let mut ok = HeaderMap::new();
    ok.insert(
        "content-type",
        HeaderValue::from_static("application/x-ndjson; charset=utf-8"),
    );
    ok.insert("transfer-encoding", HeaderValue::from_static("chunked"));
    ok.insert(
        "x-starrocks-query-id",
        HeaderValue::from_str(&id.to_string()).unwrap(),
    );
    let check = |headers: &HeaderMap| response(StatusCode::OK, Version::HTTP_11, headers);
    let mut seen = BTreeSet::new();
    reserve(&mut seen, check(&ok).unwrap()).unwrap();
    assert!(reserve(&mut seen, check(&ok).unwrap()).is_err());
    let mut invalid = ok.clone();
    invalid.insert(
        "x-starrocks-query-id",
        HeaderValue::from_str(&Uuid::nil().to_string()).unwrap(),
    );
    assert!(check(&invalid).is_err());
    for name in ["content-type", "transfer-encoding", "x-starrocks-query-id"] {
        let mut copy = ok.clone();
        copy.remove(name);
        assert!(check(&copy).is_err());
    }
    for name in [
        "location",
        "content-length",
        "transfer-encoding",
        "x-starrocks-query-id",
        "content-type",
        "content-encoding",
        "content-range",
        "set-cookie",
        "trailer",
        "upgrade",
    ] {
        let mut copy = ok.clone();
        copy.append(name, HeaderValue::from_static("2"));
        assert!(check(&copy).is_err(), "{name}");
    }
    for status in [201, 206, 301, 302, 303, 307, 308, 400, 401, 403, 404, 500] {
        assert!(
            response(StatusCode::from_u16(status).unwrap(), Version::HTTP_11, &ok).is_err(),
            "{status}"
        );
    }
    assert!(response(StatusCode::OK, Version::HTTP_10, &ok).is_err());
}

#[test]
fn r1096_starrocks_disconnected_queries_are_never_claimed_as_cancelled_without_remote_proof() {
    assert!(matches!(interrupted(false, false), Revoked));
    assert!(matches!(interrupted(false, true), Failed));
    for timeout in [true, false] {
        assert!(matches!(interrupted(true, timeout), Unconfirmed));
    }
}
