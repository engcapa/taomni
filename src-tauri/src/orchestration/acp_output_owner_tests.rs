use super::*;
use crate::orchestration::{
    acp_actor::{
        output_review::{Request, Source},
        v2::output::Complete,
    },
    actor_event_cursor::ActorEventCursor,
    adapters::{AdapterEvent, AdapterEventEnvelope},
};
use serde_json::Value;

const ANSWER: &str = "Only this window can read the offline answer";

fn answer() -> Complete<'static> {
    Complete {
        prompt: 3,
        ids: vec!["first"],
        prior: None,
        message: "native-1",
        nonce: "private-nonce",
        expires: i64::MAX,
        parts: vec![ANSWER],
    }
}

struct Ready {
    f: Fixture,
    cursor: ActorEventCursor,
    revision: String,
    vault: u64,
    process: std::sync::Arc<std::sync::atomic::AtomicBool>,
    original: Option<std::sync::Arc<crate::orchestration::acp_document::Original>>,
}

impl Ready {
    fn new(mode: &str) -> Self {
        let f = Fixture::mode(mode);
        let c = &f.claim;
        let mut cursor = ActorEventCursor::new(1, 1, None);
        for (i, event) in [
            AdapterEvent::PromptAccepted {
                turn_id: "acp-3".into(),
            },
            AdapterEvent::ForegroundRunning,
            AdapterEvent::ForegroundEnded {
                stop_reason: "end_turn".into(),
            },
        ]
        .into_iter()
        .enumerate()
        {
            assert!(cursor.accepts(&AdapterEventEnvelope {
                session_ref: "local".to_owned(),
                turn_ref: Some("acp-3".to_owned()),
                attempt_epoch: 1,
                context_generation: 1,
                source_seq: i as u64 + 1,
                event,
            }));
        }
        let revision=f.owner.commit(|s|{
            let now=now_ms();
            s.mark_dispatch_active(&c.dispatch_id,now)?;
            s.conn.execute("INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,
                workspace_identity,context_generation,submission,resume_strategy,foreground_state,liveness,updated_at)
                VALUES('sess-'||?1,?1,'acp',?2,'default','local','worktree',1,'accepted','resume_or_resident','idle','live',?3)",
                rusqlite::params![c.dispatch_id,f.pin.version,now]).unwrap();
            s.record_reservation_turn_link(&c.dispatch_id,"turn-1",Some("acp-3"),None,now)?;
            assert!(!s.on_provider_idle(&c.dispatch_id,now)?.0);
            Ok(s.conn.query_row("SELECT CAST(revision AS TEXT) FROM tasks WHERE id=?1",[&c.task_id],|r|r.get(0)).unwrap())
        }).unwrap();
        let vault = f.owner.vault_epoch();
        Self {
            f,
            cursor,
            revision,
            vault,
            process: Default::default(),
            original: None,
        }
    }

    fn source(&self) -> Source<'_> {
        Source {
            claim: &self.f.claim,
            pin: &self.f.pin,
            session: "local",
            cursor: &self.cursor,
            vault: self.vault,
            process: &self.process,
            original: self.original.as_ref(),
        }
    }

    fn request(&self, action: Value) -> Value {
        json!({"generation":"generation","runId":self.f.claim.run_id,"taskId":self.f.claim.task_id,
           "dispatchId":self.f.claim.dispatch_id,"revision":self.revision,
           "peerRef":self.f.pin.binding(),"action":action})
    }

    fn get(&self, window: &str, request: Value, view: Complete<'_>) -> Result<Value> {
        let store = self.f.owner.store_guard()?;
        self.source().read(
            &store,
            &self.f.owner,
            window,
            &serde_json::from_value(request).unwrap(),
            view,
        )
    }

    fn preview(&self) -> Result<Value> {
        self.get("main", self.request(json!({"type":"readText"})), answer())
    }

    fn decide(&self, review: &str, approved: bool, confirmed: bool) -> Result<Value> {
        let request: Request = serde_json::from_value(self.request(json!({"type":"reportText",
            "review":review,"accepted":approved,"confirmed":confirmed})))
        .unwrap();
        self.f
            .owner
            .commit_admitted("orchestration_acp_background", self.vault, |s| {
                self.source()
                    .finish(s, &self.f.owner, "main", &request, answer())
            })
    }
}

