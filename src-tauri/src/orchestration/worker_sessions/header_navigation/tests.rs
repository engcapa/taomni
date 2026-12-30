use super::*;

fn select(role: &str, ordinal: u8, occurrence: u8, line: u32, character: u32) -> Value {
    json!({"view":"publicHeaders","kind":role,"ordinal":ordinal,
        "occurrence":occurrence,"line":line,"character":character,"identifier":"total",
        "sha256":match ordinal {0=>"a",1=>"b",_=>"c"}.repeat(64)})
}
fn parse(choice: Value) -> Selection {
    serde_json::from_value(choice).unwrap()
}
fn sample() -> Value {
    let span = |n: u32| json!({"start":{"line":1,"character":n},"end":{"line":1,"character":n+5}});
    json!({"action":"lsp.references","view":"publicHeaders","exitCode":0,"sha256":"a".repeat(64),
        "headerDigests":["b".repeat(64),"c".repeat(64)],"headerDefinition":{"ordinal":2,"range":span(11)},
        "query":{"identifier":"total","position":{"line":1,"character":20},"dryRun":false},
        "references":{"source":[span(20),span(30)],"headers":[[],[span(11)]]}})
}

#[test]
fn r1006_only_the_original_selected_use_definition_and_reported_references_can_be_reviewed() {
    let report = sample();
    for valid in [
        select("origin", 0, 0, 1, 20),
        select("definition", 2, 0, 1, 11),
        select("reference", 0, 1, 1, 20),
        select("reference", 0, 2, 1, 30),
        select("reference", 2, 1, 1, 11),
    ] {
        parse(valid).validate(&report).unwrap();
    }
    for invalid in [
        select("origin", 0, 0, 1, 30),
        select("origin", 1, 0, 1, 20),
        select("origin", 0, 1, 1, 20),
        select("reference", 0, 1, 1, 30),
        select("reference", 1, 1, 1, 11),
        select("reference", 2, 2, 1, 11),
        select("reference", 2, 0, 1, 11),
        select("reference", 9, 1, 1, 11),
        select("reference", 2, 129, 1, 11),
        select("definition", 1, 0, 1, 11),
        select("definition", 2, 1, 1, 11),
        select("definition", 2, 0, 1, 12),
        select("definition", 2, 0, 8192, 11),
        select("definition", 2, 0, 1, u32::MAX),
    ] {
        assert!(
            parse(invalid.clone()).validate(&report).is_err(),
            "{invalid}"
        );
    }
    for (key, other) in [
        ("identifier", json!("count")),
        ("sha256", json!("b".repeat(64))),
        ("view", json!("publicHeader")),
    ] {
        let mut selected = select("definition", 2, 0, 1, 11);
        selected[key] = other;
        assert!(parse(selected).validate(&report).is_err());
    }
    for (key, v) in [
        (
            "query",
            json!({"identifier":"total","dryRun":true,"replacement":"result"}),
        ),
        ("exitCode", json!(1)),
        ("action", json!("lsp.rename")),
    ] {
        let mut bad = report.clone();
        bad[key] = v;
        assert!(
            parse(select("definition", 2, 0, 1, 11))
                .validate(&bad)
                .is_err()
        );
    }
}

#[test]
fn r1006_single_and_grouped_header_answers_remain_disjoint_even_with_the_same_token() {
    let span = json!({"start":{"line":1,"character":11},"end":{"line":1,"character":16}});
    let mut report = sample();
    report["view"] = json!("publicHeader");
    report["headerSha256"] = json!("b".repeat(64));
    report["headerDefinition"] = span.clone();
    report["references"]["header"] = json!([span]);
    for (role, occurrence) in [("definition", 0), ("reference", 1)] {
        let mut choice = select(role, 1, occurrence, 1, 11);
        assert!(parse(choice.clone()).validate(&report).is_err());
        choice["view"] = json!("publicHeader");
        parse(choice.clone()).validate(&report).unwrap();
        choice["ordinal"] = json!(2);
        assert!(parse(choice).validate(&report).is_err());
    }
    report["action"] = json!("lsp.definition");
    let mut fabricated = select("reference", 1, 1, 1, 11);
    fabricated["view"] = json!("publicHeader");
    assert!(parse(fabricated).validate(&report).is_err());
}

