mod common;
use common::Memory;
use std::{fs, sync::Arc};
use taomni_storage::*;
use uuid::Uuid;

fn edit(v: &Version) -> Mutation {
    Mutation {
        operation: Uuid::new_v4(),
        object: v.object_id,
        parents: vec![v.id],
        path: v.path.clone(),
        change: Change::Save,
    }
}

#[tokio::test]
async fn multiple_disconnected_saves_reopen_and_resume_in_causal_order() -> Result<()> {
    for mode in [Protection::Encrypted, Protection::Original] {
        let ctx = Context::default();
        let drive = Arc::new(Memory::default());
        let dir = tempfile::tempdir()?;
        let key = SpaceKey::generate()?;
        let id = key.namespace();
        let writer = Uuid::new_v4();
        let code = key.recovery_code();
        let online =
            VersionedStore::create(drive.bind(id, dir.path()).await, key, mode, writer, &ctx)
                .await?;
        let first = online
            .stage_text(
                &online.catalog(&ctx).await?,
                Mutation::create("private.txt".into()),
                "sensitive original",
                &ctx,
            )
            .await?;
        online.publish(first.id, &ctx).await?;
        drop(online);
        let disconnected = || async {
            VersionedStore::from_binding(
                ObjectStore::local_drafts(id, dir.path()).await.unwrap(),
                SpaceKey::parse(&code).unwrap(),
                mode,
                writer,
            )
            .unwrap()
        };
        let local = disconnected().await;
        assert_eq!(local.local_text(&first, &ctx).await?, "sensitive original");
        let second = local
            .stage_text(&local.cached_catalog()?, edit(&first), "offline edit", &ctx)
            .await?;
        local.permit_retry(second.id)?;
        drop(local);
        let reopened = disconnected().await;
        let view = reopened.editing_catalog(reopened.cached_catalog()?)?;
        assert_eq!(view.current(first.object_id)?.id, second.id);
        assert_eq!(reopened.local_text(&second, &ctx).await?, "offline edit");
        let last = reopened
            .stage_text(&view, edit(&second), "offline edit 2", &ctx)
            .await?;
        reopened.permit_retry(last.id)?;
        assert_eq!(reopened.discard(second.id), Err(Error::Dependent));
        reopened.pause(second.id)?;
        assert!(reopened.ordered_pending()?.is_empty());
        reopened.permit_retry(second.id)?;
        let online = VersionedStore::open(
            drive.bind(id, dir.path()).await,
            SpaceKey::parse(&code)?,
            writer,
            &ctx,
        )
        .await?;
        let pending = online.ordered_pending()?;
        assert_eq!(
            pending.iter().map(|v| v.id).collect::<Vec<_>>(),
            [second.id, last.id]
        );
        for draft in pending {
            online.publish(draft.id, &ctx).await?;
        }
        assert!(online.pending()?.is_empty());
        let peer = VersionedStore::open(
            drive.bind(id, &dir.path().join("peer")).await,
            SpaceKey::parse(&code)?,
            Uuid::new_v4(),
            &ctx,
        )
        .await?;
        let cloud = peer.catalog(&ctx).await?;
        assert_eq!(cloud.history(first.object_id, 0, 50).len(), 3);
        assert_eq!(
            peer.read_text(cloud.current(first.object_id)?, &ctx)
                .await?,
            "offline edit 2"
        );
        let folder = dir.path().join(id.simple().to_string());
        let path = folder.join(format!("{}.text", last.id));
        assert!(!String::from_utf8_lossy(&fs::read(&path)?).contains("offline edit"));
        fs::write(path, b"bad")?;
        assert!(reopened.local_text(&last, &ctx).await.is_err());
        let index = folder.join("offline-index");
        assert!(!String::from_utf8_lossy(&fs::read(&index)?).contains("private.txt"));
        fs::write(index, b"tampered")?;
        assert!(reopened.cached_catalog().is_err());
        online.catalog(&ctx).await?;
        assert_eq!(
            reopened.cached_catalog()?.current(first.object_id)?.id,
            last.id
        );
    }
    Ok(())
}

