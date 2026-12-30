use super::*;
use serde_json::{Value, json};
const ID: &str = "20261230_145501_00001_abc23";
fn target() -> Target {
    serde_json::from_value(super::super::example()).unwrap()
}
fn link(phase: &str, token: usize) -> String {
    format!("https://catalog.invalid:8443/v1/statement/{phase}/{ID}/y{token:040x}/{token}").replace(
        "y0000000000000000000000000000000000000000",
        "ybbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
    )
}
fn body(stage: &str, next: Option<&str>) -> Value {
    json!({"id":ID,"infoUri":"https://untrusted.invalid/ignored","warnings":[],"stats":{"state":stage,"queued":false},"nextUri":next})
}
fn data() -> Value {
    let mut v = body("FINISHED", None);
    v["columns"]=json!(Query::Columns.columns().iter().map(|name|json!({"name":name,"type":"varchar","typeSignature":{"rawType":"varchar","arguments":[{"kind":"LONG","value":2147483647_u64}]}})).collect::<Vec<_>>());
    v["data"] = json!([["1", "shape_id", "bigint", "YES", "witness"]]);
    v
}
fn get(
    pages: &mut Pages,
    seen: &mut Queries,
    query: Query,
    header: Header,
    page: &Value,
) -> Result<bool> {
    pages.push(&target(), query, seen, header, page.to_string().as_bytes())
}
fn executing(query: Query) -> (Pages, Queries) {
    let (mut p, mut seen) = (Pages::default(), Queries::default());
    for next in [link("queued", 1), link("queued", 2), link("executing", 0)] {
        assert!(
            !get(
                &mut p,
                &mut seen,
                query,
                Header::Continue,
                &body("QUEUED", Some(&next))
            )
            .unwrap()
        );
    }
    (p, seen)
}
fn control(query: Query) -> Value {
    let mut page = body("FINISHED", None);
    page["updateType"] = json!(query.update_type());
    page["columns"] = json!([]);
    page
}

#[test]
fn r1106_trino_queued_executing_token_transition_keeps_rows_across_pages_without_using_info_uris() {
    let (mut pages, mut seen) = executing(Query::Columns);
    assert!(
        pages
            .path()
            .unwrap()
            .starts_with("/v1/statement/executing/")
    );
    let mut a = data();
    a["stats"]["state"] = json!("RUNNING");
    a["partialCancelUri"] = json!("https://bad.test/do-not-follow");
    a["nextUri"] = json!(link("executing", 1));
    assert!(!get(&mut pages, &mut seen, Query::Columns, Header::Continue, &a).unwrap());
    let mut b = data();
    b["data"][0][0] = json!("2");
    assert!(get(&mut pages, &mut seen, Query::Columns, Header::Continue, &b).unwrap());
    assert!(pages.path().is_none());
    let (tx, rows) = pages.finish().unwrap();
    assert!(tx.is_none() && rows.len() == 2 && rows[0][0] == "1" && rows[1][0] == "2");
    let mut fresh = Pages::default();
    assert!(
        get(
            &mut fresh,
            &mut seen,
            Query::Columns,
            Header::Continue,
            &body("QUEUED", Some(&link("queued", 1)))
        )
        .is_err()
    );
}

