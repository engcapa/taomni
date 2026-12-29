use super::super::{
    Scope, Target, catalog,
    tests::{entry, list_entry},
    transport,
};
use super::*;
use crate::orchestration::worker_sessions::{OBJECT_LIST, OBJECT_SIZE};
use axum::body::Body;
use hyper::{HeaderMap, Method, StatusCode};
use std::collections::BTreeMap;

fn target(provider: &str) -> Target {
    catalog::parse(&json!([list_entry(provider)]).to_string())
        .unwrap()
        .remove(0)
}

#[test]
fn r235_listing_cannot_expand_an_object_grant_or_exceed_a_reviewed_page_budget() {
    for provider in ["aws", "minio", "azure"] {
        let row = list_entry(provider);
        let t = target(provider);
        let preview = t.preview();
        assert_eq!(t.scope(), Scope::ObjectList);
        assert_eq!(
            preview["object"]["list"],
            json!({"maxKeys":10,"maxPages":2})
        );
        assert!(
            preview["object"].get("key").is_none() && preview["object"].get("verify").is_none()
        );
        let mut single = entry(provider, true);
        single["id"] = json!("single_object");
        assert!(catalog::parse(&json!([row, single]).to_string()).is_ok());
        for (field, value) in [
            ("key", json!("approved/file.txt")),
            ("verify", single["object"]["verify"].clone()),
            ("prefix", json!("")),
            ("prefix", json!("/")),
            ("prefix", json!("../a/")),
            ("prefix", json!("approved")),
            ("prefix", json!("a/.hidden/")),
            ("prefix", json!("a/key.pem/")),
            ("prefix", json!("a//")),
            ("prefix", json!("a/".repeat(193))),
            ("list", json!({"maxKeys":9,"maxPages":1})),
            ("list", json!({"maxKeys":33,"maxPages":4})),
            ("list", json!({"maxKeys":1,"maxPages":5})),
            ("list", json!({"maxKeys":0,"maxPages":2})),
            ("list", json!({"maxKeys":4,"maxPages":0})),
            ("list", json!({"maxKeys":2,"maxPages":1,"token":"x"})),
            ("list", json!({"maxKeys":null,"maxPages":1})),
            ("list", Value::Null),
        ] {
            let mut changed = row.clone();
            changed["object"][field] = value;
            assert!(
                catalog::parse(&json!([changed]).to_string()).is_err(),
                "{field}: {}",
                changed["object"][field]
            );
        }
    }
}

#[test]
fn r235_listing_request_keeps_cursors_and_signatures_at_the_approved_origin() {
    for provider in ["aws", "minio", "azure"] {
        let t = target(provider);
        let pin = t.object.as_ref().unwrap();
        for cursor in [None, Some("a+b/%=?:-")] {
            let query = Query {
                limit: 2,
                marker: cursor,
            };
            let r = pin.request_page(&t, "only-in-host", Some(&query)).unwrap();
            assert_eq!(r.method(), Method::GET);
            assert!(r.uri().authority().is_none());
            assert_eq!(r.headers()["host"], t.host.as_str());
            let pairs = url::form_urlencoded::parse(r.uri().query().unwrap().as_bytes())
                .collect::<Vec<_>>();
            let q = pairs
                .iter()
                .map(|(k, v)| (k.as_ref(), v.as_ref()))
                .collect::<BTreeMap<_, _>>();
            assert_eq!(pairs.len(), q.len());
            assert_eq!(q["prefix"], "approved/");
            assert!(!r.uri().to_string().contains("only-in-host"));
            if provider == "azure" {
                assert_eq!(r.uri().path(), "/reports");
                assert_eq!(q["restype"], "container");
                assert_eq!(q["comp"], "list");
                assert_eq!(q["maxresults"], "2");
                assert_eq!(q.get("marker").copied(), cursor);
                assert_eq!(q.len(), 4 + usize::from(cursor.is_some()));
                assert!(r.headers()["authorization"].is_sensitive());
            } else {
                assert_eq!(
                    r.uri().path(),
                    if provider == "aws" { "/" } else { "/reports/" }
                );
                assert_eq!(q["list-type"], "2");
                assert_eq!(q["max-keys"], "2");
                assert_eq!(q["encoding-type"], "url");
                assert_eq!(q.get("continuation-token").copied(), cursor);
                assert_eq!(q["X-Amz-Expires"], "30");
                assert_eq!(q["X-Amz-Signature"].len(), 64);
                if provider == "aws" {
                    assert!(q["X-Amz-SignedHeaders"].contains("x-amz-expected-bucket-owner"));
                    assert_eq!(r.headers()["x-amz-expected-bucket-owner"], "123456789012");
                }
            }
        }
        assert!(pin.request(&t, "only-in-host").is_err());
        for limit in [0, 9, usize::MAX] {
            assert!(
                pin.request_page(
                    &t,
                    "only-in-host",
                    Some(&Query {
                        limit,
                        marker: None
                    })
                )
                .is_err()
            );
        }
    }
}

