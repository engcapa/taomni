use super::*;
use crate::orchestration::acp_actor::output_review::follow::{History, Sending, Staged};
use std::sync::Arc;

const PROMPT: &str = "Compare the public examples";
const COMMAND: &str = "orchestration_acp_background";
const WIN: &str = "windows-lpac-text-v1";
const MAC: &str = "macos-wasi-text-v1";

fn review(ready: &Ready, view: Complete<'_>) -> Result<Value> {
    ready.get("main", ready.request(json!({"type":"readText"})), view)
}

fn action(review: &Value) -> Value {
    json!({"type":"followText","review":review["review"],"text":PROMPT,"confirmed":true})
}

fn queue(ready: &Ready, window: &str, data: Value, view: Complete<'_>) -> Result<(Value, Staged)> {
    let request: Request = serde_json::from_value(ready.request(data)).unwrap();
    ready.f.owner.commit_admitted(COMMAND, ready.vault, |s| {
        ready
            .source()
            .queue(s, &ready.f.owner, window, &request, view)
    })
}

fn first() -> Ready {
    Ready::new(WIN)
}

fn queued(ready: &Ready) -> Staged {
    let approved = ready.preview().unwrap();
    let (receipt, pending) = queue(ready, "main", action(&approved), answer()).unwrap();
    assert_eq!(receipt["status"], "followQueued");
    assert_eq!(receipt["turn"], 2);
    assert_eq!(receipt["review"], approved["review"]);
    for forbidden in [PROMPT, ANSWER, "private-nonce", "native-1"] {
        assert!(!receipt.to_string().contains(forbidden));
    }
    pending
}

fn counts(ready: &Ready) -> (u32, u32) {
    ready
        .f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT (SELECT count(*) FROM resume_queue),
         (SELECT count(*) FROM audit_log WHERE policy='acp.text.follow.v1')",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
}

fn take(ready: &mut Ready, pending: Staged, nonce: &str) -> Sending {
    let sent = pending.take(nonce).unwrap();
    assert_eq!(sent.text.as_str(), PROMPT);
    let owner = &ready.f.owner;
    let claim = owner
        .commit(|s| Ok(s.claim_next(now_ms())?.unwrap()))
        .unwrap();
    assert!(claim.resumed);
    assert_eq!(claim.dispatch_id, ready.f.claim.dispatch_id);
    assert_eq!(claim.epoch, ready.f.claim.epoch + 1);
    sent.history
        .delivery(
            &owner.store_guard().unwrap(),
            owner,
            &claim,
            &ready.f.pin,
            "local",
        )
        .unwrap();
    ready.f.claim = claim;
    sent
}

fn record(ready: &mut Ready, rpc: u64) {
    let c = &ready.f.claim;
    let turn = format!("acp-{rpc}");
    for (i, event) in [
        AdapterEvent::PromptAccepted {
            turn_id: turn.clone(),
        },
        AdapterEvent::ForegroundRunning,
        AdapterEvent::ForegroundEnded {
            stop_reason: "end_turn".into(),
        },
    ]
    .into_iter()
    .enumerate()
    {
        assert!(ready.cursor.accepts(&AdapterEventEnvelope {
            session_ref: "local".into(),
            turn_ref: Some(turn.clone()),
            attempt_epoch: 1,
            context_generation: 1,
            source_seq: (c.epoch as u64 - 1) * 3 + i as u64 + 1,
            event
        }));
    }
    ready.revision = ready
        .f
        .owner
        .commit(|s| {
            let now = now_ms();
            assert_eq!(
                s.conn
                    .execute(
                        "UPDATE sessions SET context_generation=?1,foreground_state='idle'
            WHERE dispatch_id=?2 AND context_generation=?1-1",
                        rusqlite::params![c.epoch, c.dispatch_id]
                    )
                    .unwrap(),
                1
            );
            s.record_reservation_turn_link(
                &c.dispatch_id,
                &format!("resume-{}", c.epoch),
                Some(&turn),
                None,
                now,
            )?;
            assert!(!s.on_provider_idle(&c.dispatch_id, now)?.0);
            Ok(s.conn
                .query_row(
                    "SELECT CAST(revision AS TEXT) FROM tasks WHERE id=?1",
                    [&c.task_id],
                    |r| r.get(0),
                )
                .unwrap())
        })
        .unwrap();
}

