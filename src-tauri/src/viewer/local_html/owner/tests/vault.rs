use super::{transfer::second, *};

fn version(doc: &PendingDocument) -> Version {
    Version {
        id: doc.id.clone(),
        generation: doc.generation,
    }
}

fn live(doc: &Preview) -> Version {
    Version {
        id: doc.id.clone(),
        generation: doc.generation,
    }
}

async fn child(f: &Fixture, file: &Preview) -> Lease {
    let moving = f
        .owner
        .prepare_detach(&f.main, vec![live(file)], file.id.clone())
        .unwrap();
    let lease = f.owner.attach(&moving.label).unwrap();
    f.owner.receive_detach(&lease).unwrap();
    moving.wait().await.unwrap();
    lease
}

#[tokio::test]
async fn lock_drops_file_handles_and_cancels_every_old_grant_and_exit_decision() {
    let f = Fixture::new();
    let file = f.open();
    let held = Arc::downgrade(&f.registry.lookup(&file.token).unwrap().root);
    let grant = f.grant(&f.main);
    let other = f.grant(&f.second);
    let consumed = f
        .owner
        .scope
        .consume_grant(&other, &f.second.label)
        .unwrap()
        .revalidate(&f.second.label)
        .unwrap();
    let prior = f.owner.begin_exit().unwrap().operation_id;
    let mut question = f.owner.review_exit(&prior).unwrap().requests.remove(0);
    f.owner.claim_exit(&f.main, &question.notice).unwrap();
    assert!(f.owner.suspend_for_vault().contains(&"main".to_owned()));
    assert!(held.upgrade().is_none());
    assert!(f.registry.lookup(&file.token).is_none());
    assert_eq!(f.fetch(&file.url, &f.main).await.0, StatusCode::FORBIDDEN);
    assert!(question.response.try_recv().is_err());
    assert!(
        f.owner
            .answer_exit(&f.main, &question.notice, true)
            .is_err()
    );
    assert!(f.owner.attach("main").is_err());
    assert!(f.owner.pending(&f.main).is_err());
    assert!(f.owner.begin_exit().is_err());
    assert!(f.owner.review_exit("during").is_err());
    assert!(f.owner.ensure_unguarded_safe().is_err());
    let state = f.owner.vault_status("main").unwrap();
    assert!(state.locked && state.pending && state.review_required && !state.covered);
    assert!(f.owner.confirm_cover("main", state.epoch).is_err());
    assert!(f.owner.vault_status("html-preview-unknown").is_err());
    assert!(f.owner.resume_after_unlock().contains(&"main".to_owned()));
    assert!(f.owner.resume_after_unlock().is_empty());
    let (fresh, first) = f.owner.attach_native("main").unwrap();
    assert!(!first);
    assert_ne!(fresh, f.main);
    assert!(f.owner.pending(&f.main).is_err());
    assert!(f.owner.open(&fresh, &grant, "request").is_err());
    assert!(
        f.owner
            .publish(
                &f.owner.attach(&f.second.label).unwrap(),
                consumed,
                OpenIntent::Open
            )
            .is_err()
    );
    assert!(f.owner.snapshot(&fresh).unwrap().is_empty());
    assert!(f.owner.check_exit(Some(&prior)).is_err());
    let waiting = f.owner.pending(&fresh).unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].id, file.id);
    assert!(waiting[0].generation > file.generation);
    let wire = serde_json::to_string(&waiting).unwrap();
    for field in [
        "token",
        "url",
        "allowScripts",
        "root",
        "allowNetwork",
        &file.token,
    ] {
        assert!(!wire.contains(field));
    }
    assert!(
        f.owner
            .reopen_pending(&fresh, &live(&file), "stale")
            .is_err()
    );
    let reference = version(&waiting[0]);
    let reopened = f
        .owner
        .reopen_pending(&fresh, &reference, "gesture")
        .unwrap();
    assert_eq!(reopened.id, file.id);
    assert!(reopened.generation > reference.generation);
    assert_ne!(reopened.token, file.token);
    assert!(f.owner.pending(&fresh).unwrap().is_empty());
    assert_eq!(f.fetch(&reopened.url, &fresh).await.0, StatusCode::OK);
    assert!(
        f.owner
            .reopen_pending(&fresh, &reference, "duplicate")
            .is_err()
    );
}

