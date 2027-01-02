//! Existing authenticated delivery retry contract: the original receipt must
//! itself be possible at the signed timestamp, before any new Run can exist.
use super::*;
use crate::orchestration::automation_rt::TriggerRegistration;
use hmac::{Hmac, KeyInit, Mac};
use rusqlite::types::Value as SqlValue;

const SENT: i64 = 3_000;
const RECEIVED: i64 = SENT * 1_000;
const SECRET: &[u8] = b"disposable-local-webhook-key";

struct Witness {
    store: OrchestrationStore,
    reg: TriggerRegistration,
}

impl Witness {
    fn new() -> Self {
        let reg = TriggerRegistration {
            id: "retry-hook".into(),
            kind: "webhook".into(),
            owner: "human".into(),
            project_id: "retry-disposable".into(),
            timezone: "UTC".into(),
            schedule: "webhook".into(),
            template_objective: "Pinned test template".into(),
            lead_agent: "Taomni Built-in".into(),
            base_ref: "main".into(),
            required_credential_key: None,
        };
        let mut store = OrchestrationStore::open_in_memory("retry-generation").unwrap();
        store.register_automation_trigger(&reg, 1_000).unwrap();
        Self { store, reg }
    }

    fn deliver(
        &mut self,
        id: &str,
        credentials: bool,
        budget: bool,
        now: i64,
    ) -> Result<TriggerFireOutcome, OrchestrationError> {
        let body = json!({"triggerId":self.reg.id,"deliveryId":id,"sentAtSec":SENT,"ref":"main"})
            .to_string();
        let mut mac = Hmac::<Sha256>::new_from_slice(SECRET).unwrap();
        mac.update(body.as_bytes());
        let signature = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
        self.store.ingest_webhook_delivery(
            &self.reg.id,
            id,
            SECRET,
            body.as_bytes(),
            &signature,
            SENT,
            credentials,
            budget,
            now,
        )
    }

