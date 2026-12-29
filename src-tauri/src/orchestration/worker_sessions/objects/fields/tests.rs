use super::*;
use crate::orchestration::worker_sessions::{
    Failure::{Failed, Permissions},
    Projection, catalog,
    objects::{tests::entry, transport},
};
use axum::body::Body;
use hyper::{HeaderMap, Method, StatusCode};
use sha2::{Digest, Sha256};

const RAW: &[u8] = br#"{"ready":true,"internal":"discarded","delta":-120}"#;

fn source(provider: &str, bytes: &[u8]) -> Value {
    let mut row = entry(provider, true);
    row["object"]["verify"] =
        json!({"bytes":bytes.len(),"sha256":hex::encode(Sha256::digest(bytes))});
    row["object"]["fields"] =
        json!([{"name":"delta","kind":"integer"},{"name":"ready","kind":"boolean"}]);
    row
}

fn parsed(row: &Value) -> Target {
    catalog::parse(&json!([row]).to_string()).unwrap().remove(0)
}

fn headers(azure: bool, n: usize) -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert("content-length", n.to_string().parse().unwrap());
    h.insert(
        "content-type",
        "application/json; charset=UTF-8".parse().unwrap(),
    );
    if azure {
        h.insert("x-ms-request-id", "one".parse().unwrap());
        h.insert("x-ms-blob-type", "BlockBlob".parse().unwrap());
    } else {
        h.insert("x-amz-request-id", "one".parse().unwrap());
    }
    h
}

#[test]
fn r591_json_fields_require_a_separate_read_plan_and_an_exact_digest_for_the_same_key() {
    for provider in ["aws", "minio", "azure"] {
        let row = source(provider, RAW);
        let target = parsed(&row);
        let pin = target.object.as_ref().unwrap();
        assert_eq!(target.scope(), Scope::ObjectFields);
        assert_eq!(target.preview()["object"], row["object"]);
        let verify = parsed(&entry(provider, true));
        assert_ne!(verify.digest(), target.digest());
        assert_eq!(verify.scope(), Scope::ObjectVerify);
        let request = pin.request(&target, "synthetic-test-only").unwrap();
        assert_eq!(request.method(), Method::GET);
        assert_eq!(request.headers()["host"], target.host.as_str());
        assert_eq!(
            request.uri().path(),
            if provider == "aws" {
                "/approved/Q1.json"
            } else {
                "/reports/approved/Q1.json"
            }
        );
        for patch in [
            json!({"fields":null}),
            json!({"fields":[]}),
            json!({"key":"approved/secrets.json"}),
            json!({"verify":null}),
            json!({"key":"approved/data.csv"}),
            json!({"verify":{"bytes":0,"sha256":"b".repeat(64)}}),
            json!({"verify":{"bytes":MAX_BYTES+1,"sha256":"b".repeat(64)}}),
            json!({"list":{"maxKeys":1,"maxPages":1}}),
            json!({"fields":[{"name":"value","kind":"string"}]}),
            json!({"fields":[{"name":"z","kind":"boolean"},{"name":"a","kind":"integer"}]}),
            json!({"fields":[{"name":"a","kind":"boolean"},{"name":"a","kind":"integer"}]}),
            json!({"fields":[{"name":"a","kind":"integer","alias":"other"}]}),
            json!({"fields":(0..17).map(|i|json!({"name":format!("a{i:02}"),"kind":"integer"})).collect::<Vec<_>>()}),
        ] {
            let mut changed = row.clone();
            changed["object"]
                .as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            assert!(
                catalog::parse(&json!([changed]).to_string()).is_err(),
                "{patch}"
            );
        }
        for name in [
            "",
            " a",
            "a.b",
            "Root",
            "a__b",
            "x_",
            "a/b",
            "1x",
            "otp",
            "private",
            "account_pin",
            "password",
            "access_token",
            "api_key",
            "secret",
            "constructor",
            "prototype",
            "a012345678901234567890123456789012",
        ] {
            let mut changed = row.clone();
            changed["object"]["fields"] = json!([{"name":name,"kind":"integer"}]);
            assert!(
                catalog::parse(&json!([changed]).to_string()).is_err(),
                "{name}"
            );
        }
    }
}

