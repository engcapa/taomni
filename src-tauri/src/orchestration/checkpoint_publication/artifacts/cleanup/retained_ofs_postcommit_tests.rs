//! Actual SQLite successful-COMMIT boundary checks with the original OFS
//! monotonic clock aged almost to TTL in a disposable local Agent profile.
//! No Git or external action; no wall-clock modification.
use super::*;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
    time::Duration,
};

fn primary() -> (tempfile::TempDir, Arc<OrchestrationService>, String, u64) {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("profile");
    crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
    let service = Arc::new(OrchestrationService::open_persistent(&profile, "g").unwrap());
    let owner = service.subscribe("main").unwrap();
    let epoch = service.vault_epoch();
    (dir, service, owner.subscription_id, epoch)
}
fn draft(ctx: &Context<'_>, created: i64) -> Ticket {
    Ticket {
        id: Uuid::new_v4().to_string(),
        target: Basis::PackedOfsConflicts.target(ctx).unwrap(),
        worktree: "fixture".into(),
        created,
        stamp: "exact original OFS fixture".into(),
        sample: None,
    }
}
fn position(s: &OrchestrationService) -> Option<Value> {
    read(&s.store_guard().unwrap(), TICKET).unwrap()
}
fn no_offer(service: &OrchestrationService, owner: &str, epoch: u64) {
    let _store = service.store_guard().unwrap();
    let _authority = service.authority_guard(COMMAND, epoch).unwrap();
    let mut guard = service.owner_subscription_guard(owner).unwrap();
    assert!(guard.with_slot(|slot| slot.is_none()).unwrap());
}
fn aged() -> Instant {
    Instant::now()
        .checked_sub(Duration::from_millis(TTL as u64 - 1_500))
        .unwrap()
}
fn delay_commit(service: &Arc<OrchestrationService>, since: Instant) -> Arc<AtomicBool> {
    let observed = Arc::new(AtomicBool::new(false));
    let o = observed.clone();
    let weak = Arc::downgrade(service);
    service
        .store_guard()
        .unwrap()
        .conn
        .commit_hook(Some(move || {
            assert!(
                weak.upgrade()
                    .is_some_and(|s| s.winner_commit_gates_locked())
            );
            let left = (TTL as u128).saturating_sub(since.elapsed().as_millis());
            std::thread::sleep(Duration::from_millis(left as u64 + 40));
            assert!(since.elapsed().as_millis() >= TTL as u128);
            o.store(true, Ordering::SeqCst);
            false // actual successful SQLite COMMIT, not a rollback
        }))
        .unwrap();
    observed
}
fn unhook(service: &OrchestrationService) {
    service
        .store_guard()
        .unwrap()
        .conn
        .commit_hook(None::<fn() -> bool>)
        .unwrap();
}

#[test]
fn r3071_ofs_real_commit_crosses_original_monotonic_issue_deadline_no_view_or_latch() {
    let (_dir, service, owner, epoch) = primary();
    let ctx = Context {
        service: &service,
        epoch,
        run: "fixture",
        index_owner: Some(&owner),
    };
    let now = || 100_000;
    let t = draft(&ctx, now());
    let value = json!(t);
    let since = aged();
    let crossed = delay_commit(&service, since);
    assert!(
        issue_at(&ctx, since, now, |s| {
            write(s, TICKET, &value, now())?;
            Ok((t, json!({"status":"inspection"})))
        })
        .is_err()
    );
    assert!(crossed.load(Ordering::SeqCst));
    assert_eq!(position(&service), Some(value.clone()));
    no_offer(&service, &owner, epoch);
    unhook(&service);
    let original: Ticket = serde_json::from_value(value).unwrap();
    assert!(consume_at(&ctx, &original.id, &original.worktree, now).is_err());
    dismiss(&ctx, &original.id).unwrap();
    assert!(position(&service).is_none());
}

#[test]
fn r3072_ofs_real_commit_crosses_consume_deadline_busy_is_dismiss_only() {
    let (_dir, service, owner, epoch) = primary();
    let ctx = Context {
        service: &service,
        epoch,
        run: "fixture",
        index_owner: Some(&owner),
    };
    let now = || 100_000;
    let t = draft(&ctx, now());
    let value = json!(t);
    let since = aged();
    issue_at(&ctx, since, now, |s| {
        write(s, TICKET, &value, now())?;
        Ok((t, json!({"status":"inspection"})))
    })
    .unwrap();
    let original: Ticket = serde_json::from_value(value).unwrap();
    let crossed = delay_commit(&service, since);
    assert!(consume_at(&ctx, &original.id, &original.worktree, now).is_err());
    assert!(crossed.load(Ordering::SeqCst));
    assert_eq!(position(&service).unwrap()["retainedBusy"], original.id);
    no_offer(&service, &owner, epoch);
    unhook(&service);
    assert!(consume_at(&ctx, &original.id, &original.worktree, now).is_err());
    dismiss(&ctx, &original.id).unwrap();
}

