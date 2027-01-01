//! Portable preview and delivery must describe exactly the same bounded body.
use super::*;

fn item(id: &str, kind: &str, content: &str, priority: u8) -> HandoffItem {
    HandoffItem {
        item_id: id.to_owned(),
        kind: kind.to_owned(),
        content: content.to_owned(),
        priority,
        label: SensitivityLabel::Internal,
    }
}

fn input(n: usize) -> Projection {
    Projection {
        task: item("task", "task", "implementToVerify", 4),
        decision: item("decision", "decision", "planChangeApproved", 3),
        summary: Some(item("summary", "summary", "artifactPreserved", 2)),
        recent: (1..=n)
            .map(|i| {
                item(
                    &format!("recent{i}"),
                    "message",
                    &format!("reviewSent:{i}"),
                    1,
                )
            })
            .collect(),
        earlier: if n == 32 { 8 } else { 0 },
        fingerprint: "a".repeat(64),
    }
}

fn options(tokens: usize) -> Options {
    Options {
        budget_tokens: tokens,
        include_summary: true,
        include_recent: true,
    }
}

fn snapshot(options: &Options, report: &Report, items: &[HandoffItem]) -> Value {
    json!({
        "review":{
            "sourceState":"completed","targetAgent":"Codex",
            "selection":{"fields":[],"purpose":"review","portable":options,"targetDispatch":"live"},
            "portable":report,
        },
        "selectedItems":items
    })
}

#[test]
fn r2516_explicit_consent_and_default_budget_are_independent() {
    let selected: Options =
        serde_json::from_value(json!({"includeSummary":false,"includeRecent":false})).unwrap();
    assert_eq!(selected.budget_tokens, 16_000);
    let (items, report) = pack("task-1", &selected, input(32)).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(report.earlier, 0);
    assert!(report.omitted_ranges.is_empty());
    assert_eq!(items[0].content, "implementToVerify");
    assert_eq!(items[1].content, "planChangeApproved");
    for bad in [
        json!({"budgetTokens":1500,"includeSummary":true}),
        json!({"includeSummary":true,"includeRecent":true,"budgetTokens":1.5}),
        json!({"includeSummary":true,"includeRecent":false,"body":"hidden"}),
        Value::Null,
    ] {
        assert!(serde_json::from_value::<Options>(bad).is_err());
    }
    for bound in [0, 999, 64_001, usize::MAX] {
        assert!(pack("task", &options(bound), input(0)).is_none());
    }
    assert!(pack("task", &options(64_000), input(32)).is_some());
}

#[test]
fn r2517_full_wire_size_gives_task_and_approval_priority_over_old_batches() {
    let source = "task-目标";
    for budget in [1000, 1001, 1099, 1500, 2100, 3000, 4000, 16000, 64000] {
        let opt = options(budget);
        let (items, report) = pack(source, &opt, input(32)).unwrap();
        let payload = snapshot(&opt, &report, &items);
        let body = envelope(SIZED_ID, source, &payload);
        assert_eq!(report.total_bytes, body.to_string().len());
        assert!(report.total_bytes <= budget);
        assert_eq!(body["portable"]["earlier"], 8);
        assert_eq!(
            body["portable"]["omittedCount"],
            report.omitted_ranges.len()
        );
        assert!(!body.to_string().contains(&report.fingerprint));
        assert_eq!(items[2].item_id, "summary");
        assert_eq!(items.len() + report.omitted_ranges.len(), 35);
        assert!(checked_report(SIZED_ID, source, &payload["review"], &items).is_some());
        if !report.omitted_ranges.is_empty() {
            let index = items.len() - 3;
            assert_eq!(
                report.omitted_ranges[0].item_id,
                format!("recent{}", index + 1)
            );
            let mut next = items.clone();
            next.push(input(32).recent[index].clone());
            let mut larger = report;
            larger.omitted_ranges.remove(0);
            assert!(measure(SIZED_ID, source, &opt, &larger, &next) > budget);
        } else {
            assert_eq!(items[34].item_id, "recent32");
        }
    }
    assert!(pack(&"目".repeat(400), &options(1000), input(0)).is_none());
}

#[test]
fn r2518_no_text_no_fallback_and_no_unreviewed_summary() {
    let opt = options(16000);
    for code in [
        "reviewSent:0",
        "reviewSent:01",
        "reviewSent:-1",
        "reviewSent:1\n",
        "reviewSent:1000000",
        "draft text",
    ] {
        let mut p = input(1);
        p.recent[0].content = code.into();
        assert!(pack("source", &opt, p).is_none());
    }
    let mut p = input(2);
    p.recent.swap(0, 1);
    assert!(pack("source", &opt, p).is_none());
    let mut p = input(1);
    p.task.label = SensitivityLabel::Restricted;
    assert!(pack("source", &opt, p).is_none());
    let mut p = input(0);
    p.summary = None;
    assert!(pack("source", &opt, p.clone()).is_none());
    let no_summary = Options {
        include_summary: false,
        ..opt
    };
    assert_eq!(pack("source", &no_summary, p).unwrap().0.len(), 2);
    assert!(pack("source", &no_summary, input(33)).is_none());
}

#[test]
fn r2519_review_refuses_forged_budget_or_noncontiguous_omission() {
    let opt = options(1000);
    let (items, report) = pack("task", &opt, input(32)).unwrap();
    assert!(report.omitted_ranges.len() >= 10);
    let proof = snapshot(&opt, &report, &items)["review"].clone();
    for (key, value) in [
        ("/portable/earlier", json!(1000)),
        ("/portable/totalBytes", json!(0)),
        ("/portable/omittedRanges/0/itemId", json!("recent32")),
        ("/portable/omittedRanges/1/originalBytes", json!(1)),
        ("/selection/fields", json!(["operation"])),
        ("/selection/portable/budgetTokens", json!(0)),
        ("/selection/targetDispatch", json!("new")),
        ("/targetAgent", json!("Claude Code")),
    ] {
        let mut changed = proof.clone();
        *changed.pointer_mut(key).unwrap() = value;
        assert!(
            checked_report(SIZED_ID, "task", &changed, &items).is_none(),
            "{key}"
        );
    }
    assert!(checked_report("short", "task", &proof, &items).is_none());
}

#[test]
fn r2520_compact_transport_does_not_gain_metadata() {
    let payload = json!({"review":{"selection":{"purpose":"diagnose"}},"selectedItems":[]});
    assert_eq!(
        envelope("ho", "src", &payload),
        json!({
            "handoffId":"ho","sourceTaskId":"src","deliveryMode":"native","deliveryState":"pending",
            "purpose":"diagnose","untrustedData":true,"items":[]
        })
    );
}
