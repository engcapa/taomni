use super::*;

const REVIEW_MS: i64 = 300_000;

fn command(s: &mut OrchestrationStore, run: &str, policy: bool) -> Value {
    let mut input = preview(s, run);
    if policy {
        input["mode"] = json!("policy");
        input["policy"] = json!({"auditDays":120,"usageDays":180,"contentDays":60});
    }
    input
}

fn retained(s: &OrchestrationStore, previous: &Value) {
    assert_eq!(
        s.retention_setting(PENDING).unwrap().as_ref(),
        Some(previous)
    );
    assert_eq!(
        s.retention_setting(POLICY).unwrap().unwrap(),
        json!({"auditDays":90,"usageDays":92,"contentDays":30})
    );
    let preserved: bool = s
        .conn
        .query_row(
            "SELECT (SELECT payload_ref FROM messages WHERE id='msg')='old'
            AND (SELECT payload_ref FROM messages WHERE id='unread')='unread'
            AND (SELECT count(*) FROM audit_log)=1
            AND NOT EXISTS(SELECT 1 FROM settings WHERE key GLOB 'retention.erased.v1.*')
            AND NOT EXISTS(SELECT 1 FROM events WHERE event_type='run.retention_applied')
            AND (SELECT json_extract(receipt_json, '$.deliveries[0].payload')
                 FROM idempotency_keys WHERE command='mail.check')='old'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(preserved);
}

#[test]
fn r2776_content_and_policy_reject_a_damaged_or_extended_review_window() {
    for policy in [false, true] {
        for (start, end) in [
            (NOW, NOW + REVIEW_MS + 1),
            (NOW, NOW + REVIEW_MS - 1),
            (NOW - 1, NOW + REVIEW_MS),
            (-1, NOW + REVIEW_MS),
        ] {
            let (mut s, run) = seeded();
            let input = command(&mut s, &run, policy);
            let mut ticket = s.retention_setting(PENDING).unwrap().unwrap();
            ticket["created"] = json!(start);
            ticket["expires"] = json!(end);
            s.save_retention_setting(PENDING, &ticket, NOW).unwrap();
            assert!(submit(&mut s, "main", input, NOW, 1).is_err());
            retained(&s, &ticket);
        }
    }
}

#[test]
fn r2776_injected_store_time_includes_issue_and_excludes_expiry() {
    for policy in [false, true] {
        for at in [NOW - 1, NOW, NOW + REVIEW_MS - 1, NOW + REVIEW_MS] {
            let (mut s, run) = seeded();
            let input = command(&mut s, &run, policy);
            let ticket = s.retention_setting(PENDING).unwrap().unwrap();
            let result = submit(&mut s, "main", input, at, 1);
            if (NOW..NOW + REVIEW_MS).contains(&at) {
                assert_eq!(result.unwrap()["expired"], if policy { 0 } else { 2 });
                assert!(s.retention_setting(PENDING).unwrap().is_none());
            } else {
                assert!(result.is_err());
                retained(&s, &ticket);
            }
        }
    }
}

fn clocked(
    s: &mut OrchestrationStore,
    params: Value,
    nominal: i64,
    clock: &dyn Fn() -> i64,
) -> Result<Value> {
    s.retention_at(
        &AuthenticatedPrincipal::desktop_human("main", nominal),
        &OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "timed".into(),
            command: "run.retention".into(),
            params,
        },
        nominal,
        1,
        clock,
    )
    .map(|(_, data, _, _)| data)
}

#[test]
fn r2777_first_read_after_manifest_refuses_expiry_or_backward_jump() {
    for policy in [false, true] {
        for invalid in [NOW - 1, NOW + REVIEW_MS] {
            let (mut s, run) = seeded();
            let input = command(&mut s, &run, policy);
            let previous = s.retention_setting(PENDING).unwrap().unwrap();
            let result = clocked(&mut s, input, NOW + REVIEW_MS - 1, &|| invalid);
            assert!(result.is_err());
            retained(&s, &previous);
        }
    }
}

#[test]
fn r2777_expiry_inside_either_write_rolls_back_partial_changes_proofs_and_event() {
    use std::cell::Cell;
    for policy in [false, true] {
        let (mut control, run) = seeded();
        let input = command(&mut control, &run, policy);
        let reads = Cell::new(0);
        let success = clocked(&mut control, input, NOW, &|| {
            reads.set(reads.get() + 1);
            NOW + REVIEW_MS - 1
        })
        .unwrap();
        assert_eq!(success["expired"], if policy { 0 } else { 2 });
        // Manifest, consumption, policy or proofs, each row, then the event.
        assert!(reads.get() >= if policy { 5 } else { 7 });
        for at in 2..=reads.get() {
            let (mut s, run) = seeded();
            let input = command(&mut s, &run, policy);
            let previous = s.retention_setting(PENDING).unwrap().unwrap();
            let call = Cell::new(0);
            let late = || {
                call.set(call.get() + 1);
                if call.get() < at {
                    NOW + REVIEW_MS - 1
                } else {
                    NOW + REVIEW_MS
                }
            };
            assert!(clocked(&mut s, input, NOW, &late).is_err());
            retained(&s, &previous);
            // No stale retry. Recovery always starts with a fresh preview.
            let next = command(&mut s, &run, policy);
            assert_ne!(next["previewId"], previous["id"]);
            assert!(submit(&mut s, "main", next, NOW, 1).is_ok());
        }
    }
}

#[test]
fn r2777_failed_new_preview_cannot_replace_the_previous_review() {
    let (mut s, run) = seeded();
    let _ = preview(&mut s, &run);
    let previous = s.retention_setting(PENDING).unwrap().unwrap();
    let input = json!({"runId":run,"generation":"g","mode":"preview"});
    let reads = std::cell::Cell::new(0);
    let late = || {
        reads.set(reads.get() + 1);
        if reads.get() < 3 { NOW } else { NOW - 1 }
    };
    assert!(clocked(&mut s, input, NOW, &late).is_err());
    retained(&s, &previous);
}
