use super::*;
use std::fs;

#[test]
fn pdf_original_save_requires_the_pdf_module_and_a_bounded_file_envelope() {
    let kind = DocumentKind::of("taoffice-pdf", Path::new("form.PDF")).unwrap();
    assert!(kind.verify(b"%PDF-1.7\n%%EOF\n").is_ok());
    assert!(kind.verify(b"%PDF-1.7\ntruncated").is_err());
    assert!(kind.verify(b"not a PDF").is_err());
    assert!(DocumentKind::of("taoffice-word", Path::new("form.pdf")).is_err());
}

#[test]
fn pdfcraft_lease_keeps_a_sealed_draft_and_refuses_original_writes() {
    use crate::{
        plugin::{ModuleManifest, verify::test_support::verified_package},
        vault::Vault,
    };
    let root = tempfile::tempdir().unwrap();
    let profile = root.path().join("profile");
    fs::create_dir(&profile).unwrap();
    let registry = PluginRegistry::new(profile.join("plugins"));
    let mut manifest: ModuleManifest =
        serde_json::from_str(include_str!("../../plugins/taoffice-pdf/module.json")).unwrap();
    manifest.version = "0.3.34".into();
    let (slug, version) = (manifest.slug.as_str(), manifest.version.as_str());
    registry
        .install_verified(&verified_package(&manifest))
        .unwrap();
    registry.set_enabled(slug, true).unwrap();
    let original = b"%PDF-1.7\n%%EOF\n";
    let edited = b"%PDF-1.7\n% edited\n%%EOF\n";
    let path = root.path().join("review.pdf");
    fs::write(&path, original).unwrap();
    let edits = DocumentEdits::default();
    let (info, bytes) = edits
        .open(
            &registry,
            DocumentOpen {
                open_limit: MAX_DOCUMENT_BYTES,
                window: "main",
                path: path.to_str().unwrap(),
                slug,
                version,
                profile: &profile,
                protected: &[&profile],
            },
        )
        .unwrap();
    assert_eq!(bytes, original);
    assert!(!info.original_write);
    assert!(
        edits
            .commit(
                &registry,
                "main",
                info.lease,
                Uuid::new_v4(),
                1,
                edited.to_vec()
            )
            .unwrap_err()
            .starts_with("read_only:")
    );
    assert!(edits.list_backups(&registry, "main", info.lease).is_err());

    let vault = Vault::open(&profile.join("vault.db")).unwrap();
    vault.init("taoffice-test-vault").unwrap();
    let draft = edits
        .persist_draft(
            &registry,
            &vault,
            "main",
            DraftWrite {
                lease: info.lease,
                revision: 1,
                operations: 1,
                bytes: edited.to_vec(),
                unencrypted_pdf: true,
            },
        )
        .unwrap();
    let draft_id = info.draft_id.unwrap();
    assert_eq!(draft.draft_id, draft_id);
    vault.lock().unwrap();
    assert!(
        edits
            .read_draft(&registry, &vault, "main", info.lease, draft_id, 1, false)
            .is_err()
    );
    vault.unlock("taoffice-test-vault").unwrap();
    let (_, restored) = edits
        .read_draft(&registry, &vault, "main", info.lease, draft_id, 1, true)
        .unwrap();
    assert_eq!(restored, edited);
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn drawio_original_saves_require_the_visio_module_and_a_complete_xml_envelope() {
    let path = Path::new("route.DRAWIO");
    let kind = DocumentKind::of("taoffice-visio", path).unwrap();
    assert!(DocumentKind::of("taoffice-word", path).is_err());
    assert!(DocumentKind::of("taoffice-visio", Path::new("route.vsdx")).is_err());
    assert!(
        kind.verify(b"<mxfile><diagram>compressed-page</diagram></mxfile>")
            .is_ok()
    );
    assert!(
        kind.verify(b"<?xml version=\"1.0\"?><mxGraphModel><root/></mxGraphModel>")
            .is_ok()
    );
    for malformed in [
        b"PK\x03\x04".as_slice(),
        b"<mxfile><diagram>",
        b"<mxfile/><mxGraphModel/>",
        b"<!DOCTYPE mxfile [<!ENTITY item 'example'>]><mxfile/>",
        b"<mxfile><diagram></mxfile>",
        b"<mxfile/>other bytes",
    ] {
        assert!(kind.verify(malformed).is_err(), "{malformed:?}");
    }
}

#[test]
fn project_drafts_require_a_complete_mspdi_document() {
    let path = Path::new("schedule.MPPX");
    let kind = DocumentKind::of("taoffice-project", path).unwrap();
    assert!(DocumentKind::of("taoffice-word", path).is_err());
    assert!(DocumentKind::of("taoffice-project", Path::new("schedule.mpx")).is_err());
    assert!(
        kind.verify(include_bytes!(
            "../../../qa-ui-auto-tests/fixtures/taoffice/shift-plan.mppx"
        ))
        .is_ok()
    );
    assert!(
        kind.verify(
            b"<m:Project xmlns:m='http://schemas.microsoft.com/project'><m:Tasks/></m:Project>"
        )
        .is_ok()
    );
    for malformed in [
        b"<Project/>".as_slice(),
        b"<Project xmlns='urn:example'/>",
        b"<Project xmlns='http://schemas.microsoft.com/project'><Tasks>",
        b"<!DOCTYPE Project><Project xmlns='http://schemas.microsoft.com/project'/>",
        b"<Project xmlns='http://schemas.microsoft.com/project'/><Project/>",
    ] {
        assert!(kind.verify(malformed).is_err(), "{malformed:?}");
    }
}

fn session(root: &Path) -> (Session, PathBuf) {
    let profile = root.join("profile");
    fs::create_dir(&profile).unwrap();
    let path = root.join("notes.docx");
    fs::write(&path, b"first").unwrap();
    let path = path.canonicalize().unwrap();
    let (target, baseline) = DocumentTarget::open(&path, &path, MAX_DOCUMENT_BYTES, true).unwrap();
    (
        Session {
            window: "main".into(),
            slug: "taoffice-word".into(),
            version: "1".into(),
            path: path.clone(),
            profile,
            schema: 1,
            kind: DocumentKind::Word,
            original_write: true,
            active: AtomicBool::new(true),
            edit: Mutex::new(Edit {
                target,
                baseline,
                receipts: VecDeque::new(),
                last_revision: 0,
                draft_id: None,
            }),
        },
        path,
    )
}

#[test]
fn indexes_only_confirmed_backups_and_retries_the_same_request() {
    let temp = tempfile::tempdir().unwrap();
    let (session, path) = session(temp.path());
    let mut edit = session.edit.lock().unwrap();
    let request = Uuid::new_v4();
    let receipt = session.save(&mut edit, request, 1, b"second").unwrap();
    assert_eq!(receipt.old_digest, digest(b"first"));
    assert_eq!(receipt.digest, digest(b"second"));
    assert_eq!(fs::read(&path).unwrap(), b"second");
    assert_eq!(
        session
            .save(&mut edit, request, 1, b"second")
            .unwrap()
            .digest,
        receipt.digest
    );
    assert!(
        session
            .save(&mut edit, request, 1, b"different")
            .unwrap_err()
            .starts_with("conflict:")
    );
    assert_eq!(session.backups().unwrap().read(request).unwrap(), b"first");
    assert_eq!(session.backups().unwrap().list().len(), 1);

    for revision in 2..=5 {
        session
            .save(
                &mut edit,
                Uuid::new_v4(),
                revision,
                revision.to_string().as_bytes(),
            )
            .unwrap();
    }
    let backups = session.backups().unwrap();
    assert_eq!(backups.list().len(), 3);
    assert_eq!(backups.list()[0].old_digest, digest(b"4"));
    assert!(backups.read(request).is_err());
}

#[test]
fn another_window_keeps_its_draft_when_the_first_changes_disk_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let (session, path) = session(temp.path());
    let (target, baseline) = DocumentTarget::open(&path, &path, MAX_DOCUMENT_BYTES, true).unwrap();
    let mut other = Edit {
        target,
        baseline,
        receipts: VecDeque::new(),
        last_revision: 0,
        draft_id: None,
    };
    let mut current = session.edit.lock().unwrap();
    session
        .save(&mut current, Uuid::new_v4(), 1, b"first window")
        .unwrap();
    let result = session
        .save(&mut other, Uuid::new_v4(), 1, b"second window")
        .unwrap_err();
    assert!(result.starts_with("conflict:"));
    assert_eq!(other.last_revision, 0);
    assert_eq!(other.baseline.digest, digest(b"first"));
    assert_eq!(fs::read(&path).unwrap(), b"first window");
    assert_eq!(session.backups().unwrap().list().len(), 1);
}

