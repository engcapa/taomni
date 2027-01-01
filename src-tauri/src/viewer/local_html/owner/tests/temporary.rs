use super::*;
use crate::viewer::{create_temp, is_owned_temp};
use std::path::Path;

struct TempDocument {
    path: String,
    doc: Preview,
}

impl Fixture {
    fn open_copy(&self) -> TempDocument {
        let file = create_temp("review.htm", b"<h1>read-only report</h1>").unwrap();
        let grant = self
            .owner
            .grant(
                &self.main,
                Selection {
                    path: &file.path,
                    source: LocalSource::RemoteTemp,
                    read_only_reason: Some("archive entry"),
                    ..self.selection()
                },
            )
            .unwrap();
        let Opened::Opened { preview } = self
            .owner
            .open(&self.main, &grant.grant_id, "request")
            .unwrap()
        else {
            panic!("expected a new temporary viewer");
        };
        TempDocument {
            path: file.path,
            doc: preview,
        }
    }

    async fn move_copy(&self, doc: &Preview) -> (Lease, Version) {
        let version = Version {
            id: doc.id.clone(),
            generation: doc.generation,
        };
        let plan = self
            .owner
            .prepare_detach(&self.main, vec![version], doc.id.clone())
            .unwrap();
        let target = self.owner.attach(&plan.label).unwrap();
        let moved = self.owner.receive_detach(&target).unwrap();
        plan.wait().await.unwrap();
        assert_eq!(moved.documents.len(), 1);
        let pending = &moved.documents[0];
        assert_eq!(pending.id, doc.id);
        assert_eq!(pending.source, LocalSource::RemoteTemp);
        assert_eq!(pending.read_only_reason, doc.read_only_reason);
        assert!(self.registry.lookup(&doc.token).is_none());
        (
            target,
            Version {
                id: pending.id.clone(),
                generation: pending.generation,
            },
        )
    }
}

fn assert_gone(path: &str) {
    let path = Path::new(path);
    assert!(!is_owned_temp(path));
    assert!(!path.exists());
    assert!(!path.parent().unwrap().exists());
}

#[tokio::test]
async fn the_returned_copy_survives_child_destruction_only_until_main_closes_it() {
    let f = Fixture::new();
    let copy = f.open_copy();
    let (child, version) = f.move_copy(&copy.doc).await;
    let moving = f
        .owner
        .prepare_return(&child, &f.main, vec![version], copy.doc.id.clone())
        .unwrap();
    let group = f.owner.accept_return(&f.main, &moving.notice).unwrap();
    moving.wait().await.unwrap();
    f.owner.detach(&child);
    assert!(is_owned_temp(Path::new(&copy.path)));
    let doc = &group.documents[0];
    assert_eq!(doc.source, LocalSource::RemoteTemp);
    assert_eq!(doc.read_only_reason.as_deref(), Some("archive entry"));
    assert!(f.owner.snapshot(&f.main).unwrap().is_empty());
    f.owner.close(&f.main, &doc.id, doc.generation).unwrap();
    assert_gone(&copy.path);
}

#[tokio::test]
async fn a_lost_child_releases_registered_temporary_files_even_before_explicit_reopen() {
    for reopen in [false, true] {
        let f = Fixture::new();
        let copy = f.open_copy();
        let (child, pending) = f.move_copy(&copy.doc).await;
        assert!(is_owned_temp(Path::new(&copy.path)));
        if reopen {
            let doc = f.owner.reopen_pending(&child, &pending, "child").unwrap();
            let (status, contents) = f.fetch(&doc.url, &child).await;
            assert_eq!(status, StatusCode::OK);
            assert!(contents.contains("read-only report"));
        }
        f.owner.detach(&child);
        assert_gone(&copy.path);
        assert!(f.owner.snapshot(&f.main).unwrap().is_empty());
    }
}

#[test]
fn locking_revokes_temporary_copies_but_never_the_original_file() {
    let f = Fixture::new();
    let original = f.open();
    let copy = f.open_copy();
    let contents = fs::read(&f.path).unwrap();
    f.owner.set_locked(true);
    assert!(f.registry.lookup(&original.token).is_none());
    assert!(f.registry.lookup(&copy.doc.token).is_none());
    assert_gone(&copy.path);
    assert_eq!(fs::read(&f.path).unwrap(), contents);
}

