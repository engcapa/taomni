use super::inspection::Observation;
use super::*;
use crate::orchestration::worker_sessions::Failure;
use axum::body::Body;
use hyper::{HeaderMap, Method, StatusCode};
use sha2::{Digest, Sha256};

pub(in crate::orchestration::worker_sessions) fn entry(provider: &str, verify: bool) -> Value {
    let mut pin = json!({"provider":provider,"bucket":"reports","prefix":"approved/","key":"approved/Q1.json"});
    let (engine, host, principal) = match provider {
        "aws" => {
            pin["expectedOwner"] = json!("123456789012");
            pin["region"] = json!("us-east-1");
            (
                "s3",
                "reports.s3.us-east-1.amazonaws.com",
                "AKIA0000000000000000",
            )
        }
        "minio" => {
            pin["rootSha256"] = json!("a".repeat(64));
            pin["region"] = json!("us-east-1");
            ("s3", "localhost", "WorkerKeys1")
        }
        "azure" => ("azure", "teststorage.blob.core.windows.net", "teststorage"),
        _ => unreachable!(),
    };
    if verify {
        pin["verify"] = json!({"bytes":4,"sha256":hex::encode(Sha256::digest(b"test"))})
    }
    json!({"id":"size_reader","sessionId":"feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
        "credentialId":"9cb3e4a7-a9f4-4400-88c8-0adb1ec84786",
        "engine":engine,"host":host,"port":443,"principal":principal,"environment":"test",
        "classification":"internal","object":pin})
}

fn parsed(row: &Value) -> Target {
    catalog::parse(&json!([row]).to_string()).unwrap().remove(0)
}

#[test]
fn r198_object_catalog_confines_one_prefix_and_a_single_authentication_origin() {
    for provider in ["aws", "minio", "azure"] {
        let row = entry(provider, true);
        let target = parsed(&row);
        let preview = target.preview();
        assert_eq!(target.scope(), Scope::ObjectVerify);
        assert_eq!(preview["object"]["prefix"], "approved/");
        for name in ["credentialId", "sessionId", "principal"] {
            assert!(preview.get(name).is_none());
        }
        for path in [
            "other/Q1.json",
            "approved/",
            "approved/../other",
            "approved//q",
            "approved/.",
            "approved/a%2Fb",
            "approved/%2E%2E",
            "approved/key?x=1",
            "approved/a#b",
            "approved/word path",
            "approved/hello\\world",
        ] {
            let mut changed = row.clone();
            changed["object"]["key"] = json!(path);
            assert!(catalog::parse(&json!([changed]).to_string()).is_err());
        }
        for (name, value) in [
            ("bucket", json!("bad.bucket")),
            ("prefix", json!("app")),
            (
                "verify",
                json!({"bytes":MAX_BODY+1,"sha256":"a".repeat(64)}),
            ),
            ("unknown", json!("bad")),
        ] {
            let mut changed = row.clone();
            changed["object"][name] = value;
            assert!(catalog::parse(&json!([changed]).to_string()).is_err());
        }
        let mut second = row.clone();
        second["id"] = json!("second");
        second["object"]["key"] = json!("approved/second.json");
        assert!(catalog::parse(&json!([row, second]).to_string()).is_ok());
        second["object"]["prefix"] = json!("other/");
        second["object"]["key"] = json!("other/second.json");
        assert!(catalog::parse(&json!([row, second]).to_string()).is_err());
    }
    for provider in ["aws", "azure"] {
        let mut row = entry(provider, false);
        row["host"] = json!("example.invalid");
        assert!(catalog::parse(&json!([row]).to_string()).is_err());
    }
    let mut row = entry("minio", false);
    row["object"]["rootSha256"] = Value::Null;
    assert!(catalog::parse(&json!([row]).to_string()).is_err());
}

#[test]
fn r198_request_matches_the_saved_origin_method_key_and_credential_type() {
    for provider in ["aws", "minio", "azure"] {
        for verify in [false, true] {
            let target = parsed(&entry(provider, verify));
            let pin = target.object.as_ref().unwrap();
            let req = pin.request(&target, "synthetic-only-credential").unwrap();
            assert_eq!(
                req.method(),
                if verify { Method::GET } else { Method::HEAD }
            );
            assert_eq!(req.headers()["host"], target.host.as_str());
            assert_eq!(
                req.uri().path(),
                if provider == "aws" {
                    "/approved/Q1.json"
                } else {
                    "/reports/approved/Q1.json"
                }
            );
            assert!(req.uri().authority().is_none());
            assert_eq!(req.headers()["connection"], "close");
            if provider == "azure" {
                assert!(req.uri().query().is_none());
                assert!(req.headers()["authorization"].is_sensitive());
                assert!(req.headers().contains_key("x-ms-version"));
            } else {
                assert!(!req.headers().contains_key("authorization"));
                let query = req.uri().query().unwrap();
                assert!(query.contains("X-Amz-Signature=") && query.contains("X-Amz-Expires=30"));
                assert!(!query.contains("synthetic-only-credential"));
                if provider == "aws" {
                    assert_eq!(req.headers()["x-amz-expected-bucket-owner"], "123456789012");
                    assert!(query.contains("x-amz-expected-bucket-owner"));
                }
            }
            assert!(pin.request(&target, "bad\r\nvalue").is_err());
        }
    }
}

