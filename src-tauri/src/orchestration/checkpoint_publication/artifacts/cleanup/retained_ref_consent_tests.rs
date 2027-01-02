//! Exact REF-only ephemeral review tests, with real SQLite transaction tests
//! in the dedicated owner observation fixture.
use super::*;
use std::time::Duration;

fn ticket() -> Ticket {
    Ticket {
        id: Uuid::new_v4().to_string(),
        target: "ref-owner".to_owned(),
        worktree: "wt-fixture".to_owned(),
        created: 100_000,
        stamp: "original-ref-evidence".to_owned(),
        sample: None,
    }
}

#[test]
fn r3068_ref_original_expiry_or_wall_rollback_is_irreversible_and_wrong_mode_inert() {
    let original = ticket();
    for now in [original.created - 1, original.created + TTL] {
        let mut slot = Some(RefReview::issue(&original, Instant::now(), original.created).unwrap());
        assert!(RefReview::take(&mut slot, &original, now).is_err());
        assert!(slot.is_none());
        assert!(RefReview::take(&mut slot, &original, original.created + 1).is_err());
    }
    let mut slot = Some(RefReview::issue(&original, Instant::now(), original.created).unwrap());
    for field in ["id", "target", "worktree", "stamp", "created", "sample"] {
        let mut wrong: Ticket = serde_json::from_value(json!(original)).unwrap();
        match field {
            "id" => wrong.id = Uuid::new_v4().to_string(),
            "target" => wrong.target = "ofs-mode-or-other-owner".into(),
            "worktree" => wrong.worktree = "wt-other".into(),
            "stamp" => wrong.stamp = "changed-original".into(),
            "created" => wrong.created += 1,
            "sample" => wrong.sample = Some("keep-is-not-ref".into()),
            _ => unreachable!(),
        }
        assert!(RefReview::take(&mut slot, &wrong, original.created + 1).is_err());
        assert!(slot.is_some());
    }
    assert!(RefReview::take(&mut slot, &original, original.created + 1).is_ok());
    assert!(slot.is_none());
    assert!(RefReview::take(&mut slot, &original, original.created + 1).is_err());
}

#[test]
fn r3069_ref_original_monotonic_start_not_restarted_and_exact_issue_bound() {
    let original = ticket();
    let now = Instant::now();
    let mut slot = Some(RefReview::issue(&original, now, original.created).unwrap());
    slot.as_mut().unwrap().since = now
        .checked_sub(Duration::from_millis(TTL as u64 + 1))
        .unwrap();
    assert!(RefReview::take(&mut slot, &original, original.created + 1).is_err());
    assert!(slot.is_none());
    assert!(
        RefReview::issue(
            &original,
            now.checked_sub(Duration::from_millis(TTL as u64 + 1))
                .unwrap(),
            original.created
        )
        .is_err()
    );
    let mut slot = Some(RefReview::issue(&original, now, original.created).unwrap());
    assert_eq!(
        RefReview::take(&mut slot, &original, original.created + 1)
            .unwrap()
            .since(),
        now
    );
}