    fn receipt(&self, id: &str) -> (String, SqlValue, Option<String>, String) {
        self.store.conn.query_row(
            "SELECT trigger_id,received_at_ms,payload_sha256,state FROM webhook_deliveries WHERE delivery_id=?1",
            [id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
        ).unwrap()
    }

    fn side_effect_counts(&self) -> [i64; 7] {
        self.store.conn.query_row(
            "SELECT (SELECT count(*) FROM runs),(SELECT count(*) FROM tasks),
             (SELECT count(*) FROM automation_run_budgets),(SELECT count(*) FROM automation_billing_pins),
             (SELECT count(*) FROM events),(SELECT count(*) FROM audit_log),
             (SELECT count(*) FROM webhook_deliveries)",
            [], |r| Ok([r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?]),
        ).unwrap()
    }

    fn blocked(&mut self, credentials: bool, now: i64) {
        assert_eq!(
            self.deliver("same", credentials, false, now).unwrap(),
            if credentials {
                TriggerFireOutcome::BlockedBudget
            } else {
                TriggerFireOutcome::BlockedCredentials
            }
        );
    }

    fn reject_non_witness(&mut self, received: SqlValue, now: i64) {
        // Only this disposable fixture alters the original receipt; no
        // production schema or immutability protection is changed.
        self.store
            .conn
            .execute(
                "UPDATE webhook_deliveries SET received_at_ms=?1 WHERE delivery_id='same'",
                [&received],
            )
            .unwrap();
        assert_eq!(self.receipt("same").1, received);
        self.assert_replay_denied(now);
    }

    fn assert_replay_denied(&mut self, now: i64) {
        let receipt = self.receipt("same");
        let counts = self.side_effect_counts();
        let writes = self.store.conn.total_changes();
        let result = self.deliver("same", true, true, now);
        assert!(
            matches!(&result, Err(e) if e.code == ErrorCode::Unauthorized && !e.retryable),
            "original {:?}, retry {now}: {result:?}",
            receipt.1,
        );
        assert_eq!(self.receipt("same"), receipt);
        assert_eq!(self.side_effect_counts(), counts);
        assert_eq!(self.store.conn.total_changes(), writes);
    }
}

#[test]
fn r3096_webhook_blocked_retry_rejects_non_integer_original_receipt() {
    for received in [
        SqlValue::Text("not-a-timestamp".into()),
        SqlValue::Real(RECEIVED as f64 + 0.5),
        SqlValue::Blob(vec![0, 1]),
    ] {
        let mut w = Witness::new();
        w.blocked(true, RECEIVED);
        w.reject_non_witness(received, RECEIVED + 1_000);
    }
}

#[test]
fn r3096_webhook_blocked_retry_rejects_nonpositive_original_receipt() {
    for received in [0, -1, i64::MIN] {
        let mut w = Witness::new();
        w.blocked(false, RECEIVED);
        w.reject_non_witness(SqlValue::Integer(received), RECEIVED + 1_000);
    }
}

#[test]
fn r3097_webhook_blocked_retry_rejects_future_original_receipt() {
    let mut w = Witness::new();
    w.blocked(false, RECEIVED);
    // A timestamp can be valid relative to the signed second yet impossible
    // relative to this writer's current clock, including the same second.
    w.reject_non_witness(SqlValue::Integer(RECEIVED + 1_002), RECEIVED + 1_001);
}

#[test]
fn r3097_webhook_blocked_retry_does_not_accept_a_genuine_receipt_from_writer_future() {
    let mut w = Witness::new();
    w.blocked(true, RECEIVED + 1_500);
    // A writer clock earlier than an actually recorded receipt is impossible
    // for this retry even though both samples fit the signed freshness window.
    w.assert_replay_denied(RECEIVED + 1_499);
}

#[test]
fn r3097_webhook_blocked_retry_rejects_original_outside_signed_window() {
    let mut w = Witness::new();
    w.blocked(true, RECEIVED);
    w.reject_non_witness(SqlValue::Integer(RECEIVED - 300_001), RECEIVED + 1_000);
    // The upper out-of-window boundary cannot be <= a currently fresh
    // writer clock. It must also be rejected, not treated as a new receipt.
    w.reject_non_witness(SqlValue::Integer(RECEIVED + 301_000), RECEIVED + 300_999);
}

#[test]
fn r3098_webhook_same_signed_bytes_recovers_both_blocks_at_inclusive_boundaries() {
    for (initial, retry) in [
        (RECEIVED - 300_000, RECEIVED),
        (RECEIVED, RECEIVED),
        (RECEIVED + 300_999, RECEIVED + 300_999),
    ] {
        for credentials in [false, true] {
            let mut w = Witness::new();
            w.blocked(credentials, initial);
            let original = w.receipt("same");
            assert!(matches!(
                w.deliver("same", true, true, retry).unwrap(),
                TriggerFireOutcome::CreatedRun { .. }
            ));
            assert_eq!(w.side_effect_counts(), [1, 1, 1, 0, 2, 0, 1]);
            let settled = w.receipt("same");
            assert_eq!(
                (&settled.0, &settled.1, &settled.2),
                (&original.0, &original.1, &original.2)
            );
            assert_eq!(settled.3, "fired");
            let writes = w.store.conn.total_changes();
            assert_eq!(
                w.deliver("same", true, true, retry).unwrap(),
                TriggerFireOutcome::SkippedDuplicate
            );
            assert_eq!(w.store.conn.total_changes(), writes);
        }
    }
}

#[test]
fn r3099_webhook_terminal_legacy_replaced_disabled_and_digest_fences_remain() {
    for replace in [false, true] {
        let mut w = Witness::new();
        w.blocked(true, RECEIVED);
        if replace {
            w.store
                .register_automation_trigger(&w.reg, RECEIVED + 1)
                .unwrap();
        } else {
            w.store
                .set_trigger_enabled(&w.reg.id, false, RECEIVED + 1)
                .unwrap();
            assert_eq!(
                w.deliver("same", true, true, RECEIVED + 2).unwrap(),
                TriggerFireOutcome::Disabled
            );
            w.store
                .set_trigger_enabled(&w.reg.id, true, RECEIVED + 3)
                .unwrap();
        }
        assert_eq!(w.receipt("same").3, "expired");
        assert_eq!(
            w.deliver("same", true, true, RECEIVED + 4).unwrap(),
            TriggerFireOutcome::SkippedDuplicate
        );
        assert_eq!(w.side_effect_counts(), [0, 0, 0, 0, 0, 0, 1]);
    }
    let mut w = Witness::new();
    w.blocked(true, RECEIVED);
    // A changed stored digest (even another syntactically valid digest)
    // cannot be replaced by the incoming authenticated content.
    w.store
        .conn
        .execute(
            "UPDATE webhook_deliveries SET payload_sha256=?1 WHERE delivery_id='same'",
            ["a".repeat(64)],
        )
        .unwrap();
    let receipt = w.receipt("same");
    assert_eq!(
        w.deliver("same", true, true, RECEIVED + 1)
            .unwrap_err()
            .code,
        ErrorCode::Unauthorized
    );
    assert_eq!(w.receipt("same"), receipt);
    w.store.conn.execute(
        "UPDATE webhook_deliveries SET payload_sha256=NULL,state='fired',received_at_ms='legacy' WHERE delivery_id='same'",
        [],
    ).unwrap();
    let writes = w.store.conn.total_changes();
    assert_eq!(
        w.deliver("same", true, true, RECEIVED + 1).unwrap(),
        TriggerFireOutcome::SkippedDuplicate
    );
    assert_eq!(w.store.conn.total_changes(), writes);
    assert_eq!(w.side_effect_counts(), [0, 0, 0, 0, 0, 0, 1]);
}

#[test]
fn r3099_webhook_fresh_original_never_overrides_current_signed_expiry() {
    let mut w = Witness::new();
    w.blocked(true, RECEIVED);
    let receipt = w.receipt("same");
    let writes = w.store.conn.total_changes();
    assert_eq!(
        w.deliver("same", true, true, RECEIVED + 301_000)
            .unwrap_err()
            .code,
        ErrorCode::Expired
    );
    assert_eq!(w.receipt("same"), receipt);
    assert_eq!(w.side_effect_counts(), [0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(w.store.conn.total_changes(), writes);
}

#[test]
fn r3100_webhook_thirty_new_receipt_limit_keeps_valid_retry_and_overlap_fence() {
    let mut w = Witness::new();
    w.blocked(true, RECEIVED);
    for n in 1..30 {
        assert_eq!(
            w.deliver(&format!("other-{n}"), true, false, RECEIVED)
                .unwrap(),
            TriggerFireOutcome::BlockedBudget
        );
    }
    let before = w.side_effect_counts();
    assert_eq!(before, [0, 0, 0, 0, 0, 0, 30]);
    let overflow = w.deliver("overflow", true, true, RECEIVED + 1).unwrap_err();
    assert_eq!(overflow.code, ErrorCode::ScopeDenied);
    assert_eq!(overflow.message_key, "rate_limited");
    assert_eq!(w.side_effect_counts(), before);
    assert!(matches!(
        w.deliver("same", true, true, RECEIVED + 1).unwrap(),
        TriggerFireOutcome::CreatedRun { .. }
    ));
    assert_eq!(
        w.deliver("other-1", true, true, RECEIVED + 2).unwrap(),
        TriggerFireOutcome::SkippedOverlap
    );
    assert_eq!(
        w.deliver("other-1", true, true, RECEIVED + 3).unwrap(),
        TriggerFireOutcome::SkippedDuplicate
    );
    assert_eq!(w.side_effect_counts(), [1, 1, 1, 0, 2, 0, 30]);
}