#[tokio::test]
async fn r591_chunks_are_checked_in_full_before_ordered_typed_fields_can_be_released() {
    for provider in ["aws", "minio", "azure"] {
        let row = source(provider, RAW);
        let t = parsed(&row);
        let h = headers(provider == "azure", RAW.len());
        for width in [1, 3, 13, RAW.len()] {
            let stream = futures::stream::iter(RAW.chunks(width).map(Ok::<_, std::io::Error>));
            let result = consume(&t, "review", StatusCode::OK, &h, Body::from_stream(stream))
                .await
                .unwrap();
            let response = result.response(&t, "operation").unwrap();
            assert_eq!(
                response,
                json!({"operationId":"operation","action":"storage.read_fields",
                "fields":[{"name":"delta","value":-120},{"name":"ready","value":true}]})
            );
            for hidden in [
                "approved/",
                "discarded",
                "internal",
                "review",
                "sha256",
                "verify",
                "principal",
            ] {
                assert!(!response.to_string().contains(hidden));
            }
            let mut changed = row.clone();
            changed["object"]["key"] = json!("approved/Q2.json");
            assert!(result.response(&parsed(&changed), "operation").is_err());
            changed["object"]["key"] = row["object"]["key"].clone();
            changed["object"]["fields"][0]["name"] = json!("another");
            assert!(result.response(&parsed(&changed), "operation").is_err());
            assert!(
                result
                    .response(&parsed(&entry(provider, true)), "operation")
                    .is_err()
            );
        }
        // The existing verification-only consumer must reject this operation.
        assert!(
            transport::consume(
                t.object.as_ref().unwrap(),
                StatusCode::OK,
                &h,
                Body::from(RAW)
            )
            .await
            .is_err()
        );
        assert!(
            consume(
                &parsed(&entry(provider, true)),
                "review",
                StatusCode::OK,
                &h,
                Body::from(RAW)
            )
            .await
            .is_err()
        );
        assert!(
            consume(&t, "", StatusCode::OK, &h, Body::from(RAW))
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn r591_body_integrity_mime_request_identity_and_one_response_are_mandatory() {
    let t = parsed(&source("minio", RAW));
    let h = headers(false, RAW.len());
    let ok = StatusCode::OK;
    for (key, wrong) in [
        ("content-type", "text/plain"),
        ("content-type", "application/json; charset=ascii"),
        ("content-type", "application/json; charset=utf-8; other=1"),
        ("transfer-encoding", "chunked"),
        ("content-length", "4096"),
        ("content-length", "0001"),
        ("content-encoding", "gzip"),
        ("content-range", "bytes 0-3/4"),
        ("location", "/alternate"),
        ("trailer", "digest"),
    ] {
        let mut changed = h.clone();
        changed.insert(key, wrong.parse().unwrap());
        assert!(matches!(
            consume(&t, "read", ok, &changed, Body::from(RAW)).await,
            Err(Failed)
        ));
    }
    for key in ["content-length", "content-type", "x-amz-request-id"] {
        let mut changed = h.clone();
        changed.append(key, h[key].clone());
        assert!(
            consume(&t, "read", ok, &changed, Body::from(RAW))
                .await
                .is_err()
        );
        changed.remove(key);
        assert!(
            consume(&t, "read", ok, &changed, Body::from(RAW))
                .await
                .is_err()
        );
    }
    for status in [
        StatusCode::PARTIAL_CONTENT,
        StatusCode::NO_CONTENT,
        StatusCode::FOUND,
    ] {
        assert!(matches!(
            consume(&t, "read", status, &h, Body::from(RAW)).await,
            Err(Failed)
        ));
    }
    assert!(matches!(
        consume(&t, "read", StatusCode::FORBIDDEN, &h, Body::from(RAW)).await,
        Err(Permissions)
    ));
    let mut longer = RAW.to_vec();
    longer.push(b' ');
    let mut substituted = RAW.to_vec();
    substituted[0] = b' ';
    for data in [longer, substituted, RAW[..RAW.len() - 1].to_vec()] {
        assert!(matches!(
            consume(&t, "read", ok, &h, Body::from(data)).await,
            Err(Failed)
        ));
    }
    let stream = futures::stream::iter([Ok(RAW), Err(std::io::Error::other("transport error"))]);
    assert!(matches!(
        consume(&t, "read", ok, &h, Body::from_stream(stream)).await,
        Err(Failed)
    ));
}

#[tokio::test]
async fn r591_rejects_ambiguous_duplicate_missing_or_nested_fields_even_when_the_digest_matches() {
    for data in [
        r#"{"ready":true,"delta":0,"delta":1}"#,
        r#"{"ready":true,"delta":0,"\u0064elta":1}"#,
        r#"{"ready":true,"delta":0,"unused":1,"unused":2}"#,
        r#"{"ready":true,"delta":0,"nested":{"secret":"unapproved"}}"#,
        r#"{"ready":true,"delta":[1]}"#,
        r#"{"ready":true,"other":1}"#,
        r#"{"ready":1,"delta":0}"#,
        r#"{"ready":"false","delta":0}"#,
        r#"{"ready":true,"delta":0} {}"#,
        "[]",
        "null",
    ] {
        let t = parsed(&source("aws", data.as_bytes()));
        let h = headers(false, data.len());
        assert!(
            matches!(
                consume(&t, "review", StatusCode::OK, &h, Body::from(data)).await,
                Err(Failed)
            ),
            "{data}"
        );
    }
    let mut many = json!({"ready":false,"delta":0});
    for i in 0..63 {
        many[format!("unused_{i}")] = json!(i);
    }
    let raw = many.to_string();
    let t = parsed(&source("aws", raw.as_bytes()));
    assert!(
        consume(
            &t,
            "read",
            StatusCode::OK,
            &headers(false, raw.len()),
            Body::from(raw)
        )
        .await
        .is_err()
    );
    let t = parsed(&source("aws", b"\xff"));
    assert!(
        consume(
            &t,
            "read",
            StatusCode::OK,
            &headers(false, 1),
            Body::from(vec![255])
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn r591_integer_tokens_are_canonical_and_exact_across_the_webview_and_cli() {
    for value in [
        "0",
        "-1",
        "9007199254740991",
        "-9007199254740991",
        "-0",
        "true",
        "null",
        "1.0",
        "1e3",
        "1.2",
        "\"1\"",
        "9007199254740992",
        "-9007199254740992",
        "18446744073709551617",
    ] {
        let bytes = format!("{{\"ready\":false,\"delta\":{value}}}");
        let t = parsed(&source("azure", bytes.as_bytes()));
        let h = headers(true, bytes.len());
        let reply = consume(&t, "review", StatusCode::OK, &h, Body::from(bytes)).await;
        if matches!(value, "0" | "-1" | "9007199254740991" | "-9007199254740991") {
            let result = reply.unwrap();
            let data = result.response(&t, "id").unwrap();
            assert_eq!(data["fields"][0]["value"].as_i64(), value.parse().ok());
            assert_eq!(data["fields"][1]["value"], false);
        } else {
            assert!(matches!(reply, Err(Failed)), "{value}");
        }
    }
}

#[test]
fn r591_projection_requires_the_complete_original_column_set_and_the_valid_scalar_kind() {
    let t = parsed(&source("aws", RAW));
    for values in [
        vec![],
        vec![1],
        vec![0, 2],
        vec![i64::MIN, 0],
        vec![0, 1, 2],
    ] {
        let fields = Fields {
            review: "r".to_string(),
            target: t.digest(),
            values: Zeroizing::new(values),
        };
        let p = Projection::ObjectFields(fields);
        assert!(p.response(&t, "id").is_err());
    }
}
