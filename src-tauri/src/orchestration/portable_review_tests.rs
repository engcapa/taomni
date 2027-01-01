//! In-memory service commands. The approved plan, its worktree metadata and
//! the review batches use deterministic fixtures, never a real checkout.
use super::*;
use crate::orchestration::portable_source::tests::fixture;

#[path = "handoff_omitted_tests.rs"]
mod omitted_tests;

fn plan(lead: &str, batches: usize) -> Fixture {
    let (svc, run, source, target) = fixture(lead, true, batches);
    Fixture {
        svc,
        run,
        source,
        target,
        human: AuthenticatedPrincipal::desktop_human("main", now_ms()),
    }
}

fn request(f: &Fixture, budget: usize) -> Value {
    let mut p = f.query();
    p["fields"] = json!([]);
    p["purpose"] = json!("review");
    p["portable"] = json!({"budgetTokens":budget,"includeSummary":true,"includeRecent":true});
    p
}

fn viewer(f: &Fixture) -> AuthenticatedPrincipal {
    let (dispatch,epoch):(String,i64)=f.svc.store_guard().unwrap().conn.query_row(
        "SELECT d.id,d.epoch FROM tasks t JOIN dispatches d ON d.id=t.active_dispatch_id WHERE t.id=?1",
        [&f.target],|r|Ok((r.get(0)?,r.get(1)?))
    ).unwrap();
    AuthenticatedPrincipal {
        role: PrincipalRole::Worker,
        channel: "local-ipc".into(),
        subject: format!("worker:{}", f.target),
        run_id: Some(f.run.clone()),
        dispatch_id: Some(dispatch),
        epoch: Some(epoch as u64),
        audience: "cli".into(),
        device_id: None,
        authenticated_at_ms: now_ms(),
    }
}

