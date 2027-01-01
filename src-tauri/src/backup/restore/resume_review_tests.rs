use super::*;
use crate::backup::restore::{RestoreIntent, resume::verify_on_restart};

struct Interrupted {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    archive: PathBuf,
    book: Reviews,
}

impl Interrupted {
    fn new() -> Self {
        let (tmp, root) = folder();
        let path = archive(&tmp, "fresh", true);
        let book = Reviews::default();
        let token = ticket(&book, &root, &path);
        let first = book
            .stage(
                &root,
                &path,
                None,
                None,
                Some(&token),
                &owner(),
                owner,
                || Ok(()),
            )
            .unwrap();
        assert!(first.restart_required);
        let intent = root.join(RESTORE_INTENT_FILE);
        let legacy: RestoreIntent = serde_json::from_slice(&fs::read(&intent).unwrap()).unwrap();
        assert!(legacy.resumed_staging.is_none());
        fs::remove_file(intent).unwrap();
        Self {
            _tmp: tmp,
            root,
            archive: path,
            book,
        }
    }
    fn source(&self) -> PathBuf {
        self.root.join(PENDING_RESTORE_DIR).join(agent::ARCHIVE)
    }
    fn view(&self) -> Result<Inspection> {
        self.book
            .inspect(&self.root, &self.archive, None, &owner(), owner)
    }
    fn pair(&self) -> (String, String) {
        let report = self.view().unwrap();
        let encoded = serde_json::to_value(&report).unwrap();
        let challenge = report.agent_staging_recovery.unwrap();
        assert_eq!(challenge.files, 1);
        assert_eq!(
            challenge.bytes,
            self.source().metadata().unwrap().len().to_string()
        );
        assert_eq!(encoded["agentStagingRecovery"]["id"], challenge.id);
        assert_eq!(
            encoded["agentStagingRecovery"].as_object().unwrap().len(),
            3
        );
        let original = report.agent_restore_review.unwrap();
        assert_ne!(original, challenge.id);
        (original, challenge.id)
    }
    fn resume(&self, pair: &(String, String)) -> Result<StageRestoreResult> {
        self.book.resume(
            &self.root,
            &self.archive,
            None,
            None,
            (&pair.0, &pair.1),
            &owner(),
            owner,
            || Ok(()),
        )
    }
}

#[test]
fn r1887_recovery_consent_does_not_override_a_changed_archive_review() {
    let example = Interrupted::new();
    let before = fs::read(example.source()).unwrap();
    let (token, consent) = example.pair();
    let result = example.book.resume(
        &example.root,
        &example.archive,
        None,
        Some("invalid-review"),
        (&token, &consent),
        &owner(),
        owner,
        || -> Result<()> { panic!("unexpected write permit") },
    );
    assert_eq!(result.unwrap_err(), "BACKUP_REVIEW_CHANGED");
    assert_eq!(fs::read(example.source()).unwrap(), before);
    assert!(!example.root.join(RESTORE_INTENT_FILE).exists());
    assert!(!example.root.join(JOURNAL_FILE).exists());
    assert_eq!(example.resume(&(token, consent)).unwrap_err(), EXPIRED);
    let renewed = example.view().unwrap();
    let result = example
        .book
        .resume(
            &example.root,
            &example.archive,
            None,
            Some(&renewed.review_id),
            (
                &renewed.agent_restore_review.unwrap(),
                &renewed.agent_staging_recovery.unwrap().id,
            ),
            &owner(),
            owner,
            || Ok(()),
        )
        .unwrap();
    assert!(result.restart_required);
    assert_eq!(fs::read(example.source()).unwrap(), before);
}

#[test]
fn r396_recover_only_the_missing_intent_after_an_independent_archive_and_staging_review() {
    let example = Interrupted::new();
    let (token, _) = example.pair();
    assert!(
        example
            .book
            .stage(
                &example.root,
                &example.archive,
                None,
                None,
                Some(&token),
                &owner(),
                owner,
                || Ok(())
            )
            .is_err()
    );
    let original = fs::read(example.source()).unwrap();
    assert!(!example.root.join(RESTORE_INTENT_FILE).exists());
    let pair = example.pair();
    let reply = example.resume(&pair).unwrap();
    assert!(reply.restart_required);
    assert_eq!(fs::read(example.source()).unwrap(), original);
    assert!(!example.root.join(DATABASE).exists());
    assert!(!example.root.join(JOURNAL_FILE).exists());
    let written = fs::read_to_string(example.root.join(RESTORE_INTENT_FILE)).unwrap();
    assert!(!written.contains(&pair.0));
    assert!(!written.contains(&pair.1));
    let saved: RestoreIntent = serde_json::from_str(&written).unwrap();
    assert!(saved.resumed_staging.is_some());
    verify_on_restart(&example.root, &saved).unwrap();
    assert!(example.resume(&pair).is_err());
    assert!(example.view().is_err());
    assert_eq!(
        written,
        fs::read_to_string(example.root.join(RESTORE_INTENT_FILE)).unwrap()
    );
}

