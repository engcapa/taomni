mod common;
use common::Memory;
use std::{fs, sync::Arc};
use taomni_storage::*;
use uuid::Uuid;

fn edit(version: &Version, change: Change) -> Mutation {
    Mutation {
        operation: Uuid::new_v4(),
        object: version.object_id,
        parents: vec![version.id],
        path: version.path.clone(),
        change,
    }
}

#[tokio::test]
async fn independent_clients_rebuild_restore_and_preserve_all_versions() {
    let ctx = Context::default();
    for mode in [Protection::Encrypted, Protection::Original] {
        let remote = Arc::new(Memory::default());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source");
        let key = SpaceKey::generate().unwrap();
        let code = key.recovery_code();
        let id = key.namespace();
        let a = remote.bind(id, &dir.path().join("a")).await;
        let b = remote.bind(id, &dir.path().join("b")).await;
        let c = remote.bind(id, &dir.path().join("c")).await;
        let writer = Uuid::new_v4();
        let a = VersionedStore::create(a, key, mode, writer, &ctx)
            .await
            .unwrap();
        let first = b"first private text";
        fs::write(&path, first).unwrap();
        let change = Mutation::create("项目/预算.pdf".into());
        let object = change.object;
        let staged = a
            .stage(&a.catalog(&ctx).await.unwrap(), change, Some(&path), &ctx)
            .await
            .unwrap();
        fs::write(&path, vec![4; 1024 * 1024 + 13]).unwrap();
        let stopped = Context::default();
        stopped.cancel.cancel();
        assert!(matches!(
            a.publish(staged.id, &stopped).await,
            Err(Error::Cancelled)
        ));
        assert_eq!(a.pending().unwrap().len(), 1);
        let a = VersionedStore::open(
            remote.bind(id, &dir.path().join("a")).await,
            SpaceKey::parse(&code).unwrap(),
            writer,
            &ctx,
        )
        .await
        .unwrap();
        let one = a.publish(staged.id, &ctx).await.unwrap();
        assert!(a.pending().unwrap().is_empty());
        {
            let files = remote.files.lock().unwrap();
            let visible = files.iter().any(|(name, _)| name.contains("预算.pdf"));
            let clear = files
                .iter()
                .any(|(_, b)| b.windows(first.len()).any(|x| x == first));
            assert_eq!(
                (visible, clear),
                (mode == Protection::Original, mode == Protection::Original)
            );
        }
        let b = VersionedStore::open(b, SpaceKey::parse(&code).unwrap(), Uuid::new_v4(), &ctx)
            .await
            .unwrap();
        let second = b
            .stage(
                &b.catalog(&ctx).await.unwrap(),
                edit(&one, Change::Save),
                Some(&path),
                &ctx,
            )
            .await
            .unwrap();
        b.publish(second.id, &ctx).await.unwrap();
        let cat = a.catalog(&ctx).await.unwrap();
        assert_eq!(cat.current(object).unwrap().id, second.id);
        assert!(matches!(
            a.stage(&cat, edit(&one, Change::Save), Some(&path), &ctx)
                .await,
            Err(Error::Stale)
        ));
        let mut rename = edit(&second, Change::Move);
        rename.path = "已归档/预算.pdf".into();
        let third = a.stage(&cat, rename, None, &ctx).await.unwrap();
        a.publish(third.id, &ctx).await.unwrap();
        let fourth = b
            .stage(
                &b.catalog(&ctx).await.unwrap(),
                edit(&third, Change::Restore { from: one.id }),
                None,
                &ctx,
            )
            .await
            .unwrap();
        b.publish(fourth.id, &ctx).await.unwrap();
        let c = VersionedStore::open(c, SpaceKey::parse(&code).unwrap(), Uuid::new_v4(), &ctx)
            .await
            .unwrap();
        let cat = c.catalog(&ctx).await.unwrap();
        assert_eq!(cat.lookup("已归档/预算.pdf").unwrap(), object);
        assert_eq!(cat.history(object, 0, 2).len(), 2);
        assert_eq!(cat.history(object, 2, 2)[1].id, one.id);
        assert_eq!(cat.current(object).unwrap().parents, vec![third.id]);
        let saved = dir.path().join("saved");
        c.export(cat.current(object).unwrap(), &saved, &ctx)
            .await
            .unwrap();
        assert_eq!(fs::read(&saved).unwrap(), first);
        assert_eq!(
            c.export(&second, &saved, &ctx).await,
            Err(Error::NameConflict)
        );
        let old = dir.path().join("old");
        c.export(&second, &old, &ctx).await.unwrap();
        assert_eq!(fs::read(old).unwrap(), fs::read(&path).unwrap());
        let deleted = c
            .stage(&cat, edit(&fourth, Change::Remove), None, &ctx)
            .await
            .unwrap();
        c.publish(deleted.id, &ctx).await.unwrap();
        let after = a.catalog(&ctx).await.unwrap();
        assert!(matches!(after.current(object), Err(Error::Missing)));
        assert_eq!(after.history(object, 0, 20).len(), 5);
    }
}

