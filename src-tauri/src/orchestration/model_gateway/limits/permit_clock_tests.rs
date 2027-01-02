//! Exact one-shot restriction scope on a disposable SQLite settings ledger.
//! No network/account, request body, actual provider key, or billing charge.
use super::*;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tests::login;

fn armed(owner: &OrchestrationService, scope: &Scope, store: &OrchestrationStore) -> Result<Stamp> {
    let revision = scope.observe(
        store,
        "previous",
        &Signal {
            at: 100,
            after: None,
        },
    )?;
    scope.classify(store, &revision, Kind::Quota, 101)?;
    assert!(scope.admit(store, "held-task", 102).is_err());
    scope.decide(store, owner, true, 501)?;
    scope.review(store, owner, 502)
}

#[test]
fn r3016_observed_expired_provider_permit_never_returns_when_wall_clock_rolls_back() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let scope = Scope::new(&login("codex", "account", 1)).unwrap();
    owner
        .commit(|s| {
            let original = armed(&owner, &scope, s)?;
            assert!(original.trial);
            assert!(!waiting(s, "held-task", 502)?);
            let raw = read::<Permit>(s, &scope.permit())?.unwrap();
            assert_eq!(scope.project(s, &owner, 501 + TTL)?["phase"], "review");
            assert!(waiting(s, "held-task", 502)?);
            assert!(scope.admit(s, "held-task", 502).is_err());
            assert!(scope.review(s, &owner, 502).is_err());
            assert!(
                scope
                    .consume(s, &owner, &original, "stale-probe", 502)
                    .is_err()
            );
            assert_eq!(
                read::<Permit>(s, &scope.permit())?.unwrap().revision,
                raw.revision
            );
            assert_eq!(scope.project(s, &owner, 502)?["phase"], "review");
            assert_eq!(scope.hold(s)?.unwrap().trial, None);
            scope.decide(s, &owner, true, 503)?;
            let fresh = scope.review(s, &owner, 504)?;
            assert!(fresh.trial && fresh.revision != original.revision);
            assert!(scope.consume(s, &owner, &original, "old", 504).is_err());
            scope.consume(s, &owner, &fresh, "fresh", 504)?;
            assert!(scope.consume(s, &owner, &fresh, "second", 504).is_err());
            Ok(())
        })
        .unwrap();
}

#[test]
fn r3016_old_exact_stamp_cannot_consume_one_shot_after_expiry_and_clock_return() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let scope = Scope::new(&login("codex", "account", 1)).unwrap();
    let old = owner.commit(|s| armed(&owner, &scope, s)).unwrap();
    owner
        .commit(|s| {
            assert_eq!(scope.project(s, &owner, 501 + TTL)?["phase"], "review");
            Ok(())
        })
        .unwrap();
    // No scheduler check or second review may conveniently retire the old
    // stamp first: this is the actual pre-dispatch consumption boundary.
    owner
        .commit(|s| {
            assert!(scope.consume(s, &owner, &old, "stale", 502).is_err());
            assert!(scope.hold(s)?.unwrap().trial.is_none());
            assert!(read::<Permit>(s, &scope.permit())?.is_some());
            Ok(())
        })
        .unwrap();
}

#[test]
fn r3017_a_backward_wall_observation_retires_even_within_permit_or_waiting_hold() {
    for backward in [503, 99] {
        let owner = OrchestrationService::open_in_memory("g").unwrap();
        let scope = Scope::new(&login("claude-code", "account", 1)).unwrap();
        owner
            .commit(|s| {
                let old = armed(&owner, &scope, s)?;
                assert_eq!(scope.project(s, &owner, 504)?["phase"], "armed");
                assert!(waiting(s, "held-task", backward)?);
                assert!(scope.review(s, &owner, 505).is_err());
                assert!(scope.consume(s, &owner, &old, "replayed", 505).is_err());
                assert_eq!(scope.project(s, &owner, 505)?["phase"], "review");
                Ok(())
            })
            .unwrap();
    }
}

#[test]
fn r3018_monotonic_elapsed_cap_retires_permit_even_if_wall_never_expires() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let scope = Scope::new(&login("codex", "account", 1)).unwrap();
    let start = Instant::now();
    let old = permit_clock::at(start, || owner.commit(|s| armed(&owner, &scope, s))).unwrap();
    permit_clock::at(start + Duration::from_millis(TTL as u64 - 1), || {
        owner
            .commit(|s| {
                assert_eq!(scope.project(s, &owner, 502)?["phase"], "armed");
                Ok(())
            })
            .unwrap();
    });
    permit_clock::at(start + Duration::from_millis(TTL as u64), || {
        owner
            .commit(|s| {
                assert_eq!(scope.project(s, &owner, 502)?["phase"], "review");
                assert!(waiting(s, "held-task", 502)?);
                assert!(scope.review(s, &owner, 502).is_err());
                assert!(scope.consume(s, &owner, &old, "late", 502).is_err());
                Ok(())
            })
            .unwrap();
    });
    // The simulated diagnostic clock cannot re-register a retired key.
    permit_clock::at(start + Duration::from_millis(1), || {
        owner.commit(|s| {
            assert!(scope.review(s, &owner, 503).is_err());
            Ok(())
        })
    })
    .unwrap();
}