fn sql(ready: &Ready, text: &str) {
    ready
        .f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(text)
        .unwrap();
}

#[tokio::test]
async fn r646_one_personal_follow_up_keeps_its_body_out_of_queue_events_and_audit() {
    for mode in [WIN, MAC] {
        let mut ready = Ready::new(mode);
        let initial = ready.preview().unwrap();
        assert_eq!(initial["conversation"], json!({"turn":1,"canFollow":true}));
        let pending = queued(&ready);
        assert_eq!(counts(&ready), (1, 1));
        assert!(ready.preview().is_err());
        assert!(queue(&ready, "main", action(&initial), answer()).is_err());
        assert!(
            ready
                .decide(initial["review"].as_str().unwrap(), true, true)
                .is_err()
        );
        {
            let s = ready.f.owner.store_guard().unwrap();
            let visible: String = s
                .conn
                .query_row(
                    "SELECT group_concat(data) FROM (
                SELECT result AS data FROM audit_log UNION ALL SELECT projection_json FROM events
                UNION ALL SELECT value_json FROM settings)",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            for forbidden in [
                PROMPT,
                ANSWER,
                "private-nonce",
                "native-1",
                initial["review"].as_str().unwrap(),
            ] {
                assert!(!visible.contains(forbidden));
            }
            assert_eq!(s.active_slot_count().unwrap(), 0);
        }
        let sent = take(&mut ready, pending, "private-nonce");
        assert_eq!(counts(&ready), (0, 1));
        assert_eq!(
            ready
                .f
                .owner
                .store_guard()
                .unwrap()
                .active_slot_count()
                .unwrap(),
            1
        );
        record(&mut ready, 4);
        let second = || Complete {
            prior: Some(&sent.history),
            prompt: 4,
            message: "native-2",
            ids: vec!["second"],
            nonce: "n2",
            parts: vec!["New answer"],
            ..answer()
        };
        let view = review(&ready, second()).unwrap();
        assert_eq!(view["conversation"], json!({"turn":2,"canFollow":true}));
        assert_eq!(view["messages"], json!(["New answer"]));
        assert_ne!(view["review"], initial["review"]);
        assert!(queue(&ready, "main", action(&initial), second()).is_err());
        let request: Request = serde_json::from_value(ready.request(json!({"type":"reportText",
            "review":view["review"],"confirmed":true,"accepted":true})))
        .unwrap();
        let receipt = ready
            .f
            .owner
            .commit_admitted(COMMAND, ready.vault, |s| {
                ready
                    .source()
                    .finish(s, &ready.f.owner, "main", &request, second())
            })
            .unwrap();
        assert_eq!(receipt["status"], "reportAccepted");
        assert!(!receipt.to_string().contains("New answer"));
        assert!(review(&ready, second()).is_err());
    }
}

#[tokio::test]
async fn r646_all_eight_turns_require_distinct_physical_events_and_the_last_can_only_be_reported() {
    let mut ready = Ready::new(MAC);
    let mut history: Option<Arc<History>> = None;
    for turn in 1..=8 {
        let message = format!("message-{turn}");
        let id = format!("answer-{turn}");
        let nonce = format!("nonce-{turn}");
        let body = || Complete {
            prior: history.as_deref(),
            prompt: turn + 2,
            message: &message,
            ids: vec![&id],
            nonce: &nonce,
            parts: vec!["text"],
            expires: i64::MAX,
        };
        let view = review(&ready, body()).unwrap();
        assert_eq!(
            view["conversation"],
            json!({"turn":turn,"canFollow":turn<8})
        );
        let request = queue(&ready, "main", action(&view), body());
        if turn == 8 {
            assert!(request.is_err());
            break;
        }
        let pending = request.unwrap().1;
        let sent = take(&mut ready, pending, &nonce);
        history = Some(sent.history);
        record(&mut ready, turn + 3);
    }
    assert_eq!(counts(&ready), (0, 7));
}

