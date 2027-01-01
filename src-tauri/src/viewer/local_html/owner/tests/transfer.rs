use super::*;

fn version(doc: &Preview) -> Version {
    Version {
        id: doc.id.clone(),
        generation: doc.generation,
    }
}

#[test]
fn a_stale_or_duplicate_member_prevents_every_close() {
    let f = Fixture::new();
    let first = f.open();
    let other = second(&f);
    let stale = Version {
        id: other.id.clone(),
        generation: other.generation + 1,
    };
    for bad in [
        vec![],
        vec![version(&first), stale],
        vec![version(&first), version(&first)],
    ] {
        assert!(f.owner.close_group(&f.main, &bad).is_err());
        assert!(f.registry.lookup(&first.token).is_some());
        assert!(f.registry.lookup(&other.token).is_some());
    }
    let all = vec![version(&first), version(&other)];
    assert!(f.owner.close_group(&f.second, &all).is_err());
    assert_eq!(f.owner.snapshot(&f.main).unwrap().len(), 2);
    f.owner.close_group(&f.main, &all).unwrap();
    assert!(f.owner.snapshot(&f.main).unwrap().is_empty());
    assert!(f.registry.lookup(&first.token).is_none());
    assert!(f.registry.lookup(&other.token).is_none());
}

pub(super) fn second(f: &Fixture) -> Preview {
    let path = f._directory.path().join("two.htm");
    fs::write(&path, "<p>second</p>").unwrap();
    let issued = f
        .owner
        .grant(
            &f.main,
            Selection {
                path: path.to_str().unwrap(),
                ..f.selection()
            },
        )
        .unwrap();
    let result = f.owner.open(&f.main, &issued.grant_id, "request").unwrap();
    let Opened::Opened { preview } = result else {
        panic!("missing second document")
    };
    preview
}

#[tokio::test]
async fn group_detach_revokes_every_old_bearer_and_requires_a_fresh_open() {
    let f = Fixture::new();
    f.owner.apply_policy(1, true).unwrap();
    let first = f.open();
    let other = second(&f);
    let moving = f
        .owner
        .prepare_detach(
            &f.main,
            vec![version(&other), version(&first)],
            first.id.clone(),
        )
        .unwrap();
    assert!(f.owner.permits_detached_window(&moving.label));
    assert!(!f.owner.permits_detached_window("html-preview-foreign"));
    let target = f.owner.attach(&moving.label).unwrap();
    assert!(f.owner.receive_detach(&f.second).is_err());
    assert!(f.owner.snapshot(&target).unwrap().is_empty());
    assert_eq!(
        f.owner.snapshot(&f.main).unwrap(),
        [first.clone(), other.clone()]
    );
    let group = f.owner.receive_detach(&target).unwrap();
    moving.wait().await.unwrap();
    assert!(f.owner.receive_detach(&target).is_err());
    assert_eq!(group.active_id, first.id);
    assert_eq!(group.documents[0].id, other.id);
    assert_eq!(group.documents[1].id, first.id);
    assert_eq!(f.owner.pending(&target).unwrap(), group.documents);
    let wire = serde_json::to_string(&group).unwrap();
    for secret in [
        "token",
        "url",
        "allowScripts",
        "allowNetwork",
        &first.token,
        &other.token,
    ] {
        assert!(!wire.contains(secret));
    }
    for doc in [&first, &other] {
        assert!(f.registry.lookup(&doc.token).is_none());
        assert_eq!(f.fetch(&doc.url, &f.main).await.0, StatusCode::FORBIDDEN);
    }
    assert!(f.owner.snapshot(&target).unwrap().is_empty());
    assert!(f.owner.snapshot(&f.main).unwrap().is_empty());
    let pending = &group.documents[1];
    let selected = Version {
        id: pending.id.clone(),
        generation: pending.generation,
    };
    assert!(
        f.owner
            .reload(&target, &selected.id, selected.generation)
            .is_err()
    );
    assert!(
        f.owner
            .reopen_pending(&f.main, &selected, "request")
            .is_err()
    );
    assert!(
        f.owner
            .reopen_pending(&target, &version(&first), "request")
            .is_err()
    );
    let active = f
        .owner
        .reopen_pending(&target, &selected, "request")
        .unwrap();
    assert_eq!(active.id, first.id);
    assert!(active.generation > selected.generation && active.allow_scripts);
    assert_ne!(active.token, first.token);
    assert_eq!(f.fetch(&active.url, &f.main).await.0, StatusCode::FORBIDDEN);
    assert_eq!(f.fetch(&active.url, &target).await.0, StatusCode::OK);
    assert_eq!(f.owner.snapshot(&target).unwrap(), [active]);
    assert_eq!(f.owner.pending(&target).unwrap().len(), 1);
}

