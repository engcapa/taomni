//! Use real approval, event, reservation and follow-up paths. The input
//! witness is synthetic here. Release tests exercise actual public files.
use super::*;
use crate::orchestration::acp_document::Original;

const WIN_GROUP: &str = "windows-lpac-workspace-v1";
const MAC_GROUP: &str = "macos-wasi-workspace-v1";

fn seeded(mode: &str, n: usize) -> Ready {
    let mut r = Ready::new(mode);
    r.original = Some(Arc::new(
        Original::fixture(&r.f.owner, &r.f.claim, &r.f.pin, n).unwrap(),
    ));
    r
}

fn request(view: &Value) -> Value {
    json!({"type":"followContext","text":PROMPT,"review":view["review"],"confirmed":true,
        "useOriginal":true,"original":view["conversation"]["original"]})
}

fn approve(r: &Ready) -> Staged {
    let view = r.preview().unwrap();
    let (receipt, item) = queue(r, "main", request(&view), answer()).unwrap();
    assert_eq!(receipt["original"], view["conversation"]["original"]);
    assert_eq!(receipt["turn"], 2);
    item
}

#[tokio::test]
async fn r686_each_offline_mode_discloses_its_original_immutable_input_without_sending_another_copy()
 {
    for (mode, files, kind) in [
        (WIN, 1, "document"),
        (MAC, 1, "document"),
        (WIN_GROUP, 2, "snapshot"),
        (MAC_GROUP, 8, "snapshot"),
    ] {
        let mut r = seeded(mode, files);
        let view = r.preview().unwrap();
        let original = &view["conversation"]["original"];
        assert_eq!(original.as_object().unwrap().len(), 3);
        assert_eq!(original["kind"], kind);
        assert_eq!(original["files"], files);
        assert_eq!(original["release"].as_str().unwrap().len(), 64);
        assert_eq!(view["conversation"]["canFollow"], true);
        assert!(queue(&r, "main", action(&view), answer()).is_err());
        let item = approve(&r);
        assert!(queue(&r, "main", request(&view), answer()).is_err());
        let sent = take(&mut r, item, "private-nonce");
        assert_eq!(sent.text.as_str(), PROMPT);
        assert!(sent.history.same_process_input(r.original.as_ref()));
        assert!(!sent.history.same_process_input(None));
        assert_eq!(counts(&r), (0, 1));
        let s = r.f.owner.store_guard().unwrap();
        let events: String = s
            .conn
            .query_row(
                "SELECT group_concat(projection_json) FROM events",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let audit: String = s
            .conn
            .query_row(
                "SELECT result FROM audit_log WHERE policy='acp.text.follow.v1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        for denied in [
            original["release"].as_str().unwrap(),
            "private-nonce",
            ANSWER,
            PROMPT,
        ] {
            assert!(!events.contains(denied) && !audit.contains(denied));
        }
        assert_eq!(events.matches("releaseAuthorized").count(), 1);
    }
}

#[tokio::test]
async fn r686_reference_mode_count_and_separate_owner_disclosure_must_all_match() {
    let r = seeded(WIN_GROUP, 3);
    let other = seeded(WIN_GROUP, 3);
    let v = r.preview().unwrap();
    let cmd = request(&v);
    let foreign = other.preview().unwrap()["conversation"]["original"].clone();
    for name in ["useOriginal", "confirmed"] {
        let mut missing = cmd.clone();
        missing.as_object_mut().unwrap().remove(name);
        assert!(serde_json::from_value::<Request>(r.request(missing)).is_err());
        let mut no = cmd.clone();
        no[name] = json!(false);
        assert!(queue(&r, "main", no, answer()).is_err());
    }
    for (key, value) in [
        ("files", json!(2)),
        ("release", json!("a".repeat(64))),
        ("kind", json!("document")),
    ] {
        let mut bad = cmd.clone();
        bad["original"][key] = value;
        assert!(queue(&r, "main", bad, answer()).is_err());
    }
    for key in ["path", "text", "newToken", "payload", "snapshot", "resume"] {
        let mut bad = cmd.clone();
        bad["original"][key] = json!("unexpected");
        assert!(serde_json::from_value::<Request>(r.request(bad)).is_err());
    }
    let mut changed = cmd.clone();
    changed["original"] = foreign;
    assert!(queue(&r, "main", changed, answer()).is_err());
    assert!(queue(&r, "detached", cmd.clone(), answer()).is_err());
    let plain = first();
    let mut changed = cmd.clone();
    changed["review"] = plain.preview().unwrap()["review"].clone();
    assert!(queue(&plain, "main", changed, answer()).is_err());
    assert_eq!(counts(&r), (0, 0));
    assert_eq!(counts(&plain), (0, 0));
    assert!(queue(&r, "main", cmd, answer()).is_ok());
}

#[tokio::test]
async fn r686_unverified_release_or_reconstructed_settings_cannot_issue_a_fresh_prompt() {
    for mode in [WIN, MAC_GROUP] {
        let mut r = seeded(mode, if mode == WIN { 1 } else { 5 });
        let previous = r.preview().unwrap();
        r.original = None;
        let still_readable = r.preview().unwrap();
        assert!(still_readable.get("conversation").is_none());
        assert!(queue(&r, "main", request(&previous), answer()).is_err());
        assert!(queue(&r, "main", action(&still_readable), answer()).is_err());
        assert_eq!(counts(&r), (0, 0));
        assert!(
            r.decide(still_readable["review"].as_str().unwrap(), false, true)
                .is_ok()
        );
    }
}

#[tokio::test]
async fn r686_only_a_valid_snapshot_size_or_one_inline_document_can_seal_a_release() {
    for (mode, files) in [(MAC, 0), (WIN, 2), (WIN_GROUP, 1), (MAC_GROUP, 9)] {
        let r = Ready::new(mode);
        assert!(Original::fixture(&r.f.owner, &r.f.claim, &r.f.pin, files).is_err());
        let s = r.f.owner.store_guard().unwrap();
        assert_eq!(
            s.conn
                .query_row(
                    "SELECT count(*) FROM events WHERE event_type='dispatch.acp_document'",
                    [],
                    |r| r.get::<_, u32>(0)
                )
                .unwrap(),
            0
        );
        assert!(
            r.f.pin
                .verify_text_plan(&s, &r.f.claim.task_id, "acp-v2")
                .is_ok()
        );
    }
}

const FAULTS: &[&str] = &[
    "DELETE FROM events WHERE event_type='dispatch.acp_document'",
    "UPDATE events SET projection_json='{}' WHERE event_type='dispatch.acp_document'",
    "UPDATE events SET revision=2 WHERE event_type='dispatch.acp_document'",
    "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
      SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE event_type='dispatch.acp_document'",
    "DELETE FROM settings WHERE key GLOB 'acp.text.plan.v1.released.*'",
    "UPDATE settings SET updated_at=updated_at-1 WHERE key GLOB 'acp.text.plan.v1.released.*'",
    "UPDATE settings SET updated_at=updated_at-1 WHERE key GLOB 'acp.text.plan.v1.document.*'",
    "UPDATE runs SET pinned_base_commit='changed'",
    "UPDATE tasks SET spec_json=json_set(spec_json,'$.turnMode','strict')",
];

#[tokio::test]
async fn r686_release_evidence_is_checked_at_read_and_again_at_personal_approval() {
    let r = seeded(MAC_GROUP, 2);
    let before = r.preview().unwrap();
    for change in FAULTS {
        sql(&r, &format!("SAVEPOINT before_change;{change}"));
        let view = r.preview().unwrap();
        assert!(view.get("conversation").is_none(), "{change}");
        assert!(
            queue(&r, "main", request(&before), answer()).is_err(),
            "{change}"
        );
        assert_eq!(counts(&r), (0, 0));
        sql(&r, "ROLLBACK TO before_change;RELEASE before_change");
    }
    let mut delayed = request(&before);
    delayed["text"] = json!("  padded");
    assert!(queue(&r, "main", delayed, answer()).is_err());
    assert_eq!(counts(&r), (0, 0));
    assert!(queue(&r, "main", request(&before), answer()).is_ok());
}

#[tokio::test]
async fn r686_after_dequeue_the_last_write_still_demands_the_original_actor_event_grant_and_vault()
{
    let mut r = seeded(WIN, 1);
    let pending = approve(&r);
    let sent = take(&mut r, pending, "private-nonce");
    let other = seeded(WIN, 1);
    assert!(!sent.history.same_process_input(other.original.as_ref()));
    let allowed = || {
        sent.history
            .delivery(
                &r.f.owner.store_guard().unwrap(),
                &r.f.owner,
                &r.f.claim,
                &r.f.pin,
                "local",
            )
            .is_ok()
    };
    assert!(allowed());
    for change in FAULTS.iter().copied().chain([
        "DELETE FROM audit_log WHERE policy='acp.text.follow.v1'",
        "UPDATE grants SET revoked_at=2",
        "UPDATE settings SET value_json='false' WHERE key GLOB 'acp.text.plan.v1.released.*'",
        "DELETE FROM settings WHERE key GLOB 'acp.text.plan.v1.document.*'",
    ]) {
        sql(&r, &format!("SAVEPOINT original_input;{change}"));
        assert!(!allowed(), "{change}");
        sql(&r, "ROLLBACK TO original_input;RELEASE original_input");
        assert!(allowed());
    }
    r.f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(!allowed());
}

#[tokio::test]
async fn r686_a_failed_fresh_confirmation_rolls_back_without_consuming_the_initial_answer() {
    let r = seeded(MAC, 1);
    let view = r.preview().unwrap();
    for table in ["resume_queue", "audit_log", "events"] {
        sql(
            &r,
            &format!(
                "CREATE TRIGGER refuse_next BEFORE INSERT ON {table} BEGIN SELECT RAISE(ABORT,'refuse'); END;"
            ),
        );
        assert!(queue(&r, "main", request(&view), answer()).is_err());
        sql(&r, "DROP TRIGGER refuse_next");
        assert_eq!(counts(&r), (0, 0));
        assert_eq!(r.preview().unwrap(), view);
    }
    assert!(queue(&r, "main", request(&view), answer()).is_ok());
}

#[tokio::test]
async fn r686_the_original_context_never_substitutes_for_a_new_review_on_any_of_eight_turns() {
    for mode in [WIN_GROUP, MAC] {
        let mut r = seeded(mode, if mode == MAC { 1 } else { 2 });
        let initial = r.preview().unwrap();
        let reference = &initial["conversation"]["original"];
        let mut prior: Option<Arc<History>> = None;
        let mut previous = None;
        for turn in 1..=8 {
            let msg = format!("prompt-{turn}");
            let id = format!("reply-{turn}");
            let nonce = format!("fresh-{turn}");
            let answer = || Complete {
                prior: prior.as_deref(),
                prompt: turn + 2,
                message: &msg,
                ids: vec![&id],
                nonce: &nonce,
                parts: vec!["response"],
                expires: i64::MAX,
            };
            let view = review(&r, answer()).unwrap();
            assert_eq!(
                view["conversation"],
                json!({"turn":turn,"canFollow":turn<8,"original":reference})
            );
            if let Some(old) = previous.take() {
                assert!(queue(&r, "main", old, answer()).is_err());
            }
            assert!(queue(&r, "main", action(&view), answer()).is_err());
            let cmd = request(&view);
            let queued = queue(&r, "main", cmd.clone(), answer());
            if turn == 8 {
                assert!(queued.is_err());
                break;
            }
            let (receipt, pending) = queued.unwrap();
            assert_eq!(receipt["original"], *reference);
            assert_eq!(receipt["turn"], turn + 1);
            previous = Some(cmd);
            let sent = take(&mut r, pending, &nonce);
            prior = Some(sent.history);
            record(&mut r, turn + 3);
        }
        assert_eq!(counts(&r), (0, 7));
    }
}