#[test]
fn r1006_disclosure_is_one_untrimmed_public_line_and_no_hidden_literal_or_partial_token() {
    let target = parse(select("origin", 0, 0, 1, 4));
    let data = b"#include \"sum.hpp\"\r\nint total = add(7);  \r\nint unseen = 5;\r\n";
    assert_eq!(target.line(data).unwrap().as_str(), "int total = add(7);  ");
    for row in [
        "int total_ = 3;",
        "int total2 = 3;",
        "int$total = 3;",
        "intxtotal();",
        "int total = 1; // private",
        "int total = 1; /* document */",
        "int total = \"abcdef\";",
        "int total = password;",
        "int total = sensitiveToken;",
        "int total = 0x0123456789abcdefabcdefabcd;",
        "int total = 7;\u{202e}",
        "int total = 7;\u{200b}",
        "int total = 7;\u{1b}[31m",
        "int total = 7;\t",
        "int total = 7; /home/a",
        "int total = 7; user@example.com",
        "int total = '\\n';",
        "int total = 7; #define X",
        "int total = 7; é",
    ] {
        assert!(
            target
                .line(format!("prior\n{row}\nnext").as_bytes())
                .is_err(),
            "{row:?}"
        );
    }
    let limit = format!("int total;{}", " ".repeat(230));
    assert_eq!(
        target
            .line(format!("first\n{limit}").as_bytes())
            .unwrap()
            .len(),
        240
    );
    assert!(target.line(format!("first\n{limit} ").as_bytes()).is_err());
    assert!(target.line(b"first\n\xff").is_err());
    assert!(target.line(b"first").is_err());
    assert!(
        parse(select("origin", 0, 0, 1, u32::MAX))
            .line(data)
            .is_err()
    );
    for name in [
        "src/file.cpp",
        "../../sum.cpp",
        "key.hpp",
        "secrets.cpp",
        "data.cpp.bak",
        "a\0.cpp",
    ] {
        assert!(!public_label(name, true), "{name}");
    }
    assert!(public_label("sum.cpp", true));
    assert!(public_label("sum.hpp", false));
}

#[test]
fn r1006_owner_commands_cannot_request_a_path_neighbor_rename_target_or_arbitrary_line_count() {
    let choice = select("origin", 0, 0, 1, 20);
    let read = |cmd: Value| {
        serde_json::from_value::<Request>(json!({
        "subscriptionId":"s","operationId":"id","command":cmd}))
    };
    let review = json!({"type":"review","selection":choice});
    let mut show = json!({"type":"show","selection":choice,"ticket":"t","proof":"p","publicLine":true,"ownerOnly":true});
    assert!(read(review.clone()).is_ok() && read(show.clone()).is_ok());
    for key in [
        "path", "uri", "file", "target", "text", "range", "length", "offset", "context", "rename",
        "query", "cwd",
    ] {
        let mut extra = review.clone();
        extra[key] = json!("unapproved");
        assert!(read(extra).is_err());
        let mut altered = show.clone();
        altered["selection"][key] = json!("other");
        assert!(read(altered).is_err());
    }
    show.as_object_mut().unwrap().remove("ownerOnly");
    assert!(read(show).is_err());
    assert!(read(json!({"type":"rename","selection":choice})).is_err());
}

#[test]
fn r1006_one_pending_ticket_yields_one_distinct_timed_display_and_cannot_be_replayed() {
    let slot = Slot::default();
    let first = slot.review("p".into(), 120_000, 10).unwrap();
    let id = first["ticket"].as_str().unwrap();
    assert_eq!(first["expiresAtMs"], 20_010);
    assert!(slot.check(id, "p", 11, false).is_err());
    let show = slot.show(id, "p", true, 120_000, 20).unwrap();
    let next = show["ticket"].as_str().unwrap();
    assert_ne!(next, id);
    assert_eq!(show["expiresAtMs"], 10_020);
    assert!(slot.show(id, "p", true, 120_000, 21).is_err());
    assert!(slot.show(next, "p", true, 120_000, 21).is_err());
    assert!(slot.check(id, "p", 21, true).is_err());
    assert!(slot.review("new".into(), 120_000, 22).is_err());
    assert!(slot.check(next, "other", 23, true).is_err());
    assert_eq!(
        slot.check(next, "p", 24, false).unwrap()["status"],
        "current"
    );
    assert_eq!(
        slot.check(next, "p", 25, true).unwrap()["status"],
        "dismissed"
    );
    assert!(slot.check(next, "p", 26, false).is_err());
    let another = slot.review("other".into(), 31, 29).unwrap();
    assert_eq!(another["expiresAtMs"], 31);
    let result = slot
        .show(another["ticket"].as_str().unwrap(), "other", true, 31, 30)
        .unwrap();
    assert_eq!(result["expiresAtMs"], 31);
    assert!(
        slot.check(result["ticket"].as_str().unwrap(), "other", 31, false)
            .is_err()
    );
}

#[test]
fn r1006_superseded_expired_withdrawn_and_mismatched_grants_cannot_reveal_or_cancel_a_new_one() {
    let slot = Slot::default();
    let first = slot.review("p".into(), 60_000, 1).unwrap();
    let review = || {
        slot.review("p".into(), 60_000, 5).unwrap()["ticket"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let withdrawn = review();
    assert!(
        slot.check(first["ticket"].as_str().unwrap(), "p", 5, true)
            .is_err()
    );
    slot.check(&withdrawn, "p", 6, true).unwrap();
    assert!(slot.show(&withdrawn, "p", true, 60_000, 7).is_err());
    for (proof, approved, at) in [("bad", true, 10), ("p", false, 15), ("p", true, 20_005)] {
        let token = review();
        assert!(slot.show(&token, proof, approved, 60_000, at).is_err());
        assert!(slot.show(&token, "p", true, 60_000, at + 1).is_err());
    }
}
