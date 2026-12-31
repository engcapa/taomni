use super::{transfer::second, *};

fn version(doc: &Preview) -> Version {
    Version {
        id: doc.id.clone(),
        generation: doc.generation,
    }
}

fn pending(doc: &PendingDocument) -> Version {
    Version {
        id: doc.id.clone(),
        generation: doc.generation,
    }
}

async fn detach(f: &Fixture, docs: &[&Preview]) -> (Lease, DetachedGroup) {
    let moving = f
        .owner
        .prepare_detach(
            &f.main,
            docs.iter().map(|doc| version(doc)).collect(),
            docs[0].id.clone(),
        )
        .unwrap();
    let child = f.owner.attach(&moving.label).unwrap();
    let received = f.owner.receive_detach(&child).unwrap();
    moving.wait().await.unwrap();
    (child, received)
}

#[tokio::test]
async fn returning_both_live_and_pending_documents_rotates_all_handles_without_loading_a_file() {
    let f = Fixture::new();
    let a = f.open();
    let b = second(&f);
    let (child, moved) = detach(&f, &[&a, &b]).await;
    let current = f
        .owner
        .reopen_pending(&child, &pending(&moved.documents[0]), "child")
        .unwrap();
    let old_grant = f.grant(&child);
    let returning = f
        .owner
        .prepare_return(
            &child,
            &f.main,
            vec![pending(&moved.documents[1]), version(&current)],
            a.id.clone(),
        )
        .unwrap();
    assert!(f.owner.accept_return(&f.main, "random").is_err());
    assert!(f.owner.accept_return(&child, &returning.notice).is_err());
    assert!(f.owner.receive_detach(&f.main).is_err());
    assert!(f.owner.snapshot(&f.main).unwrap().is_empty());
    assert_eq!(f.fetch(&current.url, &child).await.0, StatusCode::OK);

    let group = f.owner.accept_return(&f.main, &returning.notice).unwrap();
    assert!(f.owner.accept_return(&f.main, &returning.notice).is_err());
    returning.wait().await.unwrap();
    assert_eq!(group.active_id, a.id);
    assert_eq!(group.documents[0].id, b.id);
    assert_eq!(group.documents[1].id, a.id);
    assert!(group.documents[0].generation > current.generation);
    assert!(group.documents[1].generation > group.documents[0].generation);
    assert_eq!(f.owner.pending(&f.main).unwrap(), group.documents);
    assert!(f.owner.snapshot(&child).unwrap().is_empty());
    assert!(f.owner.pending(&child).unwrap().is_empty());
    assert!(f.owner.snapshot(&f.main).unwrap().is_empty());
    assert!(f.registry.lookup(&current.token).is_none());
    assert!(f.owner.open(&child, &old_grant, "request").is_err());
    assert_eq!(f.fetch(&current.url, &child).await.0, StatusCode::FORBIDDEN);
    assert_eq!(
        f.fetch(&current.url, &f.main).await.0,
        StatusCode::FORBIDDEN
    );
    let wire = serde_json::to_string(&group).unwrap();
    for field in [
        "token",
        "url",
        "allowScripts",
        "allowNetwork",
        &current.token,
    ] {
        assert!(!wire.contains(field));
    }
    f.owner.detach(&child);
    let reopened = f
        .owner
        .reopen_pending(&f.main, &pending(&group.documents[1]), "main")
        .unwrap();
    assert_eq!(reopened.id, a.id);
    assert!(reopened.generation > group.documents[1].generation);
    assert_eq!(f.fetch(&reopened.url, &f.main).await.0, StatusCode::OK);
    assert_eq!(f.owner.pending(&f.main).unwrap(), group.documents[..1]);
}

#[tokio::test]
async fn declining_a_return_wakes_only_its_sender_and_keeps_its_active_file() {
    let f = Fixture::new();
    let a = f.open();
    let (child, moved) = detach(&f, &[&a]).await;
    let file = f
        .owner
        .reopen_pending(&child, &pending(&moved.documents[0]), "child")
        .unwrap();
    let reserve = || {
        f.owner
            .prepare_return(&child, &f.main, vec![version(&file)], a.id.clone())
            .unwrap()
    };
    let first = reserve();
    let old = first.notice.clone();
    let mut expired = f.main.clone();
    expired.instance.push('x');
    assert!(f.owner.decline_return(&child, &old).is_err());
    assert!(f.owner.decline_return(&expired, &old).is_err());
    assert!(f.owner.decline_return(&f.main, "other").is_err());
    f.owner.decline_return(&f.main, &old).unwrap();
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(1), first.wait())
            .await
            .expect("decline must wake the sender immediately")
            .is_err()
    );
    assert!(f.owner.pending(&f.main).unwrap().is_empty());
    assert_eq!(f.fetch(&file.url, &child).await.0, StatusCode::OK);
    let retry = reserve();
    assert!(f.owner.decline_return(&f.main, &old).is_err());
    assert!(f.owner.accept_return(&f.main, &old).is_err());
    let group = f.owner.accept_return(&f.main, &retry.notice).unwrap();
    retry.wait().await.unwrap();
    assert_eq!(group.active_id, a.id);
    assert_eq!(f.owner.pending(&f.main).unwrap(), group.documents);
    assert!(f.owner.snapshot(&child).unwrap().is_empty());
}