fn s3(keys: &[&str], limit: usize, last: &str, next: &str) -> String {
    let mut raw = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
    <ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
    <Name>reports</Name><Prefix>approved%2F</Prefix><EncodingType>url</EncodingType>
    <KeyCount>{}</KeyCount><MaxKeys>{limit}</MaxKeys><ContinuationToken>{last}</ContinuationToken>
    <NextContinuationToken>{next}</NextContinuationToken><IsTruncated>{}</IsTruncated>"#,
        keys.len(),
        !next.is_empty()
    );
    for key in keys {
        raw += &format!(
            "<Contents><Key>approved%2F{key}</Key><ETag>&#34;opaque&#34;</ETag><Size>42</Size></Contents>"
        );
    }
    raw + "</ListBucketResult>"
}
fn azure() -> String {
    r#"<EnumerationResults ServiceEndpoint="https://teststorage.blob.core.windows.net/" ContainerName="reports">
        <Prefix>approved/</Prefix><MaxResults>8</MaxResults><Marker/>
        <Blobs><Blob><Name>approved/section/one.txt</Name><Properties><Etag>ignored</Etag>
        <Content-Length>10</Content-Length><BlobType>BlockBlob</BlobType></Properties></Blob></Blobs>
        <NextMarker /></EnumerationResults>"#.into()
}

#[test]
fn r235_s3_listing_checks_the_entire_document_and_never_decodes_a_second_time() {
    let t = target("aws");
    let parse_page = |raw: &str| {
        parse(
            raw.as_bytes(),
            &t,
            &Query {
                limit: 8,
                marker: None,
            },
        )
    };
    let good = s3(&["Q1.json", "folder%2Fnotes-1"], 8, "", "opaque==");
    let batch = parse_page(&good).unwrap();
    assert_eq!(batch.entries.len(), 2);
    assert_eq!(batch.entries[1].name, "folder/notes-1");
    assert_eq!(batch.marker.unwrap().as_str(), "opaque==");
    for key in [
        ".",
        "foo/../one",
        ".env",
        "%2E%2E/a",
        "a%252Fb",
        "foo%2",
        "bad%zz",
        "name?",
        "k%00",
        "a%5Cb",
        "//other",
        "x/",
        "id_ed25519",
        "data.key",
        "keys/.env",
        "a#b",
        "AKIA1234567890ABCD",
        "&#65;",
    ] {
        assert!(parse_page(&s3(&[key], 8, "", "")).is_err(), "{key}");
    }
    for (old, new) in [
        ("UTF-8", "UTF-16"),
        ("2006-03-01", "2006-03-02"),
        ("reports", "other"),
        ("approved%2FQ1", "else%2FQ1"),
        ("<Name>", "<Name>a</Name><Name>"),
        ("<MaxKeys>8", "<MaxKeys>9"),
        ("<KeyCount>2", "<KeyCount>1"),
        ("<Size>42", "<Size>00042"),
        ("<Size>42", "<Size>5497558138881"),
        ("<Size>42", "<Size>0</Size><Size>42"),
        ("<IsTruncated>true", "<IsTruncated>false"),
        ("opaque==", ""),
        ("<Prefix>approved", "<Prefix>other"),
        ("<ContinuationToken>", "<ContinuationToken>foreign"),
        ("<Key>", "<Key Encoded=\"true\">"),
        ("<Contents>", "<CommonPrefixes/><Contents>"),
        ("<Name>", "<!DOCTYPE example><Name>"),
        ("</ListBucketResult>", ""),
        ("<EncodingType>url", "<EncodingType>none"),
        ("Q1.json", "&custom;"),
        ("<Size>42", "<Size><![CDATA[42]]>"),
        ("Q1.json", "<nested/>"),
        ("Q1.json", "Q1.json</Key><Key>approved%2FQ2"),
    ] {
        assert!(
            parse_page(&good.replace(old, new)).is_err(),
            "{old} => {new}"
        );
    }
    for bad in [
        s3(&["a", "a"], 8, "", ""),
        s3(&["b", "a"], 8, "", ""),
        s3(&["a"; 9], 8, "", ""),
        good.repeat(2),
        good.replace("opaque==", &"x".repeat(2049)),
        good.replace("&#34;", &"x".repeat(8193)),
        good.replace("<ETag>", &format!("{}<ETag>", "<ETag/>".repeat(2048))),
        good.replace(
            "<ETag>",
            &format!("<ETag>{}{}", "<e>".repeat(10), "</e>".repeat(10)),
        ),
        format!("{good}{}", " ".repeat(MAX_XML)),
    ] {
        assert!(parse_page(&bad).is_err());
    }
    assert!(
        parse(
            &[0xff],
            &t,
            &Query {
                limit: 1,
                marker: None
            }
        )
        .is_err()
    );
}