#[tokio::test]
async fn r646_changed_role_confirmation_ticket_or_public_text_never_schedules_anything() {
    let ready = first();
    let original = action(&ready.preview().unwrap());
    for text in [
        "",
        " two",
        "last ",
        "a\nb",
        "a\u{202e}b",
        "token=example",
        "AIza-private",
        "a\u{061c}b",
        &"字".repeat(683),
    ] {
        let mut bad = original.clone();
        bad["text"] = json!(text);
        assert!(queue(&ready, "main", bad, answer()).is_err());
    }
    let mut bad = original.clone();
    bad["confirmed"] = json!(false);
    assert!(queue(&ready, "main", bad, answer()).is_err());
    let mut bad = original.clone();
    bad["review"] = json!("a".repeat(64));
    assert!(queue(&ready, "main", bad, answer()).is_err());
    assert!(queue(&ready, "dashboard", original.clone(), answer()).is_err());
    for field in [
        "deadline",
        "attachment",
        "sendFile",
        "lease",
        "agentId",
        "approvedBy",
    ] {
        let mut bad = original.clone();
        bad[field] = json!("override");
        assert!(serde_json::from_value::<Request>(ready.request(bad)).is_err());
    }
    assert_eq!(counts(&ready), (0, 0));
}

#[tokio::test]
async fn r646_rejected_queue_or_event_insertion_keeps_the_first_answer_undecided() {
    let ready = first();
    let initial = ready.preview().unwrap();
    for table in ["resume_queue", "events", "audit_log"] {
        sql(
            &ready,
            &format!(
                "CREATE TRIGGER refuse_next BEFORE INSERT ON {table} BEGIN SELECT RAISE(ABORT,'refuse'); END;"
            ),
        );
        assert!(queue(&ready, "main", action(&initial), answer()).is_err());
        sql(&ready, "DROP TRIGGER refuse_next");
        assert_eq!(counts(&ready), (0, 0));
        assert_eq!(ready.preview().unwrap()["review"], initial["review"]);
    }
    let _pending = queued(&ready);
}

#[tokio::test]
async fn r646_deadline_dropped_nonce_and_missing_authority_do_not_reveal_pending_text() {
    let ready = first();
    let wrong = queued(&ready);
    assert!(wrong.take("different").is_err());
    let ready = first();
    let short = Complete {
        expires: now_ms() + 500,
        ..answer()
    };
    let request = action(
        &review(
            &ready,
            Complete {
                expires: short.expires,
                ..answer()
            },
        )
        .unwrap(),
    );
    let (_, pending) = queue(&ready, "main", request, short).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(510)).await;
    assert!(pending.take("private-nonce").is_err());
    let mut ready = first();
    let pending = queued(&ready);
    let sent = take(&mut ready, pending, "private-nonce");
    let owner = &ready.f.owner;
    let live = |session: &str| {
        sent.history.delivery(
            &owner.store_guard().unwrap(),
            owner,
            &ready.f.claim,
            &ready.f.pin,
            session,
        )
    };
    assert!(live("another").is_err());
    assert!(live("local").is_ok());
    sql(&ready, "UPDATE grants SET revoked_at=1");
    assert!(live("local").is_err());
}