#[tokio::test]
async fn corruption_missing_history_and_read_only_grants_fail_closed() {
    let remote = Arc::new(Memory::default());
    let root = tempfile::tempdir().unwrap();
    let key = SpaceKey::generate().unwrap();
    let code = key.recovery_code();
    let objects = remote.bind(key.namespace(), root.path()).await;
    let ctx = Context::default();
    let space = VersionedStore::create(
        objects.clone(),
        key,
        Protection::Encrypted,
        Uuid::new_v4(),
        &ctx,
    )
    .await
    .unwrap();
    let readonly = VersionedStore::open(
        objects.read_only(),
        SpaceKey::parse(&code).unwrap(),
        Uuid::new_v4(),
        &ctx,
    )
    .await
    .unwrap();
    let empty = root.path().join("empty");
    fs::write(&empty, []).unwrap();
    let request = Mutation::create("empty".into());
    assert!(matches!(
        readonly
            .stage(&Catalog::default(), request.clone(), Some(&empty), &ctx)
            .await,
        Err(Error::Permission)
    ));
    let ver = space
        .stage(&Catalog::default(), request, Some(&empty), &ctx)
        .await
        .unwrap();
    space.publish(ver.id, &ctx).await.unwrap();
    let out = root.path().join("output");
    space.export(&ver, &out, &ctx).await.unwrap();
    assert_eq!(fs::metadata(&out).unwrap().len(), 0);
    fs::remove_file(&out).unwrap();
    remote.files.lock().unwrap()[1].1[32] ^= 1;
    assert_eq!(space.export(&ver, &out, &ctx).await, Err(Error::Integrity));
    assert!(!out.exists());
    space.catalog(&ctx).await.unwrap();
    remote.files.lock().unwrap().pop();
    assert!(matches!(space.catalog(&ctx).await, Err(Error::Incomplete)));
    for path in [
        "/file", "..", "C:\\path", "a//b", "a/./b", "a/../b", "a/ b", "x\0",
    ] {
        assert!(normalize_path(path).is_err())
    }
}

#[tokio::test]
async fn acknowledged_version_is_remembered_before_first_refresh_even_after_restart() {
    let remote = Arc::new(Memory::default());
    let home = tempfile::tempdir().unwrap();
    let key = SpaceKey::generate().unwrap();
    let code = key.recovery_code();
    let id = key.namespace();
    let writer = Uuid::new_v4();
    let ctx = Context::default();
    let space = VersionedStore::create(
        remote.bind(id, home.path()).await,
        key,
        Protection::Encrypted,
        writer,
        &ctx,
    )
    .await
    .unwrap();
    let input = home.path().join("input");
    fs::write(&input, b"the only copy").unwrap();
    let change = Mutation::create("report".into());
    let version = space
        .stage(&Catalog::default(), change, Some(&input), &ctx)
        .await
        .unwrap();
    space.publish(version.id, &ctx).await.unwrap();
    drop(space);

    // A subsequent listing temporarily omits the just-verified revision.
    let revision = remote.files.lock().unwrap().pop().unwrap();
    assert!(revision.0.contains("-rev-"));
    let restarted = VersionedStore::open(
        remote.bind(id, home.path()).await,
        SpaceKey::parse(&code).unwrap(),
        writer,
        &ctx,
    )
    .await
    .unwrap();
    assert!(matches!(
        restarted.catalog(&ctx).await,
        Err(Error::Incomplete)
    ));
    remote.files.lock().unwrap().push(revision);
    let catalog = restarted.catalog(&ctx).await.unwrap();
    assert_eq!(catalog.heads(version.object_id), [version.id]);
}