#[test]
fn r235_azure_listing_rejects_other_accounts_typed_blobs_and_foreign_markers() {
    let t = target("azure");
    let parse_page = |raw: &str| {
        parse(
            raw.as_bytes(),
            &t,
            &Query {
                limit: 8,
                marker: None,
            },
        )
    };
    let raw = azure();
    let batch = parse_page(&raw).unwrap();
    assert_eq!(batch.entries[0].name, "section/one.txt");
    assert_eq!(batch.entries[0].bytes, 10);
    assert!(batch.marker.is_none());
    for (old, new) in [
        ("teststorage", "other"),
        ("reports", "another"),
        ("<Marker/>", "<Marker>junk</Marker>"),
        ("approved/section", "other/section"),
        ("<MaxResults>8", "<MaxResults>9"),
        ("<Name>", "<Name Encoded=\"true\">"),
        ("section/one.txt", "section%2Fone.txt"),
        ("BlockBlob", "PageBlob"),
        ("BlockBlob", "AppendBlob"),
        ("<NextMarker />", ""),
        ("<NextMarker />", "<NextMarker/><NextMarker/>"),
        ("<Content-Length>10", "<Content-Length>-1"),
        ("<Blob>", "<BlobPrefix/><Blob>"),
        ("<Properties>", "<Metadata/><Properties>"),
    ] {
        assert!(
            parse_page(&raw.replace(old, new)).is_err(),
            "{old} => {new}"
        );
    }
    assert!(parse_page(&s3(&[], 8, "", "")).is_err());
}