#[tokio::test]
async fn only_a_matching_native_window_can_acknowledge_a_cover_after_a_fast_unlock() {
    let f = Fixture::new();
    let file = f.open();
    let prior = child(&f, &file).await;
    let label = &prior.label;
    f.owner.suspend_for_vault();
    let locked = f.owner.vault_status(label).unwrap();
    assert!(locked.locked && locked.pending && locked.covered && !locked.review_required);
    assert!(!f.owner.permits_detached_window(label));
    assert!(f.owner.vault_status("main").unwrap().review_required);
    assert!(!f.owner.vault_status("main").unwrap().pending);
    f.owner.resume_after_unlock();
    assert!(f.owner.confirm_cover(label, locked.epoch).is_err());
    assert!(f.owner.attach(label).is_err());
    let ready = f.owner.vault_status(label).unwrap();
    assert!(!ready.locked && ready.covered && ready.epoch > locked.epoch);
    f.owner.confirm_cover(label, ready.epoch).unwrap();
    assert!(f.owner.confirm_cover(label, ready.epoch).is_err());
    let fresh = f.owner.attach(label).unwrap();
    assert_ne!(fresh, prior);
    assert_eq!(f.owner.detach(&prior), 0);
    assert!(f.owner.snapshot(&fresh).unwrap().is_empty());
    let waiting = f.owner.pending(&fresh).unwrap();
    assert_eq!(waiting[0].id, file.id);
    let main = f.owner.attach("main").unwrap();
    assert!(f.owner.pending(&main).unwrap().is_empty());
    assert!(
        f.owner
            .reopen_pending(&main, &version(&waiting[0]), "other")
            .is_err()
    );
    let operation = f.owner.begin_exit().unwrap().operation_id;
    let request = f.owner.review_exit(&operation).unwrap().requests.remove(0);
    assert_eq!(request.label, *label);
    let claim = f.owner.claim_exit(&fresh, &request.notice).unwrap();
    assert_eq!(claim.documents, [version(&waiting[0])]);
    f.owner.suspend_for_vault();
    assert_eq!(f.owner.destroy_native(&prior), 1);
    assert!(f.owner.vault_status(label).is_err());
    f.owner.resume_after_unlock();
    assert!(!f.owner.permits_detached_window(label));
    let replacement = f.owner.attach(label).unwrap();
    assert_eq!(f.owner.destroy_native(&prior), 0);
    assert!(f.owner.pending(&replacement).unwrap().is_empty());
    assert!(f.owner.ensure_unguarded_safe().is_ok());
}