#[test]
fn r3073_ofs_real_final_commit_crosses_original_report_deadline_clears_without_release() {
    let (_dir, service, owner, epoch) = primary();
    let ctx = Context {
        service: &service,
        epoch,
        run: "fixture",
        index_owner: Some(&owner),
    };
    let now = || 100_000;
    let t = draft(&ctx, now());
    let value = json!(t);
    let since = aged();
    issue_at(&ctx, since, now, |s| {
        write(s, TICKET, &value, now())?;
        Ok((t, json!({"status":"inspection"})))
    })
    .unwrap();
    let t: Ticket = serde_json::from_value(value).unwrap();
    let (_, _, original) = consume_at(&ctx, &t.id, &t.worktree, now).unwrap();
    let mut claim = Claim::new(&ctx, t.id.clone(), t.created, Basis::PackedOfsConflicts).unwrap();
    claim.since = original.since();
    let crossed = delay_commit(&service, since);
    assert!(
        commit_basis(
            &ctx,
            Basis::PackedOfsConflicts,
            |_: &Value| claim.timely_at(now()),
            |s| {
                clear(s)?;
                Ok(json!({"status":"conflictsReport","entries":[{"position":1}]}))
            }
        )
        .is_err()
    );
    assert!(crossed.load(Ordering::SeqCst));
    assert!(position(&service).is_none());
    assert!(claim.timely_at(now()).is_err());
    no_offer(&service, &owner, epoch);
    unhook(&service);
    assert!(consume_at(&ctx, &t.id, &t.worktree, now).is_err());
}

#[test]
fn r3074_ofs_actual_commit_clock_rollback_and_failed_sql_cannot_revive_offer() {
    let (_dir, service, owner, epoch) = primary();
    let ctx = Context {
        service: &service,
        epoch,
        run: "fixture",
        index_owner: Some(&owner),
    };
    let clock = Arc::new(AtomicI64::new(100_000));
    let now = || clock.load(Ordering::SeqCst);
    let t = draft(&ctx, now());
    let value = json!(t);
    let backwards = t.created - 1;
    let c = clock.clone();
    let weak = Arc::downgrade(&service);
    service
        .store_guard()
        .unwrap()
        .conn
        .commit_hook(Some(move || {
            assert!(
                weak.upgrade()
                    .is_some_and(|s| s.winner_commit_gates_locked())
            );
            c.store(backwards, Ordering::SeqCst);
            false
        }))
        .unwrap();
    assert!(
        issue_at(&ctx, Instant::now(), now, |s| {
            write(s, TICKET, &value, now())?;
            Ok((t, json!({"status":"inspection"})))
        })
        .is_err()
    );
    let t: Ticket = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(position(&service), Some(value));
    no_offer(&service, &owner, epoch);
    unhook(&service);
    clock.store(t.created + 1, Ordering::SeqCst);
    assert!(consume_at(&ctx, &t.id, &t.worktree, now).is_err());
    dismiss(&ctx, &t.id).unwrap();
    let t = draft(&ctx, now());
    let value = json!(t);
    issue_at(&ctx, Instant::now(), now, |s| {
        write(s, TICKET, &value, now())?;
        Ok((t, json!({"status":"inspection"})))
    })
    .unwrap();
    let t: Ticket = serde_json::from_value(value.clone()).unwrap();
    service.store_guard().unwrap().conn.execute_batch("CREATE TEMP TRIGGER fail_ofs BEFORE UPDATE ON main.settings BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
    assert!(consume_at(&ctx, &t.id, &t.worktree, now).is_err());
    assert_eq!(position(&service), Some(value));
    no_offer(&service, &owner, epoch);
    service
        .store_guard()
        .unwrap()
        .conn
        .execute_batch("DROP TRIGGER fail_ofs")
        .unwrap();
    assert!(consume_at(&ctx, &t.id, &t.worktree, now).is_err());
    dismiss(&ctx, &t.id).unwrap();
}

#[test]
fn r3075_ofs_healthy_original_one_shot_and_other_modes_cannot_spend_it() {
    let (_dir, service, owner, epoch) = primary();
    let ctx = Context {
        service: &service,
        epoch,
        run: "fixture",
        index_owner: Some(&owner),
    };
    let other = service.subscribe("main").unwrap().subscription_id;
    let stranger = Context {
        service: &service,
        epoch,
        run: "fixture",
        index_owner: Some(&other),
    };
    let now = || 100_000;
    let t = draft(&ctx, now());
    let value = json!(t);
    let since = Instant::now();
    issue_at(&ctx, since, now, |s| {
        write(s, TICKET, &value, now())?;
        Ok((t, json!({"status":"inspection"})))
    })
    .unwrap();
    let t: Ticket = serde_json::from_value(value.clone()).unwrap();
    assert!(consume_at(&stranger, &t.id, &t.worktree, now).is_err());
    assert!(consume_at(&ctx, &Uuid::new_v4().to_string(), &t.worktree, now).is_err());
    assert!(super::super::ref_consent::consume(&ctx, &t.id, &t.worktree).is_err());
    assert_eq!(position(&service), Some(value));
    let (_, _, original) = consume_at(&ctx, &t.id, &t.worktree, now).unwrap();
    assert_eq!(original.since(), since);
    assert!(consume_at(&ctx, &t.id, &t.worktree, now).is_err());
    dismiss(&ctx, &t.id).unwrap();
}