#[tokio::test]
async fn simultaneous_commits_form_two_heads_until_explicit_resolution() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("source");
    let ctx = Context::default();
    let key = SpaceKey::generate().unwrap();
    let id = key.namespace();
    let code = key.recovery_code();
    let left = Arc::new(Memory::default());
    let right = Arc::new(Memory::default());
    let a = VersionedStore::create(
        left.bind(id, &root.path().join("a")).await,
        key,
        Protection::Encrypted,
        Uuid::new_v4(),
        &ctx,
    )
    .await
    .unwrap();
    fs::write(&path, b"common ancestor").unwrap();
    let first = a
        .stage(
            &Catalog::default(),
            Mutation::create("a".into()),
            Some(&path),
            &ctx,
        )
        .await
        .unwrap();
    a.publish(first.id, &ctx).await.unwrap();
    // Simulate two Drive views that have not yet seen each other's commits.
    *right.files.lock().unwrap() = left.files.lock().unwrap().clone();
    let start = right.files.lock().unwrap().len();
    let b = VersionedStore::open(
        right.bind(id, &root.path().join("b")).await,
        SpaceKey::parse(&code).unwrap(),
        Uuid::new_v4(),
        &ctx,
    )
    .await
    .unwrap();
    let mut branches = Vec::new();
    for (client, content) in [(&a, "A"), (&b, "B")] {
        fs::write(&path, content).unwrap();
        let next = client
            .stage(
                &client.catalog(&ctx).await.unwrap(),
                edit(&first, Change::Save),
                Some(&path),
                &ctx,
            )
            .await
            .unwrap();
        client.publish(next.id, &ctx).await.unwrap();
        branches.push(next.id);
    }
    left.files
        .lock()
        .unwrap()
        .extend(right.files.lock().unwrap()[start..].iter().rev().cloned());
    let catalog = a.catalog(&ctx).await.unwrap();
    assert!(matches!(
        catalog.current(first.object_id),
        Err(Error::Conflict)
    ));
    let mut resolve = edit(&first, Change::Resolve { from: branches[1] });
    resolve.parents = branches;
    let resolution = a.stage(&catalog, resolve, None, &ctx).await.unwrap();
    a.publish(resolution.id, &ctx).await.unwrap();
    let merged = a.catalog(&ctx).await.unwrap();
    assert_eq!(merged.history(first.object_id, 0, 10).len(), 4);
    assert_eq!(merged.heads(first.object_id), [resolution.id]);
}

#[tokio::test]
async fn reject_reused_operations_and_missing_payloads_during_fresh_rebuild() {
    let remote = Arc::new(Memory::default());
    let root = tempfile::tempdir().unwrap();
    let key = SpaceKey::generate().unwrap();
    let id = key.namespace();
    let code = key.recovery_code();
    let ctx = Context::default();
    let space = VersionedStore::create(
        remote.bind(id, root.path()).await,
        key,
        Protection::Encrypted,
        Uuid::new_v4(),
        &ctx,
    )
    .await
    .unwrap();
    let source = root.path().join("input");
    fs::write(&source, b"content").unwrap();
    let mut req = Mutation::create("Reports/Readme".into());
    let v = space
        .stage(&Catalog::default(), req.clone(), Some(&source), &ctx)
        .await
        .unwrap();
    space.publish(v.id, &ctx).await.unwrap();
    let base = space.catalog(&ctx).await.unwrap();
    assert_eq!(base.operation(v.id).unwrap().object_id, v.object_id);
    req.object = Uuid::new_v4();
    req.path = "other".into();
    assert!(matches!(
        space.stage(&base, req.clone(), Some(&source), &ctx).await,
        Err(Error::Stale)
    ));
    req.operation = Uuid::new_v4();
    req.path = "reports/README".into();
    assert!(matches!(
        space.stage(&base, req, Some(&source), &ctx).await,
        Err(Error::NameConflict)
    ));
    let missing = remote.files.lock().unwrap().remove(1);
    let other = VersionedStore::open(
        remote.bind(id, &root.path().join("new")).await,
        SpaceKey::parse(&code).unwrap(),
        Uuid::new_v4(),
        &ctx,
    )
    .await
    .unwrap();
    assert!(matches!(other.catalog(&ctx).await, Err(Error::Incomplete)));
    remote.files.lock().unwrap().push(missing);
    assert_eq!(
        other.catalog(&ctx).await.unwrap().heads(v.object_id),
        vec![v.id]
    );
}