#[tokio::test]
async fn main_reselection_requires_the_new_child_to_confirm_and_cannot_replace_a_waiting_draft() {
    let f = Fixture::new();
    let file = f.open();
    let original = child(&f, &file).await;
    f.owner.suspend_for_vault();
    let epoch = f.owner.vault_status(&original.label).unwrap().epoch;
    f.owner.confirm_cover(&original.label, epoch).unwrap();
    assert!(f.owner.attach(&original.label).is_err());
    f.owner.resume_after_unlock();
    let target = f.owner.attach(&original.label).unwrap();
    let main = f.owner.attach("main").unwrap();
    let waiting = f.owner.pending(&target).unwrap();
    let id = f.grant(&main);
    let reply = f.owner.open(&main, &id, "request").unwrap();
    assert_eq!(
        reply,
        Opened::Elsewhere {
            document_id: file.id.clone(),
            owner: target.label.clone()
        }
    );
    assert!(f.owner.snapshot(&main).unwrap().is_empty());
    assert!(f.owner.snapshot(&target).unwrap().is_empty());
    let route = f.owner.begin_focus(&main, &id, "request").unwrap();
    assert!(
        f.owner
            .accept_focus(&original, &route.notice, || panic!())
            .is_err()
    );
    assert!(
        f.owner
            .accept_focus(&target, &route.notice, || false)
            .is_err()
    );
    assert!(route.wait().await.is_err());
    assert_eq!(f.owner.pending(&target).unwrap(), waiting);
    let id = f.grant(&main);
    assert!(matches!(
        f.owner.open(&main, &id, "request").unwrap(),
        Opened::Elsewhere { .. }
    ));
    let route = f.owner.begin_focus(&main, &id, "request").unwrap();
    let reopened = f
        .owner
        .accept_focus(&target, &route.notice, || true)
        .unwrap();
    assert_eq!(route.wait().await.unwrap(), live(&reopened));
    assert_eq!(reopened.id, file.id);
    assert!(reopened.generation > waiting[0].generation);
    assert_ne!(reopened.token, file.token);
    assert_eq!(f.fetch(&reopened.url, &main).await.0, StatusCode::FORBIDDEN);
    assert_eq!(f.fetch(&reopened.url, &target).await.0, StatusCode::OK);
}

#[test]
fn a_group_close_validates_suspended_and_live_edits_before_removing_either() {
    let f = Fixture::new();
    let file = f.open();
    let other = second(&f);
    f.owner.suspend_for_vault();
    f.owner.resume_after_unlock();
    let main = f.owner.attach("main").unwrap();
    let pending = f.owner.pending(&main).unwrap();
    let reopened = f
        .owner
        .reopen_pending(&main, &version(&pending[1]), "open")
        .unwrap();
    assert_eq!(reopened.id, other.id);
    let mut selection = vec![live(&reopened), live(&file)];
    assert!(f.owner.close_group(&main, &selection).is_err());
    assert_eq!(f.owner.pending(&main).unwrap(), [pending[0].clone()]);
    assert!(f.registry.lookup(&reopened.token).is_some());
    let retired_grant = f.grant(&main);
    selection[1] = version(&pending[0]);
    f.owner.close_group(&main, &selection).unwrap();
    assert!(f.owner.open(&main, &retired_grant, "request").is_err());
    assert!(f.registry.lookup(&reopened.token).is_none());
    assert!(f.owner.ensure_unguarded_safe().is_ok());
}

#[test]
fn an_unavailable_file_does_not_drop_the_reference_or_widen_the_read_only_reason() {
    let f = Fixture::new();
    let grant = f
        .owner
        .grant(
            &f.main,
            Selection {
                read_only_reason: Some("policy"),
                ..f.selection()
            },
        )
        .unwrap();
    f.owner.open(&f.main, &grant.grant_id, "request").unwrap();
    f.owner.suspend_for_vault();
    f.owner.resume_after_unlock();
    let main = f.owner.attach("main").unwrap();
    let pending = f.owner.pending(&main).unwrap();
    let id = f.grant(&main);
    assert_eq!(
        f.owner.open(&main, &id, "request").unwrap_err().detail,
        "conflicting-read-only-grant"
    );
    fs::remove_file(&f.path).unwrap();
    assert!(
        f.owner
            .reopen_pending(&main, &version(&pending[0]), "attempt")
            .is_err()
    );
    assert_eq!(f.owner.pending(&main).unwrap(), pending);
    assert!(f.owner.snapshot(&main).unwrap().is_empty());
    fs::write(&f.path, "<p>fresh</p>").unwrap();
    let result = f
        .owner
        .reopen_pending(&main, &version(&pending[0]), "retry")
        .unwrap();
    assert_eq!(result.read_only_reason.as_deref(), Some("policy"));
    assert_eq!(result.id, pending[0].id);
}