#[test]
fn r1106_trino_rejects_cross_origin_redirects_stage_confusion_replay_and_unapproved_paths() {
    let original = link("queued", 1);
    let t = target();
    let accept = |s: &str| advance(&t, ID, None, s);
    let first = accept(&original).unwrap();
    for altered in [
        original.replace("https://", "http://"),
        original.replace("https://", "https://user@"),
        original.replace("invalid:", "invalid.example:"),
        original.replace(":8443", ":443"),
        original.replace("queued", "executing"),
        original.replace(ID, "20261230_145501_00002_abc23"),
        original.replace("statement/", "statement/a/../"),
        original.replace("/queued", "%2fqueued"),
        original.replace("/y", "/x"),
        original.replace("/y", "/yZ"),
        original.replace("/1", "/01"),
        format!("{original}?q=x"),
        format!("{original}#part"),
        format!("{original}/"),
        link("queued", 0),
        link("queued", 2),
    ] {
        assert!(accept(&altered).is_err());
    }
    for target in [link("queued", 1), link("queued", 4), link("executing", 1)] {
        assert!(advance(&t, ID, Some(&first), &target).is_err());
    }
    let second = advance(&t, ID, Some(&first), &link("executing", 0)).unwrap();
    for target in [
        link("queued", 1),
        link("executing", 0),
        link("executing", 2),
    ] {
        assert!(advance(&t, ID, Some(&second), &target).is_err());
    }
}

#[test]
fn r1106_trino_requires_start_and_clear_headers_and_the_matching_terminal_update_type() {
    let tx = Uuid::new_v4();
    for query in [Query::Begin, Query::Rollback] {
        let valid = if query == Query::Begin {
            Header::Started(tx)
        } else {
            Header::Cleared
        };
        for got in [Header::Continue, Header::Cleared, Header::Started(tx)] {
            let (mut p, mut seen) = executing(query);
            let result = get(&mut p, &mut seen, query, got, &control(query));
            assert_eq!(result.is_ok(), got == valid);
            if got == valid {
                let (started, rows) = p.finish().unwrap();
                assert_eq!(started, (query == Query::Begin).then_some(tx));
                assert!(rows.is_empty());
            }
        }
        for (key, v) in [
            ("updateType", json!("COMMIT")),
            ("updateType", Value::Null),
            ("updateCount", json!(0)),
            ("data", json!([["hijack"]])),
        ] {
            let (mut p, mut seen) = executing(query);
            let mut page = control(query);
            page[key] = v;
            assert!(get(&mut p, &mut seen, query, valid, &page).is_err());
        }
    }
    let (mut p, mut seen) = executing(Query::Begin);
    let mut page = control(Query::Begin);
    page["nextUri"] = json!(link("executing", 1));
    get(&mut p, &mut seen, Query::Begin, Header::Started(tx), &page).unwrap();
    assert!(
        get(
            &mut p,
            &mut seen,
            Query::Begin,
            Header::Started(Uuid::new_v4()),
            &control(Query::Begin)
        )
        .is_err()
    );
}

#[test]
fn r1106_trino_drops_partial_rows_and_cursors_on_changed_status_signature_shape_or_query() {
    for case in 0..16 {
        let (mut p, mut seen) = executing(Query::Columns);
        let mut a = data();
        a["stats"]["state"] = json!("RUNNING");
        a["nextUri"] = json!(link("executing", 1));
        get(&mut p, &mut seen, Query::Columns, Header::Continue, &a).unwrap();
        let mut b = data();
        match case {
            0 => b["error"] = json!({"message":"secret"}),
            1 => b["warnings"] = json!([{}]),
            2 => b["stats"]["state"] = json!("QUEUED"),
            3 => b["stats"]["state"] = json!("RUNNING"),
            4 => b["id"] = json!("20261230_145501_00004_abc23"),
            5 => b["columns"][0]["typeSignature"]["arguments"][0]["value"] = json!(1),
            6 => b["columns"][0]["type"] = json!("bigint"),
            7 => b["columns"][0]["name"] = json!("changed"),
            8 => b["columns"] = Value::Null,
            9 => b["nextUri"] = json!("https://bad.example/"),
            10 => b["data"] = json!(vec![vec!["v"; 5]; 32]),
            11 => b["data"] = json!({"segments":[]}),
            12 => b["data"][0][1] = json!("x".repeat(129)),
            13 => b["data"][0][1] = json!("secret\n"),
            14 => b["data"][0][4] = Value::Null,
            _ => b["session"] = json!({}),
        }
        assert!(
            get(&mut p, &mut seen, Query::Columns, Header::Continue, &b).is_err(),
            "{case}"
        );
        assert!(p.path().is_none());
        assert!(get(&mut p, &mut seen, Query::Columns, Header::Continue, &data()).is_err());
        assert!(p.finish().is_err());
    }
}