#[tokio::test]
async fn partial_or_changed_returns_cannot_replace_a_main_document_or_drop_a_child_reference() {
    let f = Fixture::new();
    let a = f.open();
    let b = second(&f);
    let (child, moved) = detach(&f, &[&a, &b]).await;
    let versions = || moved.documents.iter().map(pending).collect::<Vec<_>>();
    for (from, to) in [(&f.main, &child), (&child, &f.second), (&f.second, &f.main)] {
        assert!(
            f.owner
                .prepare_return(from, to, versions(), a.id.clone())
                .is_err()
        );
    }
    for invalid in [
        Vec::new(),
        vec![pending(&moved.documents[0])],
        vec![pending(&moved.documents[1]), pending(&moved.documents[1])],
        vec![pending(&moved.documents[0]), version(&b)],
    ] {
        assert!(
            f.owner
                .prepare_return(&child, &f.main, invalid, a.id.clone())
                .is_err()
        );
    }
    assert!(
        f.owner
            .prepare_return(&child, &f.main, versions(), "foreign".into())
            .is_err()
    );
    let moving = f
        .owner
        .prepare_return(&child, &f.main, versions(), a.id.clone())
        .unwrap();
    let live = f
        .owner
        .reopen_pending(&child, &pending(&moved.documents[1]), "child")
        .unwrap();
    assert!(f.owner.accept_return(&f.main, &moving.notice).is_err());
    assert!(moving.wait().await.is_err());
    assert_eq!(f.owner.pending(&child).unwrap(), moved.documents[..1]);
    assert_eq!(f.owner.snapshot(&child).unwrap(), [live]);
    assert!(f.owner.pending(&f.main).unwrap().is_empty());
}

#[tokio::test]
async fn a_late_sender_cannot_cancel_another_childs_return_or_overwrite_its_selection() {
    let f = Fixture::new();
    let a = f.open();
    let b = second(&f);
    let (first, one) = detach(&f, &[&a]).await;
    let (second, two) = detach(&f, &[&b]).await;
    let start = |lease: &Lease, docs: &DetachedGroup| {
        f.owner.prepare_return(
            lease,
            &f.main,
            docs.documents.iter().map(pending).collect(),
            docs.active_id.clone(),
        )
    };
    let stale = start(&first, &one).unwrap();
    let notice = stale.notice.clone();
    drop(stale);
    let waiting = start(&first, &one).unwrap();
    assert!(start(&second, &two).is_err());
    assert!(f.owner.accept_return(&f.main, &notice).is_err());
    let received = f.owner.accept_return(&f.main, &waiting.notice).unwrap();
    let later = start(&second, &two).unwrap();
    assert!(f.owner.accept_return(&f.main, &waiting.notice).is_err());
    // Consuming the earlier response drops its guard after the new one exists.
    waiting.wait().await.unwrap();
    let next = f.owner.accept_return(&f.main, &later.notice).unwrap();
    later.wait().await.unwrap();
    assert_eq!(
        f.owner.pending(&f.main).unwrap(),
        [received.documents[0].clone(), next.documents[0].clone()]
    );
}

#[tokio::test]
async fn replacing_the_main_window_cancels_the_old_notice_and_retains_the_source() {
    let f = Fixture::new();
    let a = f.open();
    let (child, moved) = detach(&f, &[&a]).await;
    let plan = f
        .owner
        .prepare_return(
            &child,
            &f.main,
            vec![pending(&moved.documents[0])],
            a.id.clone(),
        )
        .unwrap();
    f.owner.detach(&f.main);
    let main = f.owner.attach("main").unwrap();
    assert_ne!(main, f.main);
    assert!(f.owner.accept_return(&main, &plan.notice).is_err());
    assert!(plan.wait().await.is_err());
    assert_eq!(f.owner.pending(&child).unwrap(), moved.documents);
    let retry = f
        .owner
        .prepare_return(&child, &main, vec![pending(&moved.documents[0])], a.id)
        .unwrap();
    f.owner.suspend_for_vault();
    assert!(f.owner.accept_return(&main, &retry.notice).is_err());
    assert!(retry.wait().await.is_err());
    f.owner.resume_after_unlock();
    let status = f.owner.vault_status(&child.label).unwrap();
    if status.covered {
        f.owner.confirm_cover(&child.label, status.epoch).unwrap();
    }
    let main = f.owner.attach("main").unwrap();
    let fresh = f.owner.attach(&child.label).unwrap();
    let doc = f.owner.pending(&fresh).unwrap().pop().unwrap();
    let retry = f
        .owner
        .prepare_return(&fresh, &main, vec![pending(&doc)], doc.id.clone())
        .unwrap();
    let received = f.owner.accept_return(&main, &retry.notice).unwrap();
    retry.wait().await.unwrap();
    assert_eq!(received.active_id, doc.id);
    assert!(received.documents[0].generation > doc.generation);
    assert!(f.owner.pending(&fresh).unwrap().is_empty());
    assert!(f.owner.snapshot(&main).unwrap().is_empty());
    assert_eq!(f.owner.pending(&main).unwrap(), received.documents);
    f.owner
        .reopen_pending(&main, &pending(&received.documents[0]), "explicit")
        .unwrap();
}