#[test]
fn reconciles_pending_disk_outcomes_and_never_replays_a_write() {
    let temp = tempfile::tempdir().unwrap();
    let (session, path) = session(temp.path());
    let edit = session.edit.lock().unwrap();
    let mut backups = session.backups().unwrap();
    let first = Uuid::new_v4();
    backups
        .prepare(first, &edit.baseline, digest(b"next"))
        .unwrap();
    assert!(backups.list().is_empty());
    assert!(
        backups
            .reconcile(&digest(b"unexpected"))
            .unwrap_err()
            .starts_with("uncertain:")
    );
    assert_eq!(fs::read(&path).unwrap(), b"first");
    // A restarted application compares bytes before exposing the backup.
    let mut restarted = session.backups().unwrap();
    restarted.reconcile(&edit.baseline.digest).unwrap();
    assert!(restarted.pending().is_none());
    restarted
        .prepare(first, &edit.baseline, digest(b"next"))
        .unwrap();
    fs::write(&path, b"next").unwrap();
    let mut restarted = session.backups().unwrap();
    restarted.reconcile(&digest(b"next")).unwrap();
    assert_eq!(restarted.read(first).unwrap(), b"first");
}

#[test]
fn revoked_publication_keeps_the_document_and_cleans_staging() {
    let temp = tempfile::tempdir().unwrap();
    let (session, path) = session(temp.path());
    let mut edit = session.edit.lock().unwrap();
    session.active.store(false, Ordering::Release);
    let failure = session
        .save(&mut edit, Uuid::new_v4(), 1, b"next")
        .unwrap_err();
    assert!(failure.starts_with("revoked:"));
    assert_eq!(fs::read(&path).unwrap(), b"first");
    assert!(session.backups().unwrap().pending().is_none());
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 2);
}