#[test]
fn r611_only_the_idle_original_offline_owner_can_report_once_and_content_is_not_persisted() {
    for (mode, approved) in [
        ("macos-wasi-text-v1", true),
        ("windows-lpac-text-v1", false),
    ] {
        let ready = Ready::new(mode);
        let view = ready.preview().unwrap();
        let review = view["review"].as_str().unwrap();
        assert_eq!(view["messages"], json!([ANSWER]));
        assert_eq!(view["status"], "textReady");
        assert_eq!(review.len(), 64);
        assert!(!view.to_string().contains("private-nonce"));
        assert!(!view.to_string().contains("native-1"));
        assert!(ready.decide(review, approved, false).is_err());
        assert!(ready.decide("earlier", approved, true).is_err());
        let receipt = ready.decide(review, approved, true).unwrap();
        assert_eq!(receipt["status"], "reportAccepted");
        assert_eq!(
            receipt["outcome"],
            if approved { "succeeded" } else { "failed" }
        );
        assert_eq!(receipt["review"], review);
        assert!(!receipt.to_string().contains(ANSWER));
        assert!(ready.decide(review, approved, true).is_err());
        assert!(ready.preview().is_err());
        let store = ready.f.owner.store_guard().unwrap();
        let (events, secret): (u32, u32) = store
            .conn
            .query_row(
                "SELECT
            COUNT(*) FILTER (WHERE event_type='dispatch.acp_text_reviewed'),
            COUNT(*) FILTER (WHERE instr(projection_json,?1)>0 OR instr(projection_json,?2)>0)
            FROM events",
                [ANSWER, review],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((events, secret), (1, 0));
        let (state, refs): (String, String) = store
            .conn
            .query_row("SELECT state,evidence_refs_json FROM dispatches", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(state, "stopping");
        assert!(!refs.contains(ANSWER) && !refs.contains(review));
    }
}

#[test]
fn r611_other_attempts_windows_sessions_and_unsigned_or_expired_decisions_cannot_read_answers() {
    let ready = Ready::new("windows-lpac-text-v1");
    let valid = ready.request(json!({"type":"readText"}));
    assert!(ready.get("detached", valid.clone(), answer()).is_err());
    for key in [
        "peerRef",
        "dispatchId",
        "taskId",
        "generation",
        "runId",
        "revision",
    ] {
        let mut bad = valid.clone();
        bad[key] = json!("different");
        assert!(ready.get("main", bad, answer()).is_err(), "{key}");
    }
    for field in ["answer", "body", "content", "lease", "review", "accepted"] {
        let mut bad = valid.clone();
        bad["action"][field] = json!("untrusted");
        assert!(serde_json::from_value::<Request>(bad).is_err());
    }
    assert!(
        ready
            .get(
                "main",
                valid.clone(),
                Complete {
                    expires: 0,
                    ..answer()
                }
            )
            .is_err()
    );
    assert!(
        ready
            .get(
                "main",
                valid.clone(),
                Complete {
                    prompt: 4,
                    ..answer()
                }
            )
            .is_err()
    );
    let original = ready.preview().unwrap();
    let second = ready
        .get(
            "main",
            valid,
            Complete {
                nonce: "next",
                ..answer()
            },
        )
        .unwrap();
    assert_ne!(original["review"], second["review"]);
    assert!(
        ready
            .decide(second["review"].as_str().unwrap(), true, true)
            .is_err()
    );
}

#[test]
fn r611_lock_replacement_or_live_work_makes_the_old_text_receipt_unusable() {
    for change in [
        "UPDATE sessions SET native_session_ref='another'",
        "UPDATE sessions SET version='2.0'",
        "UPDATE sessions SET liveness='unknown'",
        "UPDATE sessions SET foreground_state='running'",
        "UPDATE reservation_turn_links SET native_turn_id='acp-5'",
        "UPDATE tasks SET revision=revision+1",
        "UPDATE runs SET objective='replacement'",
        "UPDATE dispatches SET slot_held=1",
        "UPDATE dispatches SET epoch=2",
        "UPDATE dispatches SET fenced_at=1",
        "INSERT INTO questions(id,dispatch_id,body,allowed_responders_json,status,created_at,updated_at)
         SELECT 'q',id,'pending','[]','open',1,1 FROM dispatches",
        "DELETE FROM settings WHERE key LIKE 'acp.text.plan.v1.%'",
        "vault",
    ] {
        let ready = Ready::new("macos-wasi-text-v1");
        let view = ready.preview().unwrap();
        if change == "vault" {
            ready.f.owner.on_vault_locked(now_ms()).unwrap();
            ready.f.owner.on_vault_unlocked();
        } else {
            assert_eq!(
                ready
                    .f
                    .owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(change, [])
                    .unwrap(),
                1
            );
        }
        assert!(ready.preview().is_err(), "{change}");
        assert!(
            ready
                .decide(view["review"].as_str().unwrap(), true, true)
                .is_err(),
            "{change}"
        );
    }
}

#[test]
fn r611_a_failed_review_audit_rolls_back_stopping_and_keeps_the_original_decision_available() {
    let ready = Ready::new("windows-lpac-text-v1");
    let view = ready.preview().unwrap();
    let review = view["review"].as_str().unwrap();
    ready.f.owner.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER reject_text_decision BEFORE INSERT ON events WHEN NEW.event_type='dispatch.acp_text_reviewed'
           BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
    assert!(ready.decide(review, true, true).is_err());
    assert_eq!(ready.preview().unwrap(), view);
    ready
        .f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch("DROP TRIGGER reject_text_decision")
        .unwrap();
    assert_eq!(
        ready.decide(review, true, true).unwrap()["status"],
        "reportAccepted"
    );
}

#[test]
fn r611_projection_only_hints_at_completed_offline_turns_and_never_contains_the_answer() {
    let ready = Ready::new("macos-wasi-text-v1");
    let f = &ready.f;
    let row = json!({"id":f.claim.task_id,"activeDispatchId":f.claim.dispatch_id,"agentId":"acp-v2",
        "state":"running","dispatchState":"active","slotHeld":false,"attemptCount":1,"planOnly":false});
    let db = f.owner.store_guard().unwrap();
    let project = |row: &Value| {
        let mut rows = json!([row]);
        crate::orchestration::acp_peer::text_plan::project(&db, &mut rows);
        assert!(!rows.to_string().contains(ANSWER));
        rows[0].get("acpOutputPeerRef").cloned()
    };
    assert_eq!(project(&row), Some(json!(f.pin.binding())));
    for (key, changed) in [
        ("agentId", json!("acp")),
        ("activeDispatchId", json!("another")),
        ("attemptCount", json!(2)),
        ("state", json!("cancelled")),
        ("slotHeld", json!(true)),
        ("planOnly", json!(true)),
    ] {
        let mut other = row.clone();
        other[key] = changed;
        assert!(project(&other).is_none(), "{key}");
    }
    db.conn
        .execute(
            "DELETE FROM settings WHERE key LIKE 'acp.text.plan.v1.%'",
            [],
        )
        .unwrap();
    assert!(project(&row).is_none());
}

#[path = "acp_output_follow_tests.rs"]
mod follow_tests;