#[test]
fn r396_replaced_same_contents_unrelated_files_and_startup_changes_block_adoption() {
    let f = Interrupted::new();
    let before = fs::read(f.source()).unwrap();
    let pair = f.pair();
    let retained = f.root.join("old");
    fs::rename(f.source(), &retained).unwrap();
    let folder = f.source().parent().unwrap().to_owned();
    let mut fresh = Directory::open(&folder)
        .unwrap()
        .create_file(&f.source())
        .unwrap();
    std::io::Write::write_all(&mut fresh, &before).unwrap();
    drop(fresh);
    assert!(f.resume(&pair).is_err());
    assert!(!f.root.join(RESTORE_INTENT_FILE).exists());
    let pair = f.pair();
    let marker = folder.join("unrelated");
    fs::write(&marker, b"never delete").unwrap();
    assert!(f.resume(&pair).is_err());
    assert!(f.view().is_err());
    assert_eq!(fs::read(&marker).unwrap(), b"never delete");
    fs::remove_file(&marker).unwrap();
    let current = f.pair();
    f.resume(&current).unwrap();
    let intent = fs::read_to_string(f.root.join(RESTORE_INTENT_FILE)).unwrap();
    let approved: RestoreIntent = serde_json::from_str(&intent).unwrap();
    fs::write(&marker, b"new after confirmation").unwrap();
    assert!(verify_on_restart(&f.root, &approved).is_err());
    assert_eq!(fs::read(f.source()).unwrap(), before);
    assert_eq!(fs::read(retained).unwrap(), before);
}

#[test]
fn r396_wrong_approval_epoch_replayed_pair_and_concurrent_journal_preserve_all_material() {
    let f = Interrupted::new();
    let first = f.pair();
    let second = f.pair();
    assert!(f.resume(&(second.0.clone(), first.1)).is_err());
    assert!(f.resume(&second).is_err());
    let (ticket, consent) = f.pair();
    assert!(
        f.book
            .resume(
                &f.root,
                &f.archive,
                None,
                None,
                (&ticket, &consent),
                &owner(),
                || Origin {
                    vault_epoch: 8,
                    ..owner()
                },
                || Ok(())
            )
            .is_err()
    );
    assert!(f.resume(&(ticket, consent)).is_err());
    let (t, c) = f.pair();
    let calls = Cell::new(0);
    assert!(
        f.book
            .resume(
                &f.root,
                &f.archive,
                None,
                None,
                (&t, &c),
                &owner(),
                owner,
                || {
                    let n = calls.get();
                    calls.set(n + 1);
                    if n == 1 {
                        fs::write(f.root.join(JOURNAL_FILE), b"existing operation").unwrap();
                    }
                    Ok(())
                }
            )
            .is_err()
    );
    assert_eq!(calls.get(), 2);
    assert_eq!(
        fs::read(f.root.join(JOURNAL_FILE)).unwrap(),
        b"existing operation"
    );
    assert!(f.source().is_file());
    assert!(!f.root.join(RESTORE_INTENT_FILE).exists());
}

#[test]
fn r396_missing_member_altered_database_or_unrelated_archive_never_completes_a_previous_attempt() {
    let f = Interrupted::new();
    let pre = fs::read(f.source()).unwrap();
    let other = archive(&f._tmp, "legacy", false);
    let pair = f.pair();
    assert!(
        f.book
            .resume(
                &f.root,
                &other,
                None,
                None,
                (&pair.0, &pair.1),
                &owner(),
                owner,
                || Ok(())
            )
            .is_err()
    );
    let pair = f.pair();
    let mut different = pre.clone();
    different[12] ^= 1;
    fs::write(f.source(), &different).unwrap();
    assert!(f.resume(&pair).is_err());
    assert!(f.view().is_err());
    assert_eq!(fs::read(f.source()).unwrap(), different);
    fs::remove_file(f.source()).unwrap();
    assert!(f.view().is_err());
    assert!(!f.root.join(RESTORE_INTENT_FILE).exists());
}

#[cfg(unix)]
#[test]
fn r396_foreign_symlink_hard_link_and_writable_staging_are_rejected() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let f = Interrupted::new();
    let external = f.root.join("elsewhere");
    fs::rename(f.source(), &external).unwrap();
    let bytes = fs::read(&external).unwrap();
    symlink(&external, f.source()).unwrap();
    assert!(f.view().is_err());
    fs::remove_file(f.source()).unwrap();
    fs::hard_link(&external, f.source()).unwrap();
    assert!(f.view().is_err());
    fs::remove_file(f.source()).unwrap();
    fs::rename(&external, f.source()).unwrap();
    fs::set_permissions(f.source(), fs::Permissions::from_mode(0o660)).unwrap();
    assert!(f.view().is_err());
    assert_eq!(bytes, fs::read(f.source()).unwrap());
}

#[test]
#[ignore = "Hosted desktop staged recovery across an actual restart boundary and private files"]
fn native_agent_restore_completes_the_reviewed_tree_after_losing_only_the_intent() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let f = Interrupted::new();
    f.resume(&f.pair()).unwrap();
    crate::backup::restore::apply_pending_restore(&f.root).unwrap();
    assert!(!f.root.join(PENDING_RESTORE_DIR).exists());
    assert!(!f.root.join(RESTORE_INTENT_FILE).exists());
    let reopened = OrchestrationStore::open(&f.root.join(DATABASE), "after").unwrap();
    assert_eq!(reopened.max_concurrent_slots, 7);
}

#[cfg(windows)]
#[path = "windows_staged_review.rs"]
mod windows_staging;
