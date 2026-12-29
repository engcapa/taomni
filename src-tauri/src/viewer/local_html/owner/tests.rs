use super::{open::OpenIntent, *};
use crate::viewer::local_html::{PreviewAccessKind, protocol::serve_async};
use crate::viewer::temporary::retain_temp_viewer;
use std::fs;
use std::time::Duration;
use tauri::http::{Request, StatusCode};

mod exit;
mod focus;
mod reuse;
mod temporary;
mod transfer;
mod vault;

struct Fixture {
    registry: Arc<Registry<Offline>>,
    owner: Owner,
    main: Lease,
    second: Lease,
    path: String,
    _directory: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let registry = Arc::new(Registry::default());
        let owner = Owner::new(&registry, "profile-one");
        let main = owner.attach("main").unwrap();
        let second = owner.attach("viewer-two").unwrap();
        let directory = tempfile::tempdir().unwrap();
        let html = directory.path().join("index.html");
        fs::write(&html, "<p>first</p><script>authorScript()</script>").unwrap();
        Self {
            registry,
            owner,
            main,
            second,
            path: html.to_str().unwrap().to_owned(),
            _directory: directory,
        }
    }

    fn selection(&self) -> Selection<'_> {
        Selection {
            path: &self.path,
            source: LocalSource::Workspace,
            read_only_reason: None,
            request_id: "request",
            expected_file: None,
        }
    }

    fn grant(&self, lease: &Lease) -> String {
        self.owner.grant(lease, self.selection()).unwrap().grant_id
    }

    fn open(&self) -> Preview {
        let id = self.grant(&self.main);
        let Opened::Opened { preview } = self.owner.open(&self.main, &id, "request").unwrap()
        else {
            panic!("a new file needs an offline viewer slot")
        };
        preview
    }

    async fn fetch(&self, url: &str, lease: &Lease) -> (StatusCode, String) {
        let request = Request::builder().uri(url).body(Vec::new()).unwrap();
        let response = serve_async(request, Some(lease.label.clone()), |key| {
            self.registry.lookup(key)
        })
        .await;
        (
            response.status(),
            String::from_utf8(response.into_body()).unwrap(),
        )
    }
}

#[test]
fn only_the_original_request_can_consume_a_grant_once() {
    let f = Fixture::new();
    let id = f.grant(&f.main);
    assert!(f.owner.open(&f.main, &id, "unrelated").is_err());
    assert!(f.owner.open(&f.second, &id, "request").is_err());
    assert!(f.owner.open(&f.main, &id, "request").is_ok());
    assert!(f.owner.open(&f.main, &id, "request").is_err());
    assert!(f.owner.attach("plugin-mail").is_err());
    for invalid in ["", "bad\nrequest", &"X".repeat(129)] {
        let selection = Selection {
            request_id: invalid,
            ..f.selection()
        };
        assert!(f.owner.grant(&f.main, selection).is_err());
    }
}

#[test]
fn reuse_does_not_leak_a_token_to_another_window_or_replace_an_existing_grant() {
    let f = Fixture::new();
    let first = f.open();
    let requested = f
        .owner
        .open(&f.second, &f.grant(&f.second), "request")
        .unwrap();
    assert_eq!(
        requested,
        Opened::Elsewhere {
            document_id: first.id.clone(),
            owner: "main".into()
        }
    );
    let message = serde_json::to_string(&requested).unwrap();
    assert!(!message.contains(&first.token) && !message.contains("url"));
    assert!(f.owner.snapshot(&f.second).unwrap().is_empty());
    let repeated = f.owner.open(&f.main, &f.grant(&f.main), "request").unwrap();
    assert_eq!(
        repeated,
        Opened::Reused {
            preview: first.clone()
        }
    );
    let read_only = Selection {
        read_only_reason: Some("copy"),
        ..f.selection()
    };
    let id = f.owner.grant(&f.main, read_only).unwrap().grant_id;
    assert_eq!(
        f.owner.open(&f.main, &id, "request").unwrap_err().kind,
        PreviewAccessKind::PolicyDenied
    );
    fs::write(&f.path, "a new version").unwrap();
    assert_eq!(
        f.owner
            .open(&f.main, &f.grant(&f.main), "request")
            .unwrap_err()
            .kind,
        PreviewAccessKind::SourceChanged
    );
    assert_eq!(f.owner.snapshot(&f.main).unwrap(), [first]);
}

