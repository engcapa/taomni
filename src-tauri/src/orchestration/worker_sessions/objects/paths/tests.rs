use super::*;
use crate::orchestration::worker_sessions::{
    Failure::{Failed, Permissions},
    catalog,
    objects::{tests::entry, transport},
};
use axum::body::Body;
use hyper::{HeaderMap, Method, StatusCode};
use sha2::{Digest, Sha256};

const RAW: &[u8] = br#"{"build":{"state":{"ready":true},"units":-120}}"#;
const OP: &str = "7780b2df-773e-4481-8225-1888a50a69c2";

fn source(provider: &str, raw: &[u8]) -> Value {
    let mut row = entry(provider, true);
    row["classification"] = json!("public");
    let tag = if provider == "azure" {
        "0x8CB171DBEAD6A6B"
    } else {
        "5a3ed4f273161bf6e32f73026d66679b"
    };
    let id = match provider {
        "azure" => "2026-01-02T03:04:05.1234567Z",
        "aws" => "3/L4kqtJlcpXroDTDmJ+rmSpXd3QBpUMLUo",
        _ => "27fe21a0-46c7-4836-8d42-d868fb85238c",
    };
    row["object"]["verify"] = json!({"bytes":raw.len(),"sha256":hex::encode(Sha256::digest(raw))});
    row["object"]["paths"] = json!({"versionId":id,"etag":format!("\"{tag}\""),"select":[
        {"name":"available","segments":["build","units"],"kind":"integer"},
        {"name":"online","segments":["build","state","ready"],"kind":"boolean"}
    ]});
    row
}
fn parsed(row: &Value) -> Target {
    catalog::parse(&json!([row]).to_string()).unwrap().remove(0)
}
fn invalid(row: Value) {
    assert!(catalog::parse(&json!([row]).to_string()).is_err());
}
fn headers(t: &Target) -> HeaderMap {
    let pin = t.object.as_ref().unwrap();
    let azure = pin.provider == Provider::Azure;
    let mut h = HeaderMap::new();
    h.insert(
        "content-length",
        pin.verify
            .as_ref()
            .unwrap()
            .bytes
            .to_string()
            .parse()
            .unwrap(),
    );
    h.insert(
        "content-type",
        "application/json; charset=UTF-8".parse().unwrap(),
    );
    let v = pin.paths.as_ref().unwrap();
    h.insert("etag", v.etag.parse().unwrap());
    h.insert(
        if azure {
            "x-ms-version-id"
        } else {
            "x-amz-version-id"
        },
        v.version_id.parse().unwrap(),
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
fn r1156_paths_need_their_own_public_version_digest_and_nonempty_contract() {
    for provider in ["aws", "minio", "azure"] {
        let row = source(provider, RAW);
        let t = parsed(&row);
        assert_eq!(t.scope(), Scope::ObjectPaths);
        assert_eq!(t.scope().destination(), "session:object-paths");
        assert_eq!(t.scope().policy(), "worker.session.object.paths.v1");
        assert_eq!(t.scope().command(), sessions::STORAGE);
        assert_eq!(t.preview()["object"], row["object"]);
        for key in ["principal", "sessionId", "credentialId"] {
            assert!(t.preview().get(key).is_none());
        }
        for (name, value) in [
            ("paths", Value::Null),
            ("paths", json!({})),
            ("fields", json!([{"name":"other","kind":"integer"}])),
            ("list", json!({"limit":1})),
            ("key", json!("approved/a.txt")),
            ("key", json!("outside/b.json")),
            ("key", json!("approved/secrets.json")),
            ("verify", json!({"bytes":16385,"sha256":"2".repeat(64)})),
            ("verify", json!({"bytes":0,"sha256":"2".repeat(64)})),
            ("verify", json!({"bytes":51,"sha256":"0".repeat(64)})),
            ("verify", Value::Null),
        ] {
            let mut bad = row.clone();
            bad["object"][name] = value;
            invalid(bad);
        }
        for (name, value) in [
            ("classification", "internal"),
            ("environment", "production"),
        ] {
            let mut bad = row.clone();
            bad[name] = json!(value);
            invalid(bad);
        }
        for prop in ["versionId", "etag", "select"] {
            let mut bad = row.clone();
            bad["object"]["paths"].as_object_mut().unwrap().remove(prop);
            invalid(bad);
        }
    }
}

#[test]
fn r1156_paths_reject_ambiguous_versions_and_weak_or_multi_value_tags() {
    for provider in ["aws", "minio", "azure"] {
        let row = source(provider, RAW);
        for id in [
            "",
            "null",
            "latest",
            "/",
            "x\n",
            "arbitrary?partNumber=1",
            "x%2Fx=ayy",
            "a12345678:90",
            "other&versionId=one",
        ] {
            let mut bad = row.clone();
            bad["object"]["paths"]["versionId"] = json!(id);
            invalid(bad);
        }
        for tag in ["", "*", "W/\"af\"", "abc", "\"A\", \"B\"", "\"a\r\nb\""] {
            let mut bad = row.clone();
            bad["object"]["paths"]["etag"] = json!(tag);
            invalid(bad);
        }
    }
    for id in [
        "2026-01-02T03:04:05Z",
        "2026-02-29T03:04:05.1234567Z",
        "2026-01-02T03:04:60.1234567Z",
        "2026-01-02 03:04:05.1234567Z",
    ] {
        let mut bad = source("azure", RAW);
        bad["object"]["paths"]["versionId"] = json!(id);
        invalid(bad);
    }
    let mut bad = source("minio", RAW);
    bad["object"]["paths"]["versionId"] = json!(OP.replace("4481", "1481"));
    invalid(bad);
}

#[test]
fn r1156_paths_aliases_and_member_segments_are_closed_sorted_and_disjoint() {
    let row = source("aws", RAW);
    let selector = &row["object"]["paths"]["select"];
    for pair in [
        json!([]),
        json!([selector[1], selector[0]]),
        json!([selector[0], selector[0]]),
        json!([selector[0],{"name":"next","kind":"boolean","segments":["build","units","child"]}]),
        json!([selector[0],{"name":"next","kind":"boolean","segments":["build","units"]}]),
        json!([selector[1],{"name":"other","kind":"integer","segments":["build","state"]}]),
    ] {
        let mut bad = row.clone();
        bad["object"]["paths"]["select"] = pair;
        invalid(bad);
    }
    for (key, value) in [
        ("segments", json!(["units"])),
        ("segments", json!(["a", "b", "c", "d", "e"])),
        ("segments", json!(["a.b", "c"])),
        ("segments", json!(["a", "b[0]"])),
        ("segments", json!(["a", 0])),
        ("segments", json!(["token", "count"])),
        ("segments", json!(["one", "__proto__"])),
        ("segments", json!(["one", "constructor"])),
        ("segments", json!(["one", "private_keys"])),
        ("segments", json!(["one", "a__b"])),
        ("segments", json!(["one", "a/b"])),
        ("name", json!("auth")),
        ("name", json!("available_")),
        ("name", json!("a".repeat(33))),
        ("kind", json!("string")),
        ("key", json!("unexpected")),
    ] {
        let mut bad = row.clone();
        bad["object"]["paths"]["select"][0][key] = value;
        invalid(bad);
    }
}

#[test]
fn r1156_paths_sign_an_exact_version_and_if_match_for_each_provider() {
    for provider in ["aws", "minio", "azure"] {
        let t = parsed(&source(provider, RAW));
        let pin = t.object.as_ref().unwrap();
        let v = pin.paths.as_ref().unwrap();
        let request = pin.request(&t, "only-in-host").unwrap();
        assert_eq!(request.method(), Method::GET);
        assert_eq!(request.headers()["if-match"], v.etag.as_str());
        assert_eq!(request.headers()["accept-encoding"], "identity");
        let url = url::Url::parse(&format!("https://{}{}", t.host, request.uri())).unwrap();
        assert_eq!(
            url.path(),
            if provider == "aws" {
                "/approved/Q1.json"
            } else {
                "/reports/approved/Q1.json"
            }
        );
        assert!(!url.as_str().contains("only-in-host"));
        if provider == "azure" {
            assert!(request.headers()["authorization"].is_sensitive());
            assert_eq!(url.query_pairs().count(), 1);
            let (key, version) = url.query_pairs().next().unwrap();
            assert_eq!(key.as_ref(), "versionid");
            assert_eq!(version.as_ref(), v.version_id.as_str());
        } else {
            assert!(!request.headers().contains_key("authorization"));
            let owner = provider == "aws";
            read::verify_query(&url, v, owner).unwrap();
            let mut duplicate = url.clone();
            duplicate
                .query_pairs_mut()
                .append_pair("versionId", &v.version_id);
            assert!(read::verify_query(&duplicate, v, owner).is_err());
            for item in [
                "versionId",
                "X-Amz-SignedHeaders",
                "X-Amz-Expires",
                "X-Amz-Signature",
            ] {
                let mut stripped = url.clone();
                stripped
                    .query_pairs_mut()
                    .clear()
                    .extend_pairs(url.query_pairs().filter(|(k, _)| k != item));
                assert!(read::verify_query(&stripped, v, owner).is_err());
            }
        }
    }
}

#[tokio::test]
async fn r1156_paths_require_unique_exact_response_proofs_and_reject_legacy_fallback() {
    for provider in ["aws", "minio", "azure"] {
        let t = parsed(&source(provider, RAW));
        let pin = t.object.as_ref().unwrap();
        let correct = headers(&t);
        let result = consume(&t, "review", OP, StatusCode::OK, &correct, Body::from(RAW))
            .await
            .unwrap();
        assert_eq!(
            result.response(&t, OP).unwrap()["fields"],
            json!([
            {"name":"available","value":-120},{"name":"online","value":true}])
        );
        assert!(result.response(&t, "other").is_err());
        assert!(
            transport::consume(pin, StatusCode::OK, &correct, Body::from(RAW))
                .await
                .is_err()
        );
        assert!(
            fields::consume(&t, "review", StatusCode::OK, &correct, Body::from(RAW))
                .await
                .is_err()
        );
        let azure = provider == "azure";
        let proof = if azure {
            "x-ms-version-id"
        } else {
            "x-amz-version-id"
        };
        let other = if azure {
            "x-amz-version-id"
        } else {
            "x-ms-version-id"
        };
        for name in ["etag", proof, "content-type", "content-length"] {
            for replacement in [false, true] {
                let mut broken = correct.clone();
                let removed = broken.remove(name).unwrap();
                if replacement {
                    broken.insert(name, "other".parse().unwrap());
                }
                assert!(
                    consume(&t, "review", OP, StatusCode::OK, &broken, Body::from(RAW))
                        .await
                        .is_err()
                );
                broken.insert(name, removed.clone());
                broken.append(name, removed);
                assert!(
                    consume(&t, "review", OP, StatusCode::OK, &broken, Body::from(RAW))
                        .await
                        .is_err()
                );
            }
        }
        for name in [
            other,
            "transfer-encoding",
            "content-range",
            "x-amz-delete-marker",
            "location",
            "x-ms-copy-status",
            "content-encoding",
        ] {
            let mut broken = correct.clone();
            broken.insert(name, "other".parse().unwrap());
            assert!(
                consume(&t, "review", OP, StatusCode::OK, &broken, Body::from(RAW))
                    .await
                    .is_err()
            );
        }
        for status in [
            StatusCode::NOT_FOUND,
            StatusCode::PARTIAL_CONTENT,
            StatusCode::PRECONDITION_FAILED,
        ] {
            assert!(matches!(
                consume(&t, "review", OP, status, &correct, Body::from(RAW)).await,
                Err(Failed)
            ));
        }
        assert!(matches!(
            consume(
                &t,
                "review",
                OP,
                StatusCode::FORBIDDEN,
                &correct,
                Body::from(RAW)
            )
            .await,
            Err(Permissions)
        ));
        for bytes in [
            vec![b' '; RAW.len()],
            RAW[1..].to_vec(),
            [RAW, b" "].concat(),
        ] {
            assert!(
                consume(
                    &t,
                    "review",
                    OP,
                    StatusCode::OK,
                    &correct,
                    Body::from(bytes)
                )
                .await
                .is_err()
            );
        }
    }
}

#[test]
fn r1156_paths_decode_the_complete_tree_without_escaped_aliases_arrays_or_extra_leaves() {
    for raw in [
        r#"{"build":{"units":1,"state":{"ready":true,"ready":false}}}"#,
        r#"{"build":{"units":1,"state":{"ready":true}},"build":{"units":1}}"#,
        r#"{"build":{"units":1,"state":{"rea\u0064y":true}}}"#,
        r#"{"build":{"units":1,"state":{"ready":true}},"other":null}"#,
        r#"{"build":{"units":1,"state":{"ready":true,"note":"hidden"}}}"#,
        r#"{"build":{"units":1,"state":[]}}"#,
        r#"{"build":{"units":1,"state":[{"ready":true}]}}"#,
        r#"{"build":{"units":1,"state":{"ready":"true"}}}"#,
        r#"{"build":{"units":1,"state":{"ready":true}}}{}"#,
        r#"{"build":{"units":1,"stage":{"ready":true}}}"#,
        r#"{"build":{"units":1,"state":{"ready":{"nested":{"other":true}}}}}"#,
        r#"{"build":{"units":1,"state":{}}}"#,
        r#"{"build":{"units":true,"state":{"ready":1}}}"#,
        r#"{"build":{"state":{"ready":true}}}"#,
        r#"{"build.units":1,"build.state.ready":true}"#,
    ] {
        let t = parsed(&source("aws", raw.as_bytes()));
        assert!(sample(&t, "review", OP, raw.as_bytes()).is_err());
    }
    for value in [
        "-0",
        "1e2",
        "1.0",
        "01",
        "9007199254740992",
        "-9007199254740992",
        "null",
        "\"1\"",
    ] {
        let raw = String::from_utf8(RAW.to_vec())
            .unwrap()
            .replace("-120", value);
        let t = parsed(&source("minio", raw.as_bytes()));
        assert!(sample(&t, "review", OP, raw.as_bytes()).is_err(), "{value}");
    }
}

#[test]
fn r1156_paths_preserve_the_sixteen_leaf_byte_and_depth_limits() {
    let mut raw = Vec::new();
    let mut leaves = Vec::new();
    let mut value = json!({});
    for i in 0..16 {
        let name = format!("item_{i:02}");
        leaves.push(json!({"name":name,"kind":"integer","segments":["a","b","c",name]}));
        value["a"]["b"]["c"][&name] = json!(9007199254740991i64 - i);
    }
    serde_json::to_writer(&mut raw, &value).unwrap();
    raw.resize(16384, b' ');
    let mut row = source("azure", &raw);
    row["object"]["paths"]["select"] = json!(leaves);
    let t = parsed(&row);
    let projection = sample(&t, "review", OP, &raw).unwrap();
    let fields = projection.response(&t, OP).unwrap();
    assert_eq!(fields["fields"].as_array().unwrap().len(), 16);
    assert_eq!(fields["fields"][0]["value"], json!(9007199254740991i64));
    assert_eq!(fields["fields"][15]["name"], "item_15");
    row["object"]["paths"]["select"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"item_16","kind":"integer","segments":["a","b","c","item_16"]}));
    invalid(row);
}