fn headers(azure: bool) -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert("content-length", "4".parse().unwrap());
    if azure {
        h.insert("x-ms-request-id", "one".parse().unwrap());
        h.insert("x-ms-blob-type", "BlockBlob".parse().unwrap());
    } else {
        h.insert("x-amz-request-id", "one".parse().unwrap());
    }
    h
}

#[tokio::test]
async fn r198_projection_requires_a_complete_single_identity_body_or_an_exact_head() {
    for provider in ["aws", "minio", "azure"] {
        let head = parsed(&entry(provider, false)).object.unwrap();
        let get = parsed(&entry(provider, true)).object.unwrap();
        let h = headers(provider == "azure");
        let ok = StatusCode::OK;
        assert!(matches!(
            transport::consume(&head, ok, &h, Body::empty()).await,
            Ok(Observation::Size(4))
        ));
        assert!(matches!(
            transport::consume(&get, ok, &h, Body::from("test")).await,
            Ok(Observation::Matches(true))
        ));
        assert!(matches!(
            transport::consume(&get, ok, &h, Body::from("data")).await,
            Ok(Observation::Matches(false))
        ));
        for incorrect in ["tes", "tests"] {
            assert!(matches!(
                transport::consume(&get, ok, &h, Body::from(incorrect)).await,
                Err(Failure::Failed)
            ));
        }
        for wrong in [
            StatusCode::PARTIAL_CONTENT,
            StatusCode::MOVED_PERMANENTLY,
            StatusCode::NO_CONTENT,
            StatusCode::NOT_FOUND,
        ] {
            assert!(matches!(
                transport::consume(&head, wrong, &h, Body::empty()).await,
                Err(Failure::Failed)
            ));
        }
        assert!(matches!(
            transport::consume(&head, StatusCode::FORBIDDEN, &h, Body::empty()).await,
            Err(Failure::Permissions)
        ));
        for header in [
            "location",
            "content-range",
            "content-encoding",
            "content-length",
            "transfer-encoding",
            "x-amz-delete-marker",
        ] {
            let mut changed = h.clone();
            changed.append(header, "4".parse().unwrap());
            assert!(
                transport::consume(&get, ok, &changed, Body::from("test"))
                    .await
                    .is_err()
            );
        }
        let foreign = headers(provider != "azure");
        assert!(
            transport::consume(&get, ok, &foreign, Body::from("test"))
                .await
                .is_err()
        );
        let mut large = h.clone();
        large.insert("content-length", "20000000".parse().unwrap());
        assert!(matches!(
            transport::consume(&get, ok, &large, Body::empty()).await,
            Ok(Observation::Matches(false))
        ));
    }
}

pub(in crate::orchestration::worker_sessions) fn list_entry(provider: &str) -> Value {
    let mut row = entry(provider, false);
    row["object"].as_object_mut().unwrap().remove("key");
    row["object"]["list"] = json!({"maxKeys":10,"maxPages":2});
    row
}

pub(in crate::orchestration::worker_sessions) fn listing_sample() -> Observation {
    let t = parsed(&list_entry("minio"));
    let pin = t.object.as_ref().unwrap();
    let mut pages = listing::Pages::default();
    let xml=br#"<ListBucketResult><Name>reports</Name><EncodingType>url</EncodingType><Prefix>approved/</Prefix>
        <KeyCount>1</KeyCount><MaxKeys>8</MaxKeys><IsTruncated>false</IsTruncated>
        <Contents><Key>approved/file.json</Key><Size>42</Size></Contents></ListBucketResult>"#;
    let batch = listing::parse(xml, &t, &pages.query(pin).unwrap()).unwrap();
    assert!(
        !pages
            .append(pin, batch, &t.principal, "synthetic-db-value")
            .unwrap()
    );
    Observation::Listing(pages.finish())
}
