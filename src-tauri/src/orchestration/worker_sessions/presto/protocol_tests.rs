use super::*;
use serde_json::{Value, json};
const ID: &str = "20261230_145501_00001_abc23";
fn target() -> Target {
    serde_json::from_value(super::super::example()).unwrap()
}
fn link(phase: &str, token: usize) -> String {
    format!(
        "https://presto.invalid:8443/v1/statement/{phase}/{ID}/{token}?slug=x00112233445546778899aabbccddeeff"
    )
}
fn body(stage: &str, next: Option<&str>) -> Value {
    json!({"id":ID,"infoUri":"https://untrusted.invalid/ignored","warnings":[],"stats":{"state":stage,"queued":false},"nextUri":next})
}
fn data() -> Value {
    let mut v = body("FINISHED", None);
    v["columns"]=json!(Query::Columns.columns().iter().map(|name|json!({"name":name,"type":"varchar","typeSignature":{"rawType":"varchar","literalArguments":[],"typeArguments":[],"arguments":[{"kind":"LONG_LITERAL","value":2147483647_u64}]}})).collect::<Vec<_>>());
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
    for next in [link("queued", 1), link("queued", 2), link("executing", 1)] {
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
    page["columns"] = json!([{"name":"result","type":"boolean","typeSignature":{"rawType":"boolean","arguments":[],"typeArguments":[],"literalArguments":[]}}]);
    page["data"] = json!([[true]]);
    page
}

#[test]
fn r1116_presto_queued_executing_token_transition_keeps_rows_across_pages_without_using_info_uris()
{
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
    a["nextUri"] = json!(link("executing", 2));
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
fn r1116_presto_rejects_cross_origin_redirects_stage_confusion_replay_and_unapproved_paths() {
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
        original.replace("?slug=x", "?slug=y"),
        original.replace("?slug=x", "?source=a&slug=x"),
        original.replace("/queued/", "/queued/retry/"),
        original.replace("445546", "445556"),
        original.replace("7788", "7778"),
        format!("{original}&targetResultSize=1"),
        format!("{original}&binaryResults=true"),
        original.replace("/1", "/01"),
        format!("{original}?q=x"),
        format!("{original}#part"),
        format!("{original}/"),
        link("queued", 0),
        link("queued", 2),
    ] {
        assert!(accept(&altered).is_err());
    }
    for target in [
        link("queued", 1),
        link("queued", 4),
        link("executing", 2),
        link("executing", 0),
    ] {
        assert!(advance(&t, ID, Some(&first), &target).is_err());
    }
    let second = advance(&t, ID, Some(&first), &link("executing", 1)).unwrap();
    for target in [
        link("queued", 1),
        link("executing", 1),
        link("executing", 3),
        link("executing", 0),
        link("executing", 2).replace("ddeeff", "ddeef0"),
    ] {
        assert!(advance(&t, ID, Some(&second), &target).is_err());
    }
}

#[test]
fn r1116_presto_requires_start_and_clear_headers_and_the_matching_terminal_update_type() {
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
    page["nextUri"] = json!(link("executing", 2));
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
fn r1116_presto_drops_partial_rows_and_cursors_on_changed_status_signature_shape_or_query() {
    for case in 0..23 {
        let (mut p, mut seen) = executing(Query::Columns);
        let mut a = data();
        a["stats"]["state"] = json!("RUNNING");
        a["nextUri"] = json!(link("executing", 2));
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
            15 => b["binaryData"] = json!([]),
            16 => b["columns"][0]["typeSignature"]["arguments"][0]["kind"] = json!("LONG"),
            17 => b["columns"][0]["typeSignature"]["typeArguments"] = json!([{}]),
            18 => b["columns"][0]["typeSignature"]["literalArguments"] = json!([1]),
            19 => b["columns"][0]["typeSignature"]["literalArguments"] = Value::Null,
            20 => b["data"][0][0] = json!(true),
            21 => b["nextUri"] = json!(link("executing", 3).replace("aabb", "abbb")),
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
fn r1116_presto_page_byte_and_coordinator_limits_require_a_single_current_query() {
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
fn r1116_presto_http_state_never_accepts_duplicate_substituted_or_ambiguous_headers() {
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
        ("x-trino-started-transaction-id", id.as_str()),
        ("x-presto-set-role", "role"),
        ("x-presto-set-session", "a=1"),
        ("x-presto-query-data-encoding", "json"),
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

#[test]
fn r1116_presto_first_queued_get_can_finish_without_an_executing_cursor_but_post_cannot() {
    for query in [Query::Columns, Query::Rollback] {
        let (frame, h) = if query == Query::Columns {
            (data(), Header::Continue)
        } else {
            (control(query), Header::Cleared)
        };
        assert!(
            get(
                &mut Pages::default(),
                &mut Queries::default(),
                query,
                h,
                &frame
            )
            .is_err()
        );
        let (mut p, mut seen) = (Pages::default(), Queries::default());
        let opening = body("WAITING_FOR_PREREQUISITES", Some(&link("queued", 1)));
        assert!(!get(&mut p, &mut seen, query, Header::Continue, &opening).unwrap());
        assert!(get(&mut p, &mut seen, query, h, &frame).unwrap());
        let (_, rows) = p.finish().unwrap();
        assert_eq!(rows.len(), usize::from(query == Query::Columns));
    }
}
#[test]
fn r1116_presto_control_terminal_must_be_one_boolean_true_not_trino_empty_columns() {
    for i in 0..9 {
        let q = Query::Rollback;
        let (mut p, mut seen) = executing(q);
        let mut page = control(q);
        match i {
            0 => page["data"] = json!([[false]]),
            1 => page["data"] = json!([["true"]]),
            2 => page["data"] = json!([[true, true]]),
            3 => page["columns"][0]["name"] = json!("status"),
            4 => page["columns"][0]["type"] = json!("varchar"),
            5 => {
                page["columns"][0]["typeSignature"]["arguments"] =
                    json!([{"kind":"LONG_LITERAL","value":1}])
            }
            6 => page["data"] = json!([[true], [true]]),
            7 => page["data"] = Value::Null,
            _ => {
                page["columns"] = json!([]);
                page["data"] = Value::Null
            }
        }
        assert!(
            get(&mut p, &mut seen, q, Header::Cleared, &page).is_err(),
            "{i}"
        );
        assert!(p.finish().is_err());
    }
}
#[test]
fn r1116_presto_disallows_implicit_registration_change_midpage_or_an_early_queued_payload() {
    let mut p = Pages::default();
    let mut seen = Queries::default();
    let opening = body("QUEUED", Some(&link("queued", 1)));
    assert!(!get(&mut p, &mut seen, Query::Attest, Header::Continue, &opening).unwrap());
    assert!(get(&mut p, &mut seen, Query::Columns, Header::Continue, &data()).is_err());
    for mut head in [body("RUNNING", Some(&link("queued", 1))), data()] {
        head["nextUri"] = json!(link("queued", 1));
        assert!(
            get(
                &mut Pages::default(),
                &mut Queries::default(),
                Query::Columns,
                Header::Continue,
                &head
            )
            .is_err()
        );
    }
}
