//! Actual SQLite COMMIT boundary in a new local Agent profile, with a
//! deterministic private test clock. No Git or external actions.
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicI64, Ordering},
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
        target: Basis::PackedRefConflicts.target(ctx).unwrap(),
        worktree: "fixture".into(),
        created,
        stamp: "exact original REF fixture".into(),
        sample: None,
    }
}
fn position(s: &OrchestrationService) -> Option<Value> {
    read(&s.store_guard().unwrap(), TICKET).unwrap()
}
fn crossing(
    service: &Arc<OrchestrationService>,
    clock: &Arc<AtomicI64>,
    deadline: i64,
) -> Arc<AtomicBool> {
    let observed = Arc::new(AtomicBool::new(false));
    let o = observed.clone();
    let c = clock.clone();
    let weak = Arc::downgrade(service);
    service
        .store_guard()
        .unwrap()
        .conn
        .commit_hook(Some(move || {
            o.store(
                weak.upgrade()
                    .is_some_and(|s| s.winner_commit_gates_locked()),
                Ordering::SeqCst,
            );
            c.store(deadline, Ordering::SeqCst);
            false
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
fn no_offer(service: &OrchestrationService, owner: &str, epoch: u64) {
    let _store = service.store_guard().unwrap();
    let _authority = service.authority_guard(COMMAND, epoch).unwrap();
    let mut handle = service.owner_subscription_guard(owner).unwrap();
    assert!(handle.with_ref_slot(|slot| slot.is_none()).unwrap());
}

#[test]
fn r3069_ref_actual_core_commit_crosses_issue_and_consume_deadline_without_live_offer() {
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
    let expires = t.created + TTL;
    let held = crossing(&service, &clock, expires);
    assert!(
        issue_at(&ctx, Instant::now(), now, |s| {
            write(s, TICKET, &value, now())?;
            Ok((t, json!({"status":"inspection"})))
        })
        .is_err()
    );
    assert!(held.load(Ordering::SeqCst));
    assert_eq!(position(&service), Some(value.clone()));
    no_offer(&service, &owner, epoch);
    unhook(&service);
    let t: Ticket = serde_json::from_value(value).unwrap();
    clock.store(expires - 1, Ordering::SeqCst);
    assert!(consume_at(&ctx, &t.id, &t.worktree, now).is_err());
    dismiss(&ctx, &t.id).unwrap();
    let t = draft(&ctx, now());
    let value = json!(t);
    let expires = t.created + TTL;
    issue_at(&ctx, Instant::now(), now, |s| {
        write(s, TICKET, &value, now())?;
        Ok((t, json!({"status":"inspection"})))
    })
    .unwrap();
    let t: Ticket = serde_json::from_value(value).unwrap();
    let held = crossing(&service, &clock, expires);
    assert!(consume_at(&ctx, &t.id, &t.worktree, now).is_err());
    assert!(held.load(Ordering::SeqCst));
    assert_eq!(position(&service).unwrap()["retainedBusy"], t.id);
    no_offer(&service, &owner, epoch);
    unhook(&service);
    clock.store(expires - 1, Ordering::SeqCst);
    assert!(consume_at(&ctx, &t.id, &t.worktree, now).is_err());
    dismiss(&ctx, &t.id).unwrap();
}

#[test]
fn r3069_ref_actual_core_commit_crosses_result_deadline_withholds_report_and_cannot_replay() {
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
    let expires = t.created + TTL;
    issue_at(&ctx, Instant::now(), now, |s| {
        write(s, TICKET, &value, now())?;
        Ok((t, json!({"status":"inspection"})))
    })
    .unwrap();
    let t: Ticket = serde_json::from_value(value).unwrap();
    let (_, _, original) = consume_at(&ctx, &t.id, &t.worktree, now).unwrap();
    let mut claim = Claim::new(&ctx, t.id.clone(), t.created, Basis::PackedRefConflicts).unwrap();
    claim.since = original.since();
    let held = crossing(&service, &clock, expires);
    assert!(
        commit(
            &ctx,
            |_: &Value| claim.timely_at(now()),
            |s| {
                clear(s)?;
                Ok(json!({"status":"conflictsReport","entries":[{"position":1}]}))
            }
        )
        .is_err()
    );
    assert!(held.load(Ordering::SeqCst));
    assert!(position(&service).is_none());
    no_offer(&service, &owner, epoch);
    unhook(&service);
    clock.store(expires - 1, Ordering::SeqCst);
    assert!(claim.timely_at(now()).is_err());
    assert!(consume_at(&ctx, &t.id, &t.worktree, now).is_err());
}