#[tokio::test]
async fn a_shared_copy_survives_both_close_orders_and_a_pending_move() {
    for source_first in [true, false] {
        let f = Fixture::new();
        let copy = f.open_copy();
        let path = Path::new(&copy.path);
        let mut other = Some(retain_temp_viewer(path).unwrap());
        let (child, pending) = f.move_copy(&copy.doc).await;
        f.owner.destroy_native(&f.main);
        if source_first {
            // The ordinary viewer has no knowledge of the child WebView.
            crate::viewer::release_temp(&copy.path).unwrap();
            drop(other.take());
        }
        assert!(is_owned_temp(path));
        let doc = f.owner.reopen_pending(&child, &pending, "reopen").unwrap();
        let refreshed = f.owner.reload(&child, &doc.id, doc.generation).unwrap();
        assert!(f.owner.close(&child, &doc.id, doc.generation).is_err());
        assert!(is_owned_temp(path));
        assert_eq!(f.fetch(&refreshed.url, &child).await.0, StatusCode::OK);
        f.owner
            .close(&child, &refreshed.id, refreshed.generation)
            .unwrap();
        if !source_first {
            assert!(is_owned_temp(path));
            assert_eq!(fs::read(path).unwrap(), b"<h1>read-only report</h1>");
            drop(other.take());
        }
        assert_gone(&copy.path);
    }
}

#[test]
fn covering_the_vault_removes_the_copy_from_recovery_and_drops_its_registration() {
    let f = Fixture::new();
    let copy = f.open_copy();
    f.owner.suspend_for_vault();
    assert!(f.registry.lookup(&copy.doc.token).is_none());
    assert_gone(&copy.path);
    f.owner.resume_after_unlock();
    let main = f.owner.attach("main").unwrap();
    assert!(f.owner.pending(&main).unwrap().is_empty());
}

#[test]
fn a_failed_selection_does_not_steal_the_downloaders_registration() {
    let f = Fixture::new();
    let copy = create_temp("declined.html", b"<h1>retry</h1>").unwrap();
    let grant = f
        .owner
        .grant(
            &f.main,
            Selection {
                path: &copy.path,
                source: LocalSource::RemoteTemp,
                ..f.selection()
            },
        )
        .unwrap();
    assert!(f.owner.open(&f.main, &grant.grant_id, "different").is_err());
    f.owner.detach(&f.main);
    assert!(is_owned_temp(Path::new(&copy.path)));
    crate::viewer::release_temp(&copy.path).unwrap();
    assert_gone(&copy.path);
}

#[test]
fn explicit_token_revocation_cannot_be_undone_by_a_held_viewer() {
    let copy = create_temp("review.htm", b"original").unwrap();
    let file = Path::new(&copy.path);
    let pin = retain_temp_viewer(file).unwrap();
    crate::viewer::release_temp_token(&copy.token).unwrap();
    assert_gone(&copy.path);
    assert!(retain_temp_viewer(file).is_err());
    drop(pin);
    assert_gone(&copy.path);
}

#[test]
fn webview_table_closure_releases_only_the_last_registered_reader() {
    let f = Fixture::new();
    let copy = f.open_copy();
    let path = Path::new(&copy.path);
    assert!(retain_temp_viewer(Path::new(&f.path)).is_err());
    assert!(retain_temp_viewer(&path.with_file_name("other.htm")).is_err());
    let mut a = tauri::ResourceTable::default();
    let mut b = tauri::ResourceTable::default();
    let first = a.add(retain_temp_viewer(path).unwrap());
    b.add(retain_temp_viewer(&path.canonicalize().unwrap()).unwrap());
    f.owner.destroy_native(&f.main);
    assert!(is_owned_temp(path));
    a.close(first).unwrap();
    assert!(a.close(first).is_err());
    assert!(is_owned_temp(path));
    assert!(path.exists());
    drop(b);
    assert_gone(&copy.path);
}

#[test]
fn holding_a_copy_without_publishing_it_never_requests_cleanup() {
    let copy = create_temp("retry.htm", b"original").unwrap();
    let path = Path::new(&copy.path);
    drop(retain_temp_viewer(path).unwrap());
    assert!(is_owned_temp(path));
    assert_eq!(fs::read(path).unwrap(), b"original");
    crate::viewer::release_temp(&copy.path).unwrap();
    assert_gone(&copy.path);
}