#[test]
fn hard_links_are_read_only_for_original_save() {
    let temp = tempfile::tempdir().unwrap();
    let (_session, path) = session(temp.path());
    fs::hard_link(&path, path.with_file_name("alias.docx")).unwrap();
    assert!(
        DocumentTarget::open(&path, &path, MAX_DOCUMENT_BYTES, true)
            .unwrap_err()
            .starts_with("read_only:")
    );
}

#[test]
fn document_open_budget_accepts_the_exact_size_and_rejects_growth() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("sized.docx");
    let file = fs::File::create(&path).unwrap();
    let default = crate::viewer::document_open_limit(None).unwrap();
    assert_eq!(default, 128 << 20);
    file.set_len(default).unwrap();
    let display = crate::viewer::display_path(&path);
    assert_eq!(
        crate::viewer::read_with_limit(&display, default)
            .unwrap()
            .size,
        default
    );
    file.set_len(default + 1).unwrap();
    assert!(
        crate::viewer::read_with_limit(&display, default)
            .unwrap_err()
            .starts_with("too_large:")
    );
    assert!(
        DocumentTarget::open(&path, &path, default, true)
            .unwrap_err()
            .starts_with("too_large:")
    );
    file.set_len(1 << 20).unwrap();
    assert!(DocumentTarget::open(&path, &path, 1 << 20, true).is_ok());
    assert!(DocumentTarget::open(&path, &path, (1 << 20) - 1, true).is_err());
    assert!(crate::viewer::document_open_limit(Some(MAX_DOCUMENT_BYTES + 1)).is_err());
}
