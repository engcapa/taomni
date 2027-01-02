//! Record the actual SQLite commit boundary, not just a preceding callback.
//! These isolated tests never dispatch a worker or write to a Git repository.
use super::*;
use recovery::commit_receipt;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

fn primary() -> (tempfile::TempDir, Arc<OrchestrationService>, String, u64) {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("profile");
    crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
    let service = Arc::new(OrchestrationService::open_persistent(&profile, "g").unwrap());
    let owner = service.subscribe("main").unwrap();
    let epoch = service.vault_epoch();
    service
        .check_race_review(&owner.subscription_id, epoch)
        .unwrap();
    (dir, service, owner.subscription_id, epoch)
}

#[test]
fn recovery_keeps_both_live_permissions_through_sqlite_commit_and_fences_revocation() {
    let (_dir, service, owner, epoch) = primary();
    let slot = slot();
    let prior = service.commit(|s| slot.reserve(s, 10)).unwrap();
    let (ask, waiting) = mpsc::sync_channel(1);
    let (attempt, attempting) = mpsc::sync_channel(1);
    let held = Arc::new(AtomicBool::new(false));
    {
        let held = Arc::clone(&held);
        let weak = Arc::downgrade(&service);
        service
            .store_guard()
            .unwrap()
            .conn
            .commit_hook(Some(move || {
                // This hook is invoked *inside* SQLite's actual COMMIT, after the
                // modifying closure returned. Only proceed if both gates still hold.
                let guarded = weak
                    .upgrade()
                    .is_some_and(|s| s.winner_commit_gates_locked());
                held.store(guarded, Ordering::SeqCst);
                ask.send(()).is_err()
                    || attempting.recv_timeout(Duration::from_secs(5)).is_err()
                    || !guarded
            }))
            .unwrap();
    }
    let revoker = {
        let service = Arc::clone(&service);
        let owner = owner.clone();
        std::thread::spawn(move || {
            waiting.recv_timeout(Duration::from_secs(5)).unwrap();
            attempt.send(()).unwrap();
            service.unsubscribe_window(&owner, "main")
        })
    };
    let finished = commit_receipt(
        &service,
        &owner,
        epoch,
        |_| Ok(()),
        || Ok(()),
        |s| slot.close_absent(s, &prior, 60_010),
    );
    service
        .store_guard()
        .unwrap()
        .conn
        .commit_hook(None::<fn() -> bool>)
        .unwrap();
    assert!(revoker.join().unwrap());
    finished.unwrap();
    assert!(held.load(Ordering::SeqCst));
    let writer = service.store_guard().unwrap();
    assert!(slot.load(&writer).unwrap().is_none());
    assert_eq!(audits(&writer)[1].1, "absenceConfirmed");
    drop(writer);
    assert!(
        commit_receipt(
            &service,
            &owner,
            epoch,
            |_| Ok(()),
            || Ok(()),
            |_| -> Result<()> { panic!("unsubscribed owner must not reach mutation") }
        )
        .is_err()
    );
}

#[test]
fn a_ticket_expiring_after_staged_deletion_rolls_back_intent_and_close_audit() {
    let (_dir, service, owner, epoch) = primary();
    let slot = slot();
    let prior = service.commit(|s| slot.reserve(s, 10)).unwrap();
    let ticket = WinnerReview::issue("fresh-recovery".into(), 60_010).unwrap();
    let clock = std::cell::Cell::new(60_011);
    let out = commit_receipt(
        &service,
        &owner,
        epoch,
        |_| Ok(()),
        || ticket.current("fresh-recovery", clock.get()),
        |s| {
            slot.close_absent(s, &prior, clock.get())?;
            clock.set(120_010);
            Ok(())
        },
    );
    assert!(out.is_err());
    let writer = service.store_guard().unwrap();
    assert_eq!(slot.interrupted(&writer, 120_010).unwrap(), prior);
    assert_eq!(audits(&writer).len(), 1);
}