#[test]
fn r1106_trino_page_byte_and_coordinator_limits_require_a_single_current_query() {
    let mut seen = Queries::default();
    seen.reserve(ID).unwrap();
    for id in [
        ID,
        "20261230_145501_00002_abc24",
        "20261230_145501_00001_abcde#",
        "missing",
        "20261230_145501_00004_loooo",
    ] {
        assert!(seen.reserve(id).is_err());
    }
    let mut p = Pages::default();
    let mut seen = Queries::default();
    for i in 1..=MAX_PAGES {
        assert!(
            !get(
                &mut p,
                &mut seen,
                Query::Columns,
                Header::Continue,
                &body("QUEUED", Some(&link("queued", i)))
            )
            .unwrap()
        );
    }
    assert!(
        get(
            &mut p,
            &mut seen,
            Query::Columns,
            Header::Continue,
            &body("QUEUED", Some(&link("queued", MAX_PAGES + 1)))
        )
        .is_err()
    );
    let page = body("QUEUED", Some(&link("queued", 1))).to_string();
    for raw in [
        page.replace("{\"id\"", "{\"id\":\"unexpected\",\"id\"")
            .replace("\"infoUri\":", "\"id\":\"second\",\"infoUri\":"),
        format!("{page}{}", " ".repeat(MAX_BYTES)),
    ] {
        assert!(
            Pages::default()
                .push(
                    &target(),
                    Query::Columns,
                    &mut Queries::default(),
                    Header::Continue,
                    raw.as_bytes()
                )
                .is_err()
        );
    }
}

#[test]
fn r1106_trino_http_state_never_accepts_duplicate_substituted_or_ambiguous_headers() {
    let mut h = HeaderMap::new();
    h.insert(
        "content-type",
        "application/json; charset=utf-8".parse().unwrap(),
    );
    let parsed = |h: &HeaderMap| headers(StatusCode::OK, Version::HTTP_11, h, false);
    assert_eq!(parsed(&h), Ok(Header::Continue));
    let tx = Uuid::new_v4();
    let id = tx.to_string();
    for (key, value) in [
        ("x-presto-started-transaction-id", id.as_str()),
        ("x-trino-set-role", "role"),
        ("x-trino-set-session", "a=1"),
        ("x-trino-query-data-encoding", "json"),
        ("content-encoding", "gzip"),
        ("location", "https://bad/"),
        ("set-cookie", "a=b"),
        ("content-length", "0"),
        ("content-length", "65537"),
        (START, "00000000-0000-0000-0000-000000000000"),
        (CLEAR, "false"),
        ("content-type", "application/json"),
    ] {
        let mut bad = h.clone();
        bad.append(key, value.parse().unwrap());
        assert!(parsed(&bad).is_err(), "{key}");
    }
    let mut changed = h.clone();
    changed.insert(START, id.parse().unwrap());
    assert_eq!(parsed(&changed), Ok(Header::Started(tx)));
    changed.append(START, id.parse().unwrap());
    assert!(parsed(&changed).is_err());
    h.insert(CLEAR, "true".parse().unwrap());
    assert_eq!(parsed(&h), Ok(Header::Cleared));
    h.insert(START, id.parse().unwrap());
    assert!(parsed(&h).is_err());
    let stop = |h: &HeaderMap| headers(StatusCode::NO_CONTENT, Version::HTTP_11, h, true);
    assert_eq!(stop(&HeaderMap::new()), Ok(Header::Continue));
    assert!(stop(&h).is_err());
    assert!(
        headers(
            StatusCode::NO_CONTENT,
            Version::HTTP_11,
            &HeaderMap::new(),
            false
        )
        .is_err()
    );
}
