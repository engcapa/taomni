use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Session {
    token: &'static str,
    owner: &'static str,
    source: LocalSource,
    cancelled: AtomicUsize,
    registry: Weak<Registry<Self>>,
}

impl LiveSession for Session {
    fn token(&self) -> &str {
        self.token
    }
    fn owner_window(&self) -> &str {
        self.owner
    }
    fn profile_generation(&self) -> &str {
        "generation"
    }
}

impl ManagedSession for Session {
    fn document_generation(&self) -> u64 {
        0
    }

    fn source(&self) -> LocalSource {
        self.source
    }

    fn cancel(&self) {
        let registry = self.registry.upgrade().unwrap();
        assert!(
            registry.index.try_lock().is_ok(),
            "index lock held during cancellation"
        );
        assert!(registry.lookup(self.token).is_none());
        self.cancelled.fetch_add(1, Ordering::SeqCst);
    }
}

fn install(
    scope: &Scope<Session>,
    token: &'static str,
    owner: &'static str,
    source: LocalSource,
) -> Arc<Session> {
    let mut profile = scope.active().unwrap();
    let session = Arc::new(Session {
        token,
        owner,
        source,
        cancelled: AtomicUsize::default(),
        registry: Arc::downgrade(&profile.registry),
    });
    assert!(profile.install(token, session.clone()).is_none());
    session
}

#[test]
fn equal_document_owners_in_distinct_profiles_revoke_independently() {
    let registry = Arc::new(Registry::default());
    let a = registry.scope();
    let b = registry.scope();
    let first = install(&a, "one", "main", LocalSource::Local);
    let mail = install(&a, "two", "main", LocalSource::MailAttachment);
    let other = install(&b, "three", "main", LocalSource::MailAttachment);

    a.revoke_source(LocalSource::MailAttachment);
    assert_eq!(mail.cancelled.load(Ordering::SeqCst), 1);
    assert!(Arc::ptr_eq(&registry.lookup("one").unwrap(), &first));
    assert!(Arc::ptr_eq(&registry.lookup("three").unwrap(), &other));
    assert_eq!(a.close_window("other"), 0);
    assert_eq!(a.close_window("main"), 1);
    assert_eq!(first.cancelled.load(Ordering::SeqCst), 1);
    assert_eq!(a.invalidate_all(), 0);
    assert_eq!(other.cancelled.load(Ordering::SeqCst), 0);
    drop(b);
    assert_eq!(other.cancelled.load(Ordering::SeqCst), 1);
    assert!(registry.lookup("three").is_none());
}

#[test]
fn shutdown_prevents_republication_and_cancels_each_live_session_once() {
    let registry = Arc::new(Registry::default());
    let a = registry.scope();
    let b = registry.scope();
    let first = install(&a, "one", "main", LocalSource::Workspace);
    let second = install(&b, "two", "detached", LocalSource::RemoteTemp);
    registry.shutdown();
    assert!(registry.lookup("one").is_none());
    assert!(registry.lookup("two").is_none());
    assert!(a.active().is_err());
    assert!(b.active().is_err());
    assert!(registry.scope().active().is_err());
    registry.shutdown();
    drop((a, b));
    assert_eq!(first.cancelled.load(Ordering::SeqCst), 1);
    assert_eq!(second.cancelled.load(Ordering::SeqCst), 1);
}