#[tokio::test]
async fn binary_links_track_each_writer_without_overwriting_conflicts() -> Result<()> {
    for mode in [Protection::Encrypted, Protection::Original] {
        let ctx = Context::default();
        let drive = Arc::new(Memory::default());
        let dir = tempfile::tempdir()?;
        let key = SpaceKey::generate()?;
        let id = key.namespace();
        let code = key.recovery_code();
        let writer = Uuid::new_v4();
        let a = VersionedStore::create(drive.bind(id, dir.path()).await, key, mode, writer, &ctx)
            .await?;
        let b = VersionedStore::open(
            drive.bind(id, &dir.path().join("client-b")).await,
            SpaceKey::parse(&code)?,
            Uuid::new_v4(),
            &ctx,
        )
        .await?;
        let source = dir.path().join("private-a-file");
        let target = dir.path().join("private-b-file");
        fs::write(&source, [0, 1, 2])?;
        let staged = a
            .stage(
                &a.catalog(&ctx).await?,
                Mutation::create("data.bin".into()),
                Some(&source),
                &ctx,
            )
            .await?;
        let first = a.publish(staged.id, &ctx).await?;
        let obj = first.object_id;
        a.link(&first, &source, &ctx).await?;
        fs::write(&target, [9])?;
        assert_eq!(b.link(&first, &target, &ctx).await, Err(Error::Diverged));
        fs::remove_file(&target)?;
        b.export(b.catalog(&ctx).await?.current(obj)?, &target, &ctx)
            .await?;
        b.link(&first, &target, &ctx).await?;
        let metadata = dir
            .path()
            .join(id.simple().to_string())
            .join(format!("{obj}.link"));
        assert!(!String::from_utf8_lossy(&fs::read(metadata)?).contains("private-a-file"));
        drop(a);
        let a = VersionedStore::from_binding(
            drive.bind(id, dir.path()).await,
            SpaceKey::parse(&code)?,
            mode,
            writer,
        )?;
        fs::write(&source, [0, 4, 5])?;
        let LinkChange::Queued(op) = a
            .sync_link(&a.cached_catalog()?, &a.links()?[0], &ctx)
            .await?
        else {
            panic!("link did not enqueue changed content");
        };
        assert!(a.retry_permitted(op)?);
        assert_eq!(a.discard(op), Err(Error::Diverged));
        fs::write(&source, [0, 6, 7])?;
        a.publish(op, &ctx).await?;
        assert_eq!(a.links()?[0].version, op);
        let LinkChange::Queued(next) = a
            .sync_link(&a.catalog(&ctx).await?, &a.links()?[0], &ctx)
            .await?
        else {
            panic!("second save must survive acknowledgment");
        };
        a.publish(next, &ctx).await?;
        let latest = b.catalog(&ctx).await?;
        let cancelled = Context::default();
        cancelled.cancel.cancel();
        assert_eq!(
            b.sync_link(&latest, &b.links()?[0], &cancelled).await,
            Err(Error::Cancelled)
        );
        assert_eq!(fs::read(&target)?, [0, 1, 2]);
        assert_eq!(
            b.sync_link(&latest, &b.links()?[0], &ctx).await?,
            LinkChange::Downloaded
        );
        assert_eq!(fs::read(&target)?, [0, 6, 7]);
        fs::write(&source, [0, 8])?;
        fs::write(&target, [0, 9])?;
        let LinkChange::Queued(op) = b.sync_link(&latest, &b.links()?[0], &ctx).await? else {
            panic!("expected reverse upload");
        };
        b.publish(op, &ctx).await?;
        let cloud = a.catalog(&ctx).await?;
        assert_eq!(
            a.sync_link(&cloud, &a.links()?[0], &ctx).await,
            Err(Error::Diverged)
        );
        assert_eq!(fs::read(&source)?, [0, 8]);
        assert_eq!(fs::read(&target)?, [0, 9]);
        fs::remove_file(&source)?;
        assert_eq!(
            a.sync_link(&cloud, &a.links()?[0], &ctx).await,
            Err(Error::LinkMissing)
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&target, &source)?;
            assert_eq!(
                a.sync_link(&cloud, &a.links()?[0], &ctx).await,
                Err(Error::Permission)
            );
        }
        a.unlink(obj)?;
        assert!(a.links()?.is_empty());
        assert_eq!(fs::read(&target)?, [0, 9]);
    }
    Ok(())
}

#[tokio::test]
async fn an_unpublished_import_does_not_leave_a_hidden_link_after_discard() -> Result<()> {
    let ctx = Context::default();
    let drive = Arc::new(Memory::default());
    let dir = tempfile::tempdir()?;
    let key = SpaceKey::generate()?;
    let store = VersionedStore::create(
        drive.bind(key.namespace(), dir.path()).await,
        key,
        Protection::Encrypted,
        Uuid::new_v4(),
        &ctx,
    )
    .await?;
    store.catalog(&ctx).await?;
    let original = dir.path().join("local.bin");
    fs::write(&original, [1, 2, 3])?;
    for unlink_first in [false, true] {
        let pending = store
            .stage(
                &store.cached_catalog()?,
                Mutation::create("example.bin".into()),
                Some(&original),
                &ctx,
            )
            .await?;
        store.permit_retry(pending.id)?;
        store.link(&pending, &original, &ctx).await?;
        assert!(store.retry_permitted(pending.id)?);
        if unlink_first {
            store.unlink(pending.object_id)?;
            assert!(!store.retry_permitted(pending.id)?);
        }
        store.discard(pending.id)?;
        assert!(store.links()?.is_empty());
        assert!(store.pending()?.is_empty());
        assert_eq!(fs::read(&original)?, [1, 2, 3]);
    }
    Ok(())
}