#[tokio::test]
async fn a_new_workspace_grant_can_resume_only_the_detached_owner_after_confirmation() {
    let f = Fixture::new();
    let doc = f.open();
    let moving = f
        .owner
        .prepare_detach(&f.main, vec![version(&doc)], doc.id.clone())
        .unwrap();
    let target = f.owner.attach(&moving.label).unwrap();
    let group = f.owner.receive_detach(&target).unwrap();
    moving.wait().await.unwrap();
    let id = f.grant(&f.main);
    let elsewhere = f.owner.open(&f.main, &id, "request").unwrap();
    assert_eq!(
        elsewhere,
        Opened::Elsewhere {
            document_id: doc.id.clone(),
            owner: target.label.clone()
        }
    );
    let pending = f.owner.begin_focus(&f.main, &id, "request").unwrap();
    assert!(
        f.owner
            .accept_focus(&target, &pending.notice, || false)
            .is_err()
    );
    assert!(pending.wait().await.is_err());
    assert_eq!(f.owner.pending(&target).unwrap(), group.documents);
    assert!(f.owner.snapshot(&target).unwrap().is_empty());
    let new_id = f.grant(&f.main);
    f.owner.open(&f.main, &new_id, "request").unwrap();
    let pending = f.owner.begin_focus(&f.main, &new_id, "request").unwrap();
    let active = f
        .owner
        .accept_focus(&target, &pending.notice, || true)
        .unwrap();
    assert_eq!(pending.wait().await.unwrap(), version(&active));
    assert_eq!(active.id, doc.id);
    assert!(active.generation > group.documents[0].generation);
    assert!(f.owner.snapshot(&f.main).unwrap().is_empty());
    assert_eq!(f.owner.snapshot(&target).unwrap(), [active]);
    assert!(f.owner.pending(&target).unwrap().is_empty());
    assert_eq!(f.owner.detach(&target), 1);
    assert!(!f.owner.permits_detached_window(&target.label));
    assert_ne!(f.open().id, doc.id);
}

#[tokio::test]
async fn a_late_or_partial_transfer_never_removes_the_first_document() {
    let f = Fixture::new();
    let doc = f.open();
    let other = second(&f);
    let start = || {
        f.owner.prepare_detach(
            &f.main,
            vec![version(&doc), version(&other)],
            doc.id.clone(),
        )
    };
    for invalid in [
        vec![],
        vec![version(&doc), version(&doc)],
        vec![version(&other)],
    ] {
        assert!(
            f.owner
                .prepare_detach(&f.main, invalid, doc.id.clone())
                .is_err()
        );
    }
    let earlier = start().unwrap();
    assert!(start().is_err());
    let abandoned = earlier.label.clone();
    drop(earlier);
    assert!(!f.owner.permits_detached_window(&abandoned));
    let moving = start().unwrap();
    let target = f.owner.attach(&moving.label).unwrap();
    let changed = f
        .owner
        .reload(&f.main, &other.id, other.generation)
        .unwrap();
    assert!(f.owner.receive_detach(&target).is_err());
    assert!(moving.wait().await.is_err());
    assert!(f.owner.snapshot(&target).unwrap().is_empty());
    assert!(f.owner.pending(&target).unwrap().is_empty());
    assert_eq!(f.owner.snapshot(&f.main).unwrap(), [doc, changed]);
}