#[test]
fn r3019_matching_volatile_identity_epoch_is_required_without_affecting_another_account() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let scope = Scope::new(&login("codex", "account", 1)).unwrap();
    let other = Scope::new(&login("codex", "other", 1)).unwrap();
    let rotated = Scope::new(&login("codex", "account", 2)).unwrap();
    owner
        .commit(|s| {
            let old = armed(&owner, &scope, s)?;
            assert!(rotated.review(s, &owner, 502).is_err());
            assert!(!other.review(s, &owner, 502)?.trial);
            assert!(scope.review(s, &owner, 502)? == old);
            let mut copied = read::<Permit>(s, &scope.permit())?.unwrap();
            let original = copied.clone();
            copied.instance = "wrong-instance".into();
            save(s, &scope.permit(), &copied, 502)?;
            assert!(scope.admit(s, "held-task", 502).is_err());
            save(s, &scope.permit(), &original, 502)?;
            assert!(scope.review(s, &owner, 502)? == old);

            // Observe the real service's epoch token change before durable
            // cleanup (the isolated test deliberately leaves its permit row).
            let epoch = owner.vault_epoch.load(Ordering::Acquire);
            owner.vault_epoch.store(epoch + 1, Ordering::Release);
            assert!(waiting(s, "held-task", 503)?);
            assert!(scope.admit(s, "held-task", 503).is_err());
            owner.vault_epoch.store(epoch, Ordering::Release);
            assert!(scope.consume(s, &owner, &old, "old", 504).is_err());
            assert!(!other.review(s, &owner, 504)?.trial);
            Ok(())
        })
        .unwrap();
}

#[test]
fn r3019_same_owner_authority_loss_retires_ownerless_checks_but_foreign_owner_is_inert() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let foreign = OrchestrationService::open_in_memory("g").unwrap();
    let scope = Scope::new(&login("codex", "account", 1)).unwrap();
    owner
        .commit(|s| {
            let old = armed(&owner, &scope, s)?;
            assert_eq!(scope.project(s, &foreign, 501 + TTL)?["phase"], "review");
            assert!(scope.review(s, &owner, 503)? == old);
            assert!(!waiting(s, "held-task", 503)?);
            Ok(())
        })
        .unwrap();
    // Shutdown's veto precedes cleanup, without rewriting the permit's
    // original numeric epoch. An observation by the original owner must
    // retire this exact volatile grant even before the DB row disappears.
    owner.shutdown();
    owner
        .commit(|s| {
            assert!(read::<Permit>(s, &scope.permit())?.is_some());
            assert_eq!(scope.project(s, &owner, 504)?["phase"], "review");
            assert!(waiting(s, "held-task", 505)?);
            assert!(scope.admit(s, "held-task", 505).is_err());
            Ok(())
        })
        .unwrap();
}

#[test]
fn r3020_rolled_back_one_shot_consumption_is_not_rearmed_by_its_restored_row() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let scope = Scope::new(&login("codex", "account", 1)).unwrap();
    let stamp = owner.commit(|s| armed(&owner, &scope, s)).unwrap();
    let failed = owner.commit(|s| {
        scope.consume(s, &owner, &stamp, "failed-transaction", 503)?;
        Err::<(), _>(blocked())
    });
    assert!(failed.is_err());
    owner
        .commit(|s| {
            // Existing durable decision and restriction were rolled back, but
            // the volatile one-shot lifetime is intentionally fail-closed.
            assert!(read::<Permit>(s, &scope.permit())?.is_some());
            assert!(scope.hold(s)?.unwrap().trial.is_none());
            assert!(scope.consume(s, &owner, &stamp, "retry", 504).is_err());
            assert_eq!(scope.project(s, &owner, 504)?["phase"], "review");
            scope.decide(s, &owner, true, 505)?;
            let fresh = scope.review(s, &owner, 506)?;
            scope.consume(s, &owner, &fresh, "fresh", 506)?;
            assert!(scope.consume(s, &owner, &fresh, "extra", 506).is_err());
            Ok(())
        })
        .unwrap();
}