#[test]
fn r2516_portable_review_posts_one_exact_body_then_waits_for_the_real_addressee() {
    for lead in ["Claude Code", "ACP · Gemini"] {
        let f = plan(lead, 12);
        let start = f.counts();
        let p = request(&f, 1000);
        let r = f.send("portable-review", "handoff.prepare", p.clone());
        assert!(r.ok, "{r:?}");
        let view = r.result.unwrap();
        assert_eq!(view["selection"], p);
        assert!(!view.to_string().contains("fingerprint"));
        assert_eq!(view["budgetBytes"], 1000);
        assert_eq!(view["selectedItems"][0]["content"], "implementToVerify");
        assert_eq!(view["selectedItems"][1]["content"], "planChangeApproved");
        assert_eq!(view["selectedItems"][2]["content"], "artifactPreserved");
        let omissions = view["omittedRanges"].as_array().unwrap();
        assert!(!omissions.is_empty());
        assert_eq!(
            view["selectedItems"].as_array().unwrap().len() + omissions.len(),
            15
        );
        let sent = f.confirm("portable-send", &view, "native");
        assert!(sent.ok, "{sent:?}");
        let receipt = sent.result.unwrap();
        assert_eq!(receipt["deliveryState"], "pending");
        assert_eq!(
            f.confirm("portable-send", &view, "native").result,
            Some(receipt.clone())
        );
        assert!(!f.send("portable-duplicate", "handoff.prepare", p).ok);
        assert_eq!(f.counts(), (start.0 + 1, start.1 + 1, start.2 + 1));
        let worker = viewer(&f);
        let held = invoke(
            &f.svc,
            &worker,
            "portable-collect",
            "mail.check",
            json!({"mailboxId":f.target}),
        );
        assert!(held.ok, "{held:?}");
        let deliveries = held.result.unwrap();
        let delivery = deliveries["deliveries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["deliveryId"] == receipt["deliveryId"])
            .unwrap();
        let raw = delivery["payload"].as_str().unwrap();
        let body: Value = serde_json::from_str(raw).unwrap();
        assert_eq!(view["totalBytes"], raw.len());
        assert!(raw.len() <= 1000);
        assert_eq!(body["items"], view["selectedItems"]);
        assert_eq!(body["portable"]["omittedCount"], omissions.len());
        assert_eq!(body["portable"]["earlier"], 0);
        assert!(body.get("review").is_none() && body.get("selection").is_none());
        let ack = invoke(
            &f.svc,
            &worker,
            "portable-ack",
            "mail.ack",
            json!({
                "mailboxId":f.target,"deliveryId":delivery["deliveryId"],
                "consumerGeneration":delivery["consumerGeneration"]
            }),
        );
        assert!(ack.ok, "{ack:?}");
        let state: String = f
            .svc
            .store_guard()
            .unwrap()
            .conn
            .query_row(
                "SELECT delivery_state FROM handoffs WHERE id=?1",
                [view["handoffId"].as_str().unwrap()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(state, "injected");
    }
}

#[test]
fn r2517_budget_or_omission_changes_abort_confirmation_before_enqueue() {
    for sql in [
        "UPDATE handoffs SET budget_bytes=budget_bytes+1 WHERE id=?1",
        "UPDATE handoffs SET omitted_ranges_json='[]' WHERE id=?1",
        "UPDATE handoffs SET allowed_item_ids_json=json_set(allowed_item_ids_json,'$.review.portable.earlier',9) WHERE id=?1",
    ] {
        let f = plan("Claude Code", 12);
        let r = f.send("review-terms", "handoff.prepare", request(&f, 1000));
        assert!(r.ok, "{r:?}");
        let v = r.result.unwrap();
        assert!(!v["omittedRanges"].as_array().unwrap().is_empty());
        let counts = f.counts();
        f.update(sql, v["handoffId"].as_str().unwrap());
        assert!(!f.confirm("confirm-terms", &v, "native").ok);
        assert_eq!(f.counts(), counts);
    }
}

#[test]
fn r2518_invalid_selection_does_not_replace_a_still_revocable_preview() {
    let f = plan("Claude Code", 0);
    let mut p = request(&f, 16000);
    p["portable"]
        .as_object_mut()
        .unwrap()
        .remove("budgetTokens");
    let preview = f.send("portable-default", "handoff.prepare", p);
    assert!(preview.ok, "{preview:?}");
    let v = preview.result.unwrap();
    assert_eq!(v["selection"]["portable"]["budgetTokens"], 16000);
    let before = f.counts();
    for (i, (key, value)) in [
        ("fields", json!(["taskState"])),
        ("purpose", json!("diagnose")),
        ("portable", Value::Null),
        ("portable", json!({"includeRecent":true})),
        (
            "portable",
            json!({"includeRecent":true,"includeSummary":true,"budgetTokens":64001}),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut bad = request(&f, 1000);
        bad[key] = value;
        assert!(!f.send(&format!("invalid-{i}"), "handoff.prepare", bad).ok);
    }
    assert!(f.confirm("portable-revoke", &v, "revoke").ok);
    assert_eq!(f.counts(), before);
}

#[test]
fn r2519_explicit_portable_request_cannot_upgrade_an_unrelated_task() {
    let f = Fixture::setup();
    let before = f.counts();
    assert!(
        !f.send("ordinary-pair", "handoff.prepare", request(&f, 16000))
            .ok
    );
    assert_eq!(f.counts(), before);
}

#[test]
fn r2520_only_the_original_unlocked_main_owner_can_confirm() {
    let f = plan("Claude Code", 1);
    let r = f.send("portable-owner", "handoff.prepare", request(&f, 16000));
    assert!(r.ok, "{r:?}");
    let view = r.result.unwrap();
    let before = f.counts();
    let observer = AuthenticatedPrincipal::desktop_human("detached", now_ms());
    let wrong = invoke(
        &f.svc,
        &observer,
        "wrong-owner",
        "handoff.confirm",
        decision(&view, "native"),
    );
    assert!(!wrong.ok);
    f.svc.on_vault_locked(now_ms()).unwrap();
    assert!(!f.confirm("locked", &view, "native").ok);
    f.svc.on_vault_unlocked();
    assert!(!f.confirm("expired-after-unlock", &view, "native").ok);
    assert_eq!(f.counts(), before);
}