#[tokio::test]
async fn r646_reused_answer_ids_missing_turn_links_and_changed_approval_proofs_are_not_recoverable()
{
    let mut ready = first();
    let pending = queued(&ready);
    let sent = take(&mut ready, pending, "private-nonce");
    record(&mut ready, 4);
    let second = || Complete {
        prior: Some(&sent.history),
        prompt: 4,
        message: "m2",
        ids: vec!["second"],
        nonce: "n2",
        parts: vec!["more"],
        ..answer()
    };
    assert!(review(&ready, second()).is_ok());
    assert!(
        review(
            &ready,
            Complete {
                ids: vec!["first"],
                ..second()
            }
        )
        .is_err()
    );
    assert!(
        review(
            &ready,
            Complete {
                message: "native-1",
                ..second()
            }
        )
        .is_err()
    );
    assert!(
        review(
            &ready,
            Complete {
                prior: None,
                ..second()
            }
        )
        .is_err()
    );
    assert!(
        review(
            &ready,
            Complete {
                prompt: 3,
                ..second()
            }
        )
        .is_err()
    );
    sql(
        &ready,
        "SAVEPOINT original; UPDATE audit_log SET result='{}' WHERE policy='acp.text.follow.v1'",
    );
    assert!(review(&ready, second()).is_err());
    sql(&ready, "ROLLBACK TO original; RELEASE original;");
    assert!(review(&ready, second()).is_ok());
    sql(
        &ready,
        "DELETE FROM reservation_turn_links WHERE reservation_turn_id='turn-1'",
    );
    assert!(review(&ready, second()).is_err());
}

#[tokio::test]
async fn r646_only_the_queued_body_can_arm_a_fresh_capture_and_late_updates_prevent_delivery() {
    for late in [true, false] {
        let mut ready = first();
        let mut state = crate::orchestration::acp_actor::v2::State::default();
        state.capture_text();
        state.simulate_complete_turn(3);
        let pending = state
            .read_text(|view| {
                let current = review(
                    &ready,
                    Complete {
                        prior: view.prior,
                        ids: view.ids.clone(),
                        parts: view.parts.clone(),
                        ..view
                    },
                )
                .unwrap();
                queue(&ready, "main", action(&current), view).unwrap().1
            })
            .unwrap();
        state.queue_text(pending);
        assert!(state.read_text(|_| ()).is_none());
        if late {
            state
                .observe(
                    &json!({"sessionId":"s","update":{"sessionUpdate":"agent_message",
                "messageId":"answer-3","content":null}}),
                    Some("s"),
                )
                .unwrap();
            assert!(state.take_follow_up().is_none());
            continue;
        }
        let accepted = state.take_follow_up().unwrap();
        assert_eq!(accepted.text.as_str(), PROMPT);
        assert!(state.take_follow_up().is_none());
        ready.f.claim = ready
            .f
            .owner
            .commit(|s| Ok(s.claim_next(now_ms())?.unwrap()))
            .unwrap();
        state.simulate_complete_turn(4);
        record(&mut ready, 4);
        let next = state
            .read_text(|view| review(&ready, view))
            .unwrap()
            .unwrap();
        assert_eq!(next["messages"], json!(["Response 4"]));
        assert_eq!(next["conversation"]["turn"], 2);
        assert!(!next.to_string().contains("Response 3"));
    }
}

#[tokio::test]
async fn r646_workspace_or_strict_turns_can_be_reviewed_but_cannot_enter_the_text_queue() {
    for mode in ["macos-wasi-workspace-v1", "windows-lpac-workspace-v1", MAC] {
        let ready = Ready::new(mode);
        if mode == MAC {
            sql(
                &ready,
                "UPDATE tasks SET spec_json=json_set(spec_json,'$.turnMode','strict')",
            );
        }
        let view = ready.preview().unwrap();
        assert!(view.get("conversation").is_none());
        assert!(queue(&ready, "main", action(&view), answer()).is_err());
        assert_eq!(counts(&ready), (0, 0));
    }
}

#[path = "acp_output_context_tests.rs"]
mod original;

#[path = "acp_output_turn_tests.rs"]
mod turn_file;
