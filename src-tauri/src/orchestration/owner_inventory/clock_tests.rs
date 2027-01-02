//! The same private review boundary governs USB names and network counts.
use super::*;

fn cases<S: Source>() {
    let epoch = 7;
    let mut pending = Pending::<S>::default();
    let plan = pending.offer(epoch);
    let id = plan["review"].as_str().unwrap();
    let start = pending.0.as_ref().unwrap().started;
    let at = pending.0.as_ref().unwrap().until - Duration::from_millis(TTL_MS as u64);
    for elapsed in [0, 4, 8] {
        assert!(
            pending
                .active_at(
                    id,
                    epoch,
                    start + elapsed,
                    at + Duration::from_millis(elapsed as u64)
                )
                .is_ok()
        );
    }
    // A rollback is still inside the original review interval. Previously
    // only the lower bound and TTL were checked, so this was accepted.
    assert!(
        pending
            .active_at(id, epoch, start + 5, at + Duration::from_millis(10))
            .is_err()
    );
    assert!(pending.0.is_none());
    assert!(
        pending
            .active_at(id, epoch, start + 12, at + Duration::from_millis(12))
            .is_err()
    );

    let fresh = pending.offer(epoch);
    let fresh_id = fresh["review"].as_str().unwrap();
    let fresh_start = pending.0.as_ref().unwrap().started;
    let fresh_at = pending.0.as_ref().unwrap().until - Duration::from_millis(TTL_MS as u64);
    // Neither a stale review nor a stale epoch owns the new clock.
    assert!(
        pending
            .active_at(id, epoch, fresh_start - 100, fresh_at)
            .is_err()
    );
    assert!(
        pending
            .active_at(fresh_id, epoch + 1, fresh_start - 100, fresh_at)
            .is_err()
    );
    assert!(
        pending
            .active_at(fresh_id, epoch, fresh_start, fresh_at)
            .is_ok()
    );
    // Equality is legal (multiple observations can occur in one ms).
    assert!(
        pending
            .active_at(
                fresh_id,
                epoch,
                fresh_start,
                fresh_at + Duration::from_millis(1)
            )
            .is_ok()
    );
    // No wall adjustment can extend the independent monotonic deadline.
    let expires = fresh_at + Duration::from_millis(TTL_MS as u64);
    assert!(
        pending
            .active_at(fresh_id, epoch, fresh_start + 1, expires)
            .is_err()
    );
    assert!(pending.0.is_none());
}

#[test]
fn r2896_owner_inventory_time_observations_are_terminal_and_never_move_between_reviews() {
    cases::<crate::serial::Inventory>();
    cases::<crate::nettools::Inventory>();
}

fn io_cases<S: Source>(sample: impl Fn() -> S) {
    use crate::orchestration::store::snapshot::Directory;
    let folder = tempfile::tempdir().unwrap();
    let profile = folder.path().canonicalize().unwrap().join("local");
    Directory::create(&profile).unwrap();
    let owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let sub = owner.subscribe("main").unwrap().subscription_id;
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    let offer = || {
        S::with_pending(&owner, &sub, |p| {
            Ok(p.offer(epoch)["review"].as_str().unwrap().to_owned())
        })
        .unwrap()
    };
    let forward_observation = |id: &str| {
        S::with_pending(&owner, &sub, |p| {
            // Feed this exact review a later observed wall sample while keeping
            // the actual monotonic time unchanged. Subsequent real clock reads
            // represent rollback. The synthetic sample is within the TTL.
            let next = p.0.as_ref().unwrap().started + 20_000;
            p.active_at(id, epoch, next, Instant::now())?;
            Ok(())
        })
        .unwrap()
    };
    let forbidden = |_: &dyn Fn() -> bool| -> Observation<S> {
        panic!("withdrawn review must never traverse kernel metadata")
    };

    // A rollback while awaiting owner confirmation is already terminal.
    let waiting = offer();
    forward_observation(&waiting);
    assert!(collect::<S>(&owner, &sub, &waiting, epoch, false, forbidden).is_err());
    assert!(collect::<S>(&owner, &sub, &waiting, epoch, false, forbidden).is_err());
    assert!(S::with_pending(&owner, &sub, |p| Ok(p.0.is_none())).unwrap());

    // Even a source which completes after the live predicate changes
    // cannot publish its original names/counts over the old consent.
    let reading = offer();
    assert!(
        collect::<S>(&owner, &sub, &reading, epoch, false, |live| {
            assert!(live());
            forward_observation(&reading);
            assert!(!live());
            Ok(sample())
        })
        .is_err()
    );
    assert!(collect::<S>(&owner, &sub, &reading, epoch, false, forbidden).is_err());
    assert!(S::with_pending(&owner, &sub, |p| Ok(p.0.is_none())).unwrap());

    // The normal first disclosure and comparison still work. A rollback
    // after that comparison denies the next I/O even though authorization
    // originally happened earlier and monotonic expiry is not yet reached.
    let visible = offer();
    let result = collect::<S>(&owner, &sub, &visible, epoch, false, |_| Ok(sample())).unwrap();
    assert_eq!(result.as_object().unwrap().len(), 3);
    assert!(result.get(S::FIELD).is_some());
    let due = || {
        S::with_pending(&owner, &sub, |p| {
            let Stage::Visible { last, .. } = &mut p.0.as_mut().unwrap().stage else {
                panic!("expected visible source")
            };
            *last = Instant::now() - Duration::from_secs(4);
            Ok(())
        })
        .unwrap()
    };
    due();
    let compared = collect::<S>(&owner, &sub, &visible, epoch, true, |_| Ok(sample())).unwrap();
    assert_eq!(compared["current"], true);
    assert_eq!(compared["checksLeft"], CHECKS - 1);
    assert!(compared.get(S::FIELD).is_none());
    due();
    forward_observation(&visible);
    assert!(collect::<S>(&owner, &sub, &visible, epoch, true, forbidden).is_err());
    assert!(collect::<S>(&owner, &sub, &visible, epoch, true, forbidden).is_err());
    let fresh = offer();
    assert!(collect::<S>(&owner, &sub, &visible, epoch, true, forbidden).is_err());
    assert!(collect::<S>(&owner, &sub, &fresh, epoch, false, |_| Ok(sample())).is_ok());
}

#[test]
fn r2896_owner_inventory_rollback_before_release_or_after_compare_retires_only_its_source() {
    io_cases(|| crate::serial::Inventory {
        names: vec!["ttyUSB1".to_owned()],
        fingerprint: [3; 32],
    });
    io_cases(|| crate::nettools::Inventory {
        counts: Default::default(),
        fingerprint: [9; 32],
    });
}