#[tokio::test]
async fn account_changes_never_redirect_drafts_to_another_drive() {
    let remote = Arc::new(Memory::default());
    let root = tempfile::tempdir().unwrap();
    let key = SpaceKey::generate().unwrap();
    let code = key.recovery_code();
    let id = key.namespace();
    let writer = Uuid::new_v4();
    let ctx = Context::default();
    let a = VersionedStore::create(
        remote.bind(id, root.path()).await,
        key,
        Protection::Encrypted,
        writer,
        &ctx,
    )
    .await
    .unwrap();
    let input = root.path().join("input");
    fs::write(&input, b"irreplaceable draft").unwrap();
    let version = a
        .stage(
            &Catalog::default(),
            Mutation::create("draft".into()),
            Some(&input),
            &ctx,
        )
        .await
        .unwrap();
    drop(a);
    fs::remove_file(&input).unwrap();
    let detached = VersionedStore::from_binding(
        ObjectStore::local_drafts(id, root.path()).await.unwrap(),
        SpaceKey::parse(&code).unwrap(),
        Protection::Encrypted,
        writer,
    )
    .unwrap();
    assert_eq!(detached.pending().unwrap()[0].id, version.id);
    assert!(matches!(
        detached.publish(version.id, &ctx).await,
        Err(Error::Authorization)
    ));
    let copy = root.path().join("recovered");
    detached
        .export_pending(version.id, &copy, &ctx)
        .await
        .unwrap();
    assert_eq!(fs::read(copy).unwrap(), b"irreplaceable draft");
    detached.discard(version.id).unwrap();
    assert!(detached.pending().unwrap().is_empty());
    assert_eq!(remote.files.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn editor_preserves_exact_text_history_and_refuses_stale_writers_and_binary() {
    for mode in [Protection::Encrypted, Protection::Original] {
        let ctx = Context::default();
        let remote = Arc::new(Memory::default());
        let dir = tempfile::tempdir().unwrap();
        let key = SpaceKey::generate().unwrap();
        let objects = remote.bind(key.namespace(), dir.path()).await;
        let a = VersionedStore::create(objects, key, mode, Uuid::new_v4(), &ctx)
            .await
            .unwrap();
        let catalog = a.catalog(&ctx).await.unwrap();
        let request = Mutation::create("文档.md".into());
        assert!(matches!(
            a.stage_text(&catalog, request.clone(), "\0bin", &ctx).await,
            Err(Error::Invalid)
        ));
        let first = "\u{feff}one\r\n中文\n";
        let v = a.stage_text(&catalog, request, first, &ctx).await.unwrap();
        let v = a.publish(v.id, &ctx).await.unwrap();
        let old = a.catalog(&ctx).await.unwrap();
        let second = a
            .stage_text(&old, edit(&v, Change::Save), "two", &ctx)
            .await
            .unwrap();
        let second = a.publish(second.id, &ctx).await.unwrap();
        let current = a.catalog(&ctx).await.unwrap();
        assert!(matches!(
            a.stage_text(&current, edit(&v, Change::Save), "late", &ctx)
                .await,
            Err(Error::Stale)
        ));
        assert_eq!(a.read_text(&v, &ctx).await.unwrap(), first);
        assert_eq!(a.read_text(&second, &ctx).await.unwrap(), "two");
        assert_eq!(current.history(v.object_id, 0, 5).len(), 2);
        assert!(a.pending().unwrap().is_empty());
    }
}
