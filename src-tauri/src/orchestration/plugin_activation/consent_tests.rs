use super::*;

fn owner() -> Owner {
    Owner {
        binding: Binding {
            generation: "profile".into(),
            subscription_id: format!("sub-{}", Uuid::new_v4().simple()),
            operation: fresh(),
            module: Target::Image,
        },
        epoch: 13,
        intent: Intent::Enable,
        renderer: 9,
    }
}
fn ticket(owner: &Owner) -> Ticket {
    Ticket::new(owner.clone(), Proof::detached(owner.binding.module)).unwrap()
}
fn approval(t: &Ticket) -> Approval {
    let view = t.view();
    let mut data = view["package"].clone();
    data["confirmation"] = view["confirmation"].clone();
    data["confirmed"] = json!(true);
    serde_json::from_value(data).unwrap()
}
fn staged() -> (Pending, Owner, Approval) {
    let original = owner();
    let t = ticket(&original);
    let confirm = approval(&t);
    let mut p = Pending::default();
    p.begin(&original).unwrap();
    p.publish(t).unwrap();
    (p, original, confirm)
}

#[test]
fn r1326_enable_requires_an_exact_review_of_the_approved_disabled_target() {
    assert!(Ticket::new(owner(), Proof::detached_verified(Target::Image)).is_err());
    assert!(Ticket::new(owner(), Proof::detached(Target::Pdf)).is_err());
    let original = owner();
    let t = ticket(&original);
    assert!(t.accepts(&original, &approval(&t)));
    assert!(!ticket(&original).accepts(&original, &approval(&t)));
}

#[test]
fn r1326_no_principal_or_module_can_borrow_a_review() {
    let (mut pending, original, a) = staged();
    for i in 0..6 {
        let mut changed = original.clone();
        match i {
            0 => changed.binding.generation = "other".into(),
            1 => changed.binding.subscription_id = owner().binding.subscription_id,
            2 => changed.binding.operation = fresh(),
            3 => changed.binding.module = Target::Pdf,
            4 => changed.epoch += 1,
            _ => changed.renderer += 1,
        }
        assert!(pending.claim(&changed, &a).is_err());
        pending.discard(&changed);
    }
    assert!(pending.claim(&original, &a).is_ok());
}

#[test]
fn r1326_wrong_confirmation_or_archive_burns_only_that_review() {
    for i in 0..6 {
        let (mut pending, original, mut a) = staged();
        match i {
            0 => a.confirmed = false,
            1 => a.permission = "network.egress".into(),
            2 => a.version = "0.2.5".into(),
            3 => a.module_id = Target::Pdf.id().into(),
            4 => a.archive_sha256 = "b".repeat(64),
            _ => a.confirmation = fresh(),
        }
        assert!(pending.claim(&original, &a).is_err());
        assert!(pending.0.is_none());
    }
}

#[test]
fn r1326_claim_is_single_use_even_if_a_result_is_lost() {
    let (mut pending, original, a) = staged();
    let used = pending.claim(&original, &a).unwrap();
    assert!(pending.claim(&original, &a).is_err());
    assert!(pending.begin(&original).is_err());
    assert!(pending.submitting(&original, &used).is_ok());
    assert!(pending.submitting(&original, &ticket(&original)).is_err());
    pending.discard(&original);
    assert!(pending.submitting(&original, &used).is_err());
    assert!(pending.claim(&original, &a).is_err());
}

#[test]
fn r1326_expiry_uses_wall_and_monotonic_time_including_rollback() {
    let original = owner();
    let t = ticket(&original);
    assert!(t.valid_at(t.created, Instant::now()));
    assert!(!t.valid_at(t.created - 1, Instant::now()));
    assert!(!t.valid_at(t.expires(), Instant::now()));
    assert!(!t.valid_at(t.created, t.deadline));
    let (mut p, o, a) = staged();
    let Some(Phase::Waiting(t)) = &mut p.0 else {
        panic!("not staged");
    };
    t.deadline = Instant::now();
    assert!(p.claim(&o, &a).is_err());
    assert!(p.begin(&o).is_ok());
}

#[test]
fn r1326_withdrawn_check_cannot_publish_over_a_new_target() {
    let old = owner();
    let mut new = old.clone();
    new.binding.operation = fresh();
    new.binding.module = Target::Pdf;
    let mut pending = Pending::default();
    pending.begin(&old).unwrap();
    assert!(pending.begin(&new).is_err());
    pending.withdraw(&old);
    pending.begin(&new).unwrap();
    assert!(pending.publish(ticket(&old)).is_err());
    let next = ticket(&new);
    let a = approval(&next);
    pending.publish(next).unwrap();
    pending.withdraw(&old);
    assert!(pending.claim(&new, &a).is_ok());
}

#[test]
fn r1326_cancel_before_consent_never_consumes_another_subscription() {
    let (mut p, original, a) = staged();
    let other = owner();
    p.withdraw(&other);
    assert!(p.0.is_some());
    p.withdraw(&original);
    assert!(p.claim(&original, &a).is_err());
    p.begin(&original).unwrap();
    let next = ticket(&original);
    let confirm = approval(&next);
    p.publish(next).unwrap();
    let live = p.claim(&original, &confirm).unwrap();
    p.withdraw(&original);
    assert!(p.submitting(&original, &live).is_ok());
}

#[test]
fn r1326_replacement_epoch_cannot_consume_or_post_an_old_operation() {
    let (mut p, original, a) = staged();
    let mut changed = original.clone();
    changed.epoch += 1;
    changed.binding.operation = fresh();
    p.begin(&changed).unwrap();
    assert!(p.claim(&original, &a).is_err());
    assert!(p.publish(ticket(&original)).is_err());
    p.publish(ticket(&changed)).unwrap();
    assert!(p.claim(&changed, &a).is_err());
}