#[tokio::test]
async fn a_stale_reload_close_or_handoff_cannot_change_the_new_session() {
    let f = Fixture::new();
    let first = f.open();
    fs::write(&f.path, "new version").unwrap();
    let second = f
        .owner
        .reload(&f.main, &first.id, first.generation)
        .unwrap();
    assert_eq!(first.id, second.id);
    assert_ne!(first.token, second.token);
    assert!(f.owner.close(&f.main, &first.id, first.generation).is_err());
    assert!(
        f.owner
            .move_document(&f.main, &f.second, &first.id, first.generation)
            .is_err()
    );
    let generation = f
        .owner
        .move_document(&f.main, &f.second, &second.id, second.generation)
        .unwrap();
    assert!(
        f.owner
            .reload(&f.main, &second.id, second.generation)
            .is_err()
    );
    assert!(f.owner.snapshot(&f.main).unwrap().is_empty());
    let active = f.owner.snapshot(&f.second).unwrap().pop().unwrap();
    assert_eq!(active.generation, generation);
    assert_ne!(active.token, second.token);
    assert_eq!(active.id, second.id);
    assert_eq!(f.fetch(&second.url, &f.main).await.0, StatusCode::FORBIDDEN);
    assert_eq!(f.fetch(&active.url, &f.main).await.0, StatusCode::FORBIDDEN);
    assert!(
        f.fetch(&active.url, &f.second)
            .await
            .1
            .contains("new version")
    );
    f.owner
        .close(&f.second, &active.id, active.generation)
        .unwrap();
    assert!(f.registry.lookup(&active.token).is_none());
}

#[test]
fn a_grant_predating_a_reload_or_window_move_cannot_activate_the_successor() {
    let f = Fixture::new();
    let original = f.open();
    let late = f.grant(&f.main);
    let renewed = f
        .owner
        .reload(&f.main, &original.id, original.generation)
        .unwrap();
    let result = f.owner.open(&f.main, &late, "request");
    assert_eq!(result.unwrap_err().detail, "grant-unknown");
    assert_eq!(f.owner.snapshot(&f.main).unwrap(), [renewed.clone()]);

    let before_move = f.grant(&f.main);
    f.owner
        .move_document(&f.main, &f.second, &renewed.id, renewed.generation)
        .unwrap();
    let result = f.owner.open(&f.main, &before_move, "request");
    assert_eq!(result.unwrap_err().detail, "grant-unknown");
    assert!(f.owner.snapshot(&f.main).unwrap().is_empty());
    assert_eq!(f.owner.snapshot(&f.second).unwrap()[0].id, original.id);
}

#[test]
fn retiring_a_document_revokes_in_flight_and_cross_window_opens_only_for_that_selection() {
    let f = Fixture::new();
    let original = f.open();
    let delayed = f.grant(&f.second);
    let consumed = f
        .owner
        .scope
        .consume_grant::<()>(&f.grant(&f.main), "main")
        .unwrap()
        .revalidate("main")
        .unwrap();
    let other = f
        .owner
        .grant(
            &f.main,
            Selection {
                source: LocalSource::Local,
                ..f.selection()
            },
        )
        .unwrap();
    f.owner
        .close(&f.main, &original.id, original.generation)
        .unwrap();
    assert_eq!(
        f.owner
            .publish(&f.main, consumed, OpenIntent::Open)
            .unwrap_err()
            .detail,
        "grant-revoked"
    );
    assert_eq!(
        f.owner
            .open(&f.second, &delayed, "request")
            .unwrap_err()
            .detail,
        "grant-unknown"
    );
    assert!(f.owner.snapshot(&f.main).unwrap().is_empty());
    assert!(f.owner.snapshot(&f.second).unwrap().is_empty());
    assert!(f.owner.open(&f.main, &other.grant_id, "request").is_ok());
    let fresh = f.open();
    assert_ne!(fresh.id, original.id);
    let remote = f.grant(&f.second);
    f.owner.detach(&f.main);
    assert!(f.owner.open(&f.second, &remote, "request").is_err());
}

