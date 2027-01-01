mod common;
use common::Memory;
use std::{
    fs,
    sync::{Arc, atomic::Ordering},
};
use taomni_storage::*;
use uuid::Uuid;

#[tokio::test]
async fn isolate_scopes_reconcile_lost_responses_and_refuse_collisions() {
    let remote = Arc::new(Memory::default());
    let root = tempfile::tempdir().unwrap();
    let a = remote.bind(Uuid::new_v4(), root.path()).await;
    let b = remote.bind(Uuid::new_v4(), root.path()).await;
    let ctx = Context::default();
    let path = root.path().join("source");
    fs::write(&path, [0, 1, 255]).unwrap();
    let upload = Upload {
        path: &path,
        fingerprint: Fingerprint::of_bytes(&[0, 1, 255]),
        operation: Uuid::new_v4(),
    };
    assert_eq!(
        a.read_only().append("x", &upload, &ctx).await,
        Err(Error::Permission)
    );
    for key in ["", "..", "a/b", "a\\b", "/abs", "a\0b"] {
        assert_eq!(a.append(key, &upload, &ctx).await, Err(Error::Invalid));
    }
    remote.lose_ack.store(true, Ordering::SeqCst);
    a.append("x", &upload, &ctx).await.unwrap();
    a.append("x", &upload, &ctx).await.unwrap();
    assert_eq!(remote.files.lock().unwrap().len(), 1);
    assert!(b.list("", &ctx).await.unwrap().is_empty());
    let (copy, hash) = a.read("x", 3, &ctx).await.unwrap();
    assert_eq!(hash, upload.fingerprint);
    assert_eq!(fs::read(copy).unwrap(), vec![0, 1, 255]);
    let mut other = remote.files.lock().unwrap()[0].clone();
    remote.files.lock().unwrap().push(other.clone());
    a.reconcile("x", hash, &ctx).await.unwrap();
    other.1[0] = 4;
    remote.files.lock().unwrap().push(other);
    assert_eq!(a.reconcile("x", hash, &ctx).await, Err(Error::Ambiguous));
    assert!(!a.capabilities(100).native_history());
}

#[tokio::test]
async fn bounded_enumeration_and_cancellation() {
    let remote = Arc::new(Memory::default());
    let root = tempfile::tempdir().unwrap();
    let store = remote.bind(Uuid::new_v4(), root.path()).await;
    let ctx = Context::default();
    remote.loop_cursor.store(true, Ordering::SeqCst);
    assert_eq!(store.list("", &ctx).await, Err(Error::Integrity));
    ctx.cancel.cancel();
    assert_eq!(store.list("", &ctx).await, Err(Error::Cancelled));
}

#[tokio::test]
async fn never_downgrade_atomic_requests_and_drop_io_at_the_deadline() {
    let remote = Arc::new(Memory::default());
    let root = tempfile::tempdir().unwrap();
    let store = remote.bind(Uuid::new_v4(), root.path()).await;
    let mut ctx = Context::default();
    ctx.guard = WriteGuard::RequireAtomic;
    let upload = Upload {
        path: root.path(),
        operation: Uuid::new_v4(),
        fingerprint: Fingerprint::of_bytes(b""),
    };
    assert_eq!(
        store.append("x", &upload, &ctx).await,
        Err(Error::Unsupported)
    );
    assert!(remote.files.lock().unwrap().is_empty());
    let ctx = ctx.with_deadline(tokio::time::Instant::now() + std::time::Duration::from_millis(5));
    assert_eq!(
        ctx.run(std::future::pending::<()>()).await,
        Err(Error::Timeout)
    );
    assert_eq!(store.list("", &ctx).await, Err(Error::Timeout));
    ctx.cancel.cancel();
    assert_eq!(ctx.check(), Err(Error::Cancelled));
}

#[tokio::test]
async fn managed_publication_checks_the_session_after_staging_before_any_upload() {
    struct Deny(Uuid);
    #[async_trait::async_trait]
    impl AppendGuard for Deny {
        async fn authorize(&self, namespace: Uuid, _: &Context) -> Result<()> {
            assert_eq!(namespace, self.0);
            Err(Error::VaultLocked)
        }
    }
    let remote = Arc::new(Memory::default());
    let dir = tempfile::tempdir().unwrap();
    let id = Uuid::new_v4();
    let store = remote
        .bind(id, dir.path())
        .await
        .guarded(Arc::new(Deny(id)));
    let path = dir.path().join("queued");
    fs::write(&path, b"staged").unwrap();
    let upload = Upload {
        path: &path,
        operation: Uuid::new_v4(),
        fingerprint: Fingerprint::of_bytes(b"staged"),
    };
    assert_eq!(
        store.append("x", &upload, &Context::default()).await,
        Err(Error::VaultLocked)
    );
    assert!(remote.files.lock().unwrap().is_empty());
    assert_eq!(fs::read(path).unwrap(), b"staged");
}
