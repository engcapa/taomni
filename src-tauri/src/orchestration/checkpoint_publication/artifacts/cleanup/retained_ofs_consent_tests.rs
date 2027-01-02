//! Deterministic original-clock tests without changing the system clock.
use super::*;
use std::time::Duration;

fn ticket() -> Ticket {
    Ticket {
        id: Uuid::new_v4().to_string(),
        target: "owner/generation/instance/run/epoch".into(),
        worktree: "w".into(),
        created: 100_000,
        stamp: "original".into(),
        sample: None,
    }
}

#[test]
fn r3015_observed_ofs_expiry_or_clock_rollback_cannot_revive_the_original_offer() {
    let t = ticket();
    for invalid in [t.created + TTL, t.created + TTL + 1, t.created - 1] {
        let mut slot = Some(OfsReview::issue(&t, Instant::now(), t.created).unwrap());
        assert!(OfsReview::take(&mut slot, &t, invalid).is_err());
        assert!(slot.is_none());
        assert!(OfsReview::take(&mut slot, &t, t.created + TTL - 1).is_err());
    }
}

#[test]
fn r3015_ofs_monotonic_elapsed_limit_is_original_not_consume_clock() {
    let t = ticket();
    let started = Instant::now()
        .checked_sub(Duration::from_millis(TTL as u64 + 1))
        .unwrap();
    // An expired clock cannot first issue an eligible durable review.
    assert!(OfsReview::issue(&t, started, t.created + 1).is_err());
    let mut offer = OfsReview::issue(&t, Instant::now(), t.created).unwrap();
    // Deterministically model elapsed monotonic time while the wall clock
    // remains in range. The same original cannot be consumed twice.
    offer.since = started;
    let mut slot = Some(offer);
    assert!(OfsReview::take(&mut slot, &t, t.created + 1).is_err());
    assert!(slot.is_none());
}

#[test]
fn r3015_ofs_wrong_durable_binding_cannot_consume_exact_healthy_offer() {
    let t = ticket();
    let original = Instant::now();
    let mut slot = Some(OfsReview::issue(&t, original, t.created).unwrap());
    for field in ["id", "target", "stamp", "worktree", "created", "sample"] {
        let mut edited = json!(t);
        edited[field] = if field == "created" {
            json!(t.created + 1)
        } else {
            json!("changed")
        };
        let edited: Ticket = serde_json::from_value(edited).unwrap();
        assert!(OfsReview::take(&mut slot, &edited, t.created + 1).is_err());
        assert!(slot.is_some());
    }
    let consumed = OfsReview::take(&mut slot, &t, t.created + 1).unwrap();
    assert_eq!(consumed.since(), original);
    assert!(slot.is_none());
    assert!(OfsReview::take(&mut slot, &t, t.created + 2).is_err());
    // A new process/owner has no pending approval even for a copied row.
    let mut no_live_process_offer = None;
    assert!(OfsReview::take(&mut no_live_process_offer, &t, t.created + 2).is_err());
}
