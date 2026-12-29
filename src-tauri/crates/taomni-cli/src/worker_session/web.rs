//! Only the approved public-page projection may cross the CLI boundary.
//! No URL, destination, DOM selector or network parameter is accepted.
use super::{Value, operation, size};

pub(super) const FOLLOW: &str = "browser.click";
pub(super) const SNAPSHOT: &str = "browser.snapshot";
const CATALOG: &str = include_str!("../../../../src/orchestration/worker_sessions/web/pages.json");

pub(crate) fn page(id: &str) -> Option<Value> {
    serde_json::from_str::<Vec<Value>>(CATALOG)
        .ok()?
        .into_iter()
        .find(|p| p["id"] == id)
}

pub(crate) fn direction(from: &str, to: &str) -> Option<&'static str> {
    let pages = serde_json::from_str::<Vec<Value>>(CATALOG).ok()?;
    let index = |id: &str| pages.iter().position(|p| p["id"] == id);
    let (a, b) = (index(from)?, index(to)?);
    match (a, b) {
        _ if a + 1 == b => Some("next"),
        _ if a == b + 1 => Some("prev"),
        _ => None,
    }
}

fn valid_source(body: &Value) -> bool {
    let record = &body["source"];
    let Some(from) = record["pageId"].as_str() else {
        return false;
    };
    let Some(source) = page(from) else {
        return false;
    };
    let Some(to) = body["pageId"].as_str() else {
        return false;
    };
    size(body, 9)
        && size(record, 5)
        && record["url"] == source["url"]
        && direction(from, to).is_some_and(|rel| record["relation"] == rel)
        && valid_file(record)
        && record["sha256"] != body["sha256"]
}

fn valid_file(record: &Value) -> bool {
    record["bytes"]
        .as_u64()
        .is_some_and(|b| (1..=524_288).contains(&b))
        && record["sha256"].as_str().is_some_and(|v| {
            v.len() == 64
                && v.bytes()
                    .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
                && v.bytes().any(|c| c != b'0')
        })
}

pub(crate) fn public_name(s: &str) -> bool {
    !s.trim().is_empty()
        && s.trim() == s
        && s.len() <= 192
        && !s.contains(['<', '>', '\\', '@'])
        && !s.contains("://")
        && s.chars().all(|c| {
            c.is_ascii_graphic()
                || matches!(
                    c,
                    ' ' | '\u{2013}'
                        ..='\u{2015}' | '\u{2018}' | '\u{2019}' | '\u{201c}' | '\u{201d}'
                )
        })
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    let Some(page) = body["pageId"].as_str().and_then(page) else {
        return false;
    };
    let Some(headings) = body["headings"].as_array() else {
        return false;
    };
    let valid = match expected["action"].as_str() {
        Some(SNAPSHOT) => size(body, 8),
        Some(FOLLOW) => valid_source(body),
        _ => false,
    };
    valid
        && body["action"] == expected["action"]
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(operation)
        && body["url"] == page["url"]
        && valid_file(body)
        && (1..=24).contains(&headings.len())
        && body["limited"]
            .as_bool()
            .is_some_and(|v| !v || headings.len() == 24)
        && headings[0]["text"] == page["heading"]
        && headings.iter().enumerate().all(|(n, h)| {
            size(h, 2)
                && h["text"].as_str().is_some_and(public_name)
                && if n == 0 {
                    h["level"] == 1
                } else {
                    matches!(h["level"].as_u64(), Some(2 | 3))
                }
        })
}

#[test]
fn r376_cli_accepts_only_the_approved_document_outline_and_no_fetch_options() {
    use serde_json::json;
    let id = "90000000-0000-4000-8000-000000000001";
    let name = "browser-snapshot";
    let mut args = [
        "orchestration",
        name,
        "--operation-id",
        id,
        "--lease-stdin",
        "--json",
    ]
    .map(str::to_owned)
    .to_vec();
    let (_, expected) = super::parse(name, &args).unwrap();
    assert_eq!(expected, json!({"action":SNAPSHOT,"operationId":id}));
    let page = page("rust-slices").unwrap();
    let correct = json!({"action":SNAPSHOT,"operationId":id,"pageId":page["id"],"url":page["url"],"bytes":81,"sha256":"a".repeat(64),"limited":false,
        "headings":[{"level":1,"text":page["heading"]},{"level":2,"text":"Example"}]});
    assert!(valid(&expected, &correct));
    for (key, value) in [
        ("url", json!("https://doc.rust-lang.org/")),
        ("pageId", json!("rust-ownership")),
        ("sha256", json!("0".repeat(64))),
        ("operationId", json!("other")),
        ("limited", json!(true)),
        ("raw", json!("unrelated")),
        (
            "headings",
            json!([{"level":1,"text":page["heading"],"href":"/other"}]),
        ),
        (
            "headings",
            json!([{"level":1,"text":page["heading"]},{"level":2,"text":"X\u{001b}"}]),
        ),
    ] {
        let mut bad = correct.clone();
        bad[key] = value;
        assert!(!valid(&expected, &bad));
    }
    args.extend(["--url".to_owned(), "https://doc.rust-lang.org/".to_owned()]);
    assert!(super::parse(name, &args).is_err());
}

#[test]
fn r386_follow_reply_rejects_a_different_chapter_or_claim_without_the_link_proof() {
    use serde_json::json;
    let id = "90000000-0000-4000-8000-000000000002";
    let name = "browser-follow";
    let mut args = [
        "orchestration",
        name,
        "--operation-id",
        id,
        "--lease-stdin",
        "--json",
    ]
    .map(str::to_owned)
    .to_vec();
    let (_, expected) = super::parse(name, &args).unwrap();
    assert_eq!(expected, json!({"action":FOLLOW,"operationId":id}));
    let start = page("rust-borrowing").unwrap();
    let target = page("rust-slices").unwrap();
    let link = json!({"pageId":start["id"],"url":start["url"],"relation":"next","sha256":"a".repeat(64),"bytes":17});
    let reply = json!({"source":link,"action":FOLLOW,"operationId":id,"pageId":target["id"],"url":target["url"],"sha256":"b".repeat(64),
        "bytes":55,"headings":[{"level":1,"text":target["heading"]}],"limited":false});
    assert!(valid(&expected, &reply));
    for (key, value) in [
        ("relation", json!("prev")),
        ("url", target["url"].clone()),
        ("pageId", json!("rust-ownership")),
        ("bytes", json!(0)),
        ("sha256", reply["sha256"].clone()),
        ("target", json!("removed")),
    ] {
        let mut bad = reply.clone();
        bad["source"][key] = value;
        assert!(!valid(&expected, &bad), "{key}");
    }
    let mut missing = reply.clone();
    missing.as_object_mut().unwrap().remove("source");
    assert!(!valid(&expected, &missing));
    missing["action"] = json!(SNAPSHOT);
    assert!(!valid(&expected, &missing));
    args.push("--next".into());
    assert!(super::parse(name, &args).is_err());
}