#[test]
fn r235_cursor_chain_rechecks_authority_and_enforces_cross_page_order_and_partial_results() {
    let t = target("minio");
    let pin = t.object.as_ref().unwrap();
    let append = |pages: &mut Pages, raw: String| {
        let batch = parse(raw.as_bytes(), &t, &pages.query(pin)?)?;
        pages.append(pin, batch, &t.principal, "sample-private")
    };
    let mut pages = Pages::default();
    let first = s3(&["a", "b", "c", "d", "e", "f", "g", "h"], 8, "", "opaque1");
    assert!(append(&mut pages, first.clone()).unwrap());
    let q = pages.query(pin).unwrap();
    assert_eq!(q.limit, 2);
    assert_eq!(q.marker, Some("opaque1"));
    assert!(append(&mut pages, s3(&["i"], 2, "other", "")).is_err());
    assert!(append(&mut pages, s3(&["i"], 2, "opaque1", "opaque1")).is_err());
    assert!(append(&mut pages, s3(&["i", "j", "k"], 2, "opaque1", "")).is_err());
    assert!(!append(&mut pages, s3(&["i", "j"], 2, "opaque1", "opaque2")).unwrap());
    assert!(pages.query(pin).is_err());
    let list = pages.finish();
    let out = list.response(pin, "id", OBJECT_LIST).unwrap();
    assert_eq!(out["pages"], 2);
    assert_eq!(out["hasMore"], true);
    assert_eq!(out["items"].as_array().unwrap().len(), 10);
    assert!(!out.to_string().contains("opaque"));
    assert!(list.response(pin, "id", OBJECT_SIZE).is_err());
    for name in ["g", "h", "sample-private.txt", "folder/WorkerKeys1"] {
        let mut pages = Pages::default();
        append(&mut pages, first.clone()).unwrap();
        assert!(append(&mut pages, s3(&[name], 2, "opaque1", "")).is_err());
    }
    let mut pages = Pages::default();
    append(&mut pages, first).unwrap();
    assert_eq!(pages.bind("changed"), Err(Failure::Revoked));
    let mut pages = Pages::default();
    assert!(append(&mut pages, s3(&[], 8, "", "m")).unwrap());
    assert!(!append(&mut pages, s3(&["z"], 8, "m", "n")).unwrap());
    assert_eq!(
        pages.finish().response(pin, "id", OBJECT_LIST).unwrap()["hasMore"],
        true
    );
}

#[tokio::test]
async fn r235_listing_requires_one_complete_bounded_identity_xml_response() {
    let t = target("minio");
    let q = Query {
        limit: 8,
        marker: None,
    };
    let xml = s3(&["Q1.json"], 8, "", "");
    let mut h = HeaderMap::new();
    h.insert(
        "content-type",
        "application/xml; charset=UTF-8".parse().unwrap(),
    );
    h.insert("x-amz-request-id", "one".parse().unwrap());
    h.insert("content-length", xml.len().into());
    let ok = StatusCode::OK;
    let read = |headers: HeaderMap, status, raw: String| {
        let (target, query) = (&t, &q);
        async move { transport::consume_listing(target, query, status, &headers, Body::from(raw)).await }
    };
    assert_eq!(
        read(h.clone(), ok, xml.clone())
            .await
            .unwrap()
            .entries
            .len(),
        1
    );
    assert!(matches!(
        read(h.clone(), StatusCode::FORBIDDEN, xml.clone()).await,
        Err(Failure::Permissions)
    ));
    assert!(
        read(h.clone(), StatusCode::FOUND, xml.clone())
            .await
            .is_err()
    );
    assert!(read(h.clone(), ok, format!("{xml} ")).await.is_err());
    assert!(
        read(h.clone(), ok, xml.trim_end_matches('>').into())
            .await
            .is_err()
    );
    for (name, value) in [
        ("x-amz-request-id", "two"),
        ("content-length", "10"),
        ("content-encoding", "gzip"),
        ("transfer-encoding", "chunked"),
        ("location", "other"),
        ("content-range", "0-100"),
        ("trailer", "x-amz-id"),
        ("content-type", "application/xml"),
        ("x-ms-blob-type", "BlockBlob"),
    ] {
        let mut bad = h.clone();
        bad.append(name, value.parse().unwrap());
        assert!(read(bad, ok, xml.clone()).await.is_err());
    }
    h.remove("content-length");
    assert!(read(h.clone(), ok, xml.clone()).await.is_err());
    h.insert("transfer-encoding", "chunked".parse().unwrap());
    assert!(read(h.clone(), ok, xml.clone()).await.is_ok());
    assert!(
        read(h.clone(), ok, format!("{xml}{}", " ".repeat(MAX_XML)))
            .await
            .is_err()
    );
    h.insert("content-type", "text/html".parse().unwrap());
    assert!(read(h, ok, xml).await.is_err());
}