#[test]
fn concurrent_initial_opens_can_still_reuse_one_unmodified_document() {
    let f = Fixture::new();
    let first = f.grant(&f.main);
    let second = f.grant(&f.main);
    let Opened::Opened { preview } = f.owner.open(&f.main, &first, "request").unwrap() else {
        panic!("missing initial preview")
    };
    assert_eq!(
        f.owner.open(&f.main, &second, "request").unwrap(),
        Opened::Reused { preview }
    );
    assert_eq!(f.owner.snapshot(&f.main).unwrap().len(), 1);
}

#[test]
fn label_reuse_lock_and_profile_shutdown_revoke_pending_and_live_operations() {
    let f = Fixture::new();
    let first = f.open();
    let pending = f.grant(&f.main);
    assert_eq!(f.owner.detach(&f.main), 2);
    assert!(f.registry.lookup(&first.token).is_none());
    let next = f.owner.attach("main").unwrap();
    assert_ne!(next, f.main);
    assert!(f.owner.open(&next, &pending, "request").is_err());
    assert!(f.owner.grant(&f.main, f.selection()).is_err());
    let id = f.grant(&next);
    assert_eq!(f.owner.detach(&f.main), 0);
    assert!(f.owner.open(&next, &id, "request").is_ok());
    let id = f.grant(&next);
    f.owner.set_locked(true);
    assert!(f.owner.snapshot(&next).is_err());
    assert!(f.owner.attach("main").is_err());
    f.owner.set_locked(false);
    let after = f.owner.attach("main").unwrap();
    assert!(f.owner.open(&after, &id, "request").is_err());
    assert!(f.owner.snapshot(&after).unwrap().is_empty());
    f.registry.shutdown();
    assert!(f.owner.attach("main").is_err());
    assert!(f.owner.snapshot(&after).is_err());
}

#[tokio::test]
async fn policy_changes_never_auto_execute_scripts_or_enable_network() {
    let f = Fixture::new();
    let first = f.open();
    assert!(!first.allow_scripts);
    assert!(
        !f.fetch(&first.url, &f.main)
            .await
            .1
            .contains("authorScript()")
    );
    assert_eq!(f.owner.apply_policy(7, true).unwrap(), 0);
    assert_eq!(f.owner.snapshot(&f.main).unwrap(), [first.clone()]);
    let active = f
        .owner
        .reload(&f.main, &first.id, first.generation)
        .unwrap();
    assert!(active.allow_scripts);
    assert!(
        f.fetch(&active.url, &f.main)
            .await
            .1
            .contains("authorScript()")
    );
    let blocked = format!("{}/_net/https", active.url.rsplit_once('/').unwrap().0);
    assert_eq!(f.fetch(&blocked, &f.main).await.0, StatusCode::FORBIDDEN);
    assert_eq!(f.owner.apply_policy(8, false).unwrap(), 1);
    assert_eq!(f.owner.apply_policy(8, false).unwrap(), 0);
    assert!(f.owner.apply_policy(7, true).is_err());
    assert!(f.owner.apply_policy(8, true).is_err());
    assert!(f.registry.lookup(&active.token).is_none());
    let current = f.owner.snapshot(&f.main).unwrap().pop().unwrap();
    assert!(!current.allow_scripts);
    assert!(
        !f.fetch(&current.url, &f.main)
            .await
            .1
            .contains("authorScript()")
    );
}

#[test]
fn a_validated_file_cannot_be_published_to_a_recreated_window() {
    let f = Fixture::new();
    let id = f.grant(&f.main);
    let grant = f
        .owner
        .scope
        .consume_grant::<()>(&id, "main")
        .unwrap()
        .revalidate("main")
        .unwrap();
    f.owner.detach(&f.main);
    let new = f.owner.attach("main").unwrap();
    assert!(f.owner.publish(&f.main, grant, OpenIntent::Open).is_err());
    assert!(f.owner.snapshot(&new).unwrap().is_empty());
}
