use super::*;
use crate::{
    backup::{
        archive_writer::{StagedFile, pack_staged_archive},
        manifest::bytes_sha256,
        restore::{JOURNAL_FILE, PENDING_RESTORE_DIR, RESTORE_INTENT_FILE},
    },
    orchestration::store::{
        OrchestrationStore,
        snapshot::{DATABASE, Directory, MEMBERS},
    },
};
use std::{cell::Cell, fs};

fn owner() -> Origin {
    Origin {
        main: true,
        writable: true,
        unlocked: true,
        instance: "instance".into(),
        generation: "generation".into(),
        vault_epoch: 7,
    }
}

fn manifest() -> BackupManifest {
    let mut m = BackupManifest::new("unit".into(), "core".into(), false);
    m.add_file(agent::ARCHIVE.into(), bytes_sha256(b"sample"), 6);
    m
}

fn folder() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().canonicalize().unwrap().join("profile");
    Directory::create(&path).unwrap();
    (tmp, path)
}

fn archive(tmp: &tempfile::TempDir, name: &str, agent: bool) -> PathBuf {
    let src = tmp
        .path()
        .canonicalize()
        .unwrap()
        .join(format!("src-{name}"));
    Directory::create(&src).unwrap();
    let input = src.join(DATABASE);
    let mut store = OrchestrationStore::open_in_memory("archive").unwrap();
    store.save_max_concurrent_slots(7).unwrap();
    store.backup_to_path(&input).unwrap();
    let output = src.join("snapshot.taobak");
    pack_staged_archive(
        &[StagedFile {
            archive_path: if agent {
                agent::ARCHIVE
            } else {
                "databases/taomni.db"
            }
            .to_string(),
            disk_path: input,
        }],
        "unit",
        "core",
        None,
        &output,
    )
    .unwrap();
    output
}

fn ticket(book: &Reviews, root: &Path, path: &Path) -> String {
    book.inspect(root, path, None, &owner(), owner)
        .unwrap()
        .agent_restore_review
        .unwrap()
}

fn no_publication(root: &Path) {
    for file in [PENDING_RESTORE_DIR, RESTORE_INTENT_FILE, JOURNAL_FILE] {
        assert!(!root.join(file).exists(), "{file}");
    }
}

#[test]
fn r391_agent_review_is_bound_to_the_main_window_current_origin_and_one_inspection() {
    let (_tmp, root) = folder();
    let path = root.join("input.taobak");
    let book = Reviews::default();
    let owner = owner();
    let issue = || {
        book.issue(&root, &path, &owner, &owner, manifest())
            .unwrap()
    };
    let preview = issue();
    let token = preview.agent_restore_review.as_deref().unwrap();
    let wire = serde_json::to_value(&preview).unwrap();
    assert_eq!(wire["agentRestoreReview"], token);
    assert_eq!(wire["files"][0]["path"], agent::ARCHIVE);
    assert_eq!(token.len(), 32);
    assert!(!wire.to_string().contains("input.taobak"));
    let take = |who: &Origin| book.take(&root, &path, who, who, Some(token));
    for invalid in [
        Origin {
            main: false,
            ..owner.clone()
        },
        Origin {
            writable: false,
            ..owner.clone()
        },
        Origin {
            unlocked: false,
            ..owner.clone()
        },
    ] {
        assert!(
            book.issue(&root, &path, &invalid, &invalid, manifest())
                .is_err()
        );
        assert!(take(&invalid).is_err());
    }
    let newer = Origin {
        vault_epoch: 8,
        ..owner.clone()
    };
    assert!(
        book.take(&root, &path, &owner, &newer, Some(token))
            .is_err()
    );
    assert!(take(&owner).unwrap().is_some());
    assert!(take(&owner).is_err());
    let a = issue();
    let b = issue();
    assert!(
        book.take(
            &root,
            &path,
            &owner,
            &owner,
            a.agent_restore_review.as_deref()
        )
        .is_err()
    );
    assert!(
        book.take(
            &root,
            &path,
            &owner,
            &owner,
            b.agent_restore_review.as_deref()
        )
        .unwrap()
        .is_some()
    );
    for replacement in [
        Origin {
            generation: "next".into(),
            ..owner.clone()
        },
        Origin {
            instance: "new".into(),
            ..owner.clone()
        },
        newer,
    ] {
        let req = issue();
        assert!(
            book.take(
                &root,
                &path,
                &replacement,
                &replacement,
                req.agent_restore_review.as_deref()
            )
            .is_err()
        );
    }
    let req = issue();
    book.invalidate(&owner).unwrap();
    assert!(
        book.take(
            &root,
            &path,
            &owner,
            &owner,
            req.agent_restore_review.as_deref()
        )
        .is_err()
    );
    let req = issue();
    book.0.lock().unwrap().as_mut().unwrap().expires = Instant::now();
    assert!(
        book.take(
            &root,
            &path,
            &owner,
            &owner,
            req.agent_restore_review.as_deref()
        )
        .is_err()
    );
    no_publication(&root);
}

#[test]
fn r391_full_manifest_and_original_path_survive_a_same_name_archive_substitution() {
    let (tmp, root) = folder();
    let path = archive(&tmp, "a", true);
    let other = archive(&tmp, "b", false);
    let book = Reviews::default();
    let token = ticket(&book, &root, &path);
    let wrong = root.join("other");
    assert!(
        book.take(&wrong, &path, &owner(), &owner(), Some(&token))
            .is_err()
    );
    let token = ticket(&book, &root, &path);
    assert!(
        book.take(&root, &other, &owner(), &owner(), Some(&token))
            .is_err()
    );
    let token = ticket(&book, &root, &path);
    assert!(
        book.stage(&root, &path, None, None, None, &owner(), owner, || Ok(()))
            .is_err()
    );
    fs::copy(&other, &path).unwrap();
    assert_eq!(
        book.stage(
            &root,
            &path,
            None,
            None,
            Some(&token),
            &owner(),
            owner,
            || Ok(())
        )
        .unwrap_err(),
        EXPIRED
    );
    no_publication(&root);
    let mut first = manifest();
    first.add_file("databases/taomni.db".into(), bytes_sha256(b"a"), 1);
    let reviewed = book
        .issue(&root, &path, &owner(), &owner(), first.clone())
        .unwrap();
    let t = book
        .take(
            &root,
            &path,
            &owner(),
            &owner(),
            reviewed.agent_restore_review.as_deref(),
        )
        .unwrap();
    validate_manifest(t.as_ref(), &first).unwrap();
    first.files[1].sha256 = bytes_sha256(b"b");
    assert!(validate_manifest(t.as_ref(), &first).is_err());
}

#[test]
fn r391_legacy_archive_without_agent_keeps_its_original_wire_format_and_restore_mapping() {
    let (tmp, root) = folder();
    let path = archive(&tmp, "legacy", false);
    fs::write(root.join("backups"), b"legacy marker").unwrap();
    let book = Reviews::default();
    let detached = Origin {
        main: false,
        unlocked: false,
        ..owner()
    };
    let inspected = book
        .inspect(&root, &path, None, &detached, || detached.clone())
        .unwrap();
    assert!(inspected.agent_restore_review.is_none());
    assert!(
        serde_json::to_value(&inspected)
            .unwrap()
            .get("agentRestoreReview")
            .is_none()
    );
    let staged = book
        .stage(
            &root,
            &path,
            None,
            None,
            None,
            &detached,
            || detached.clone(),
            || -> Result<()> { panic!("legacy guard") },
        )
        .unwrap();
    assert!(staged.restart_required);
    assert_eq!(staged.manifest, inspected.manifest);
    let pending = root.join(PENDING_RESTORE_DIR);
    assert!(pending.join("databases/taomni.db").exists());
    assert!(!pending.join(agent::ARCHIVE).exists());
    assert_eq!(fs::read(root.join("backups")).unwrap(), b"legacy marker");
}

#[test]
fn r391_commit_guard_rechecks_vault_and_preserves_pending_or_journal_material() {
    let (tmp, root) = folder();
    let path = archive(&tmp, "gate", true);
    let book = Reviews::default();
    let token = ticket(&book, &root, &path);
    let calls = Cell::new(0);
    let result = book.stage(
        &root,
        &path,
        None,
        None,
        Some(&token),
        &owner(),
        owner,
        || {
            let n = calls.get();
            calls.set(n + 1);
            if n == 0 { Ok(()) } else { Err(EXPIRED.into()) }
        },
    );
    assert_eq!(result.unwrap_err(), EXPIRED);
    assert_eq!(calls.get(), 2);
    no_publication(&root);
    assert!(
        book.stage(
            &root,
            &path,
            None,
            None,
            Some(&token),
            &owner(),
            owner,
            || Ok(())
        )
        .is_err()
    );
    let token = ticket(&book, &root, &path);
    let pending = root.join(PENDING_RESTORE_DIR);
    Directory::create(&pending).unwrap();
    fs::write(pending.join("old"), b"keep").unwrap();
    assert!(
        book.stage(
            &root,
            &path,
            None,
            None,
            Some(&token),
            &owner(),
            owner,
            || Ok(())
        )
        .is_err()
    );
    assert_eq!(fs::read(pending.join("old")).unwrap(), b"keep");
    fs::write(root.join(JOURNAL_FILE), b"keep journal").unwrap();
    assert!(book.inspect(&root, &path, None, &owner(), owner).is_err());
    assert_eq!(fs::read(root.join(JOURNAL_FILE)).unwrap(), b"keep journal");
    assert!(!root.join(RESTORE_INTENT_FILE).exists());
}

#[test]
fn r391_safety_preflight_rejects_orphaned_and_linked_files_before_a_new_intent() {
    let (tmp, root) = folder();
    let path = archive(&tmp, "review", true);
    let book = Reviews::default();
    let base = root.join("backups");
    let rolling = base.join("pre_restore_safety_copy");
    let token = ticket(&book, &root, &path);
    assert!(!base.exists());
    Directory::create(&base).unwrap();
    use std::io::Write;
    let directory = Directory::create(&rolling).unwrap();
    let wal = rolling.join(MEMBERS[1]);
    directory
        .create_file(&wal)
        .unwrap()
        .write_all(b"orphan")
        .unwrap();
    assert!(
        book.stage(
            &root,
            &path,
            None,
            None,
            Some(&token),
            &owner(),
            owner,
            || Ok(())
        )
        .is_err()
    );
    no_publication(&root);
    assert_eq!(fs::read(&wal).unwrap(), b"orphan");
    let old = rolling.join(DATABASE);
    directory
        .create_file(&old)
        .unwrap()
        .write_all(b"old")
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&old, fs::Permissions::from_mode(0o660)).unwrap();
        assert_eq!(
            agent::check_safety_copy(&root).unwrap_err(),
            "AGENT_SAFETY_COPY_UNVERIFIED"
        );
        assert_eq!(
            fs::metadata(&old).unwrap().permissions().mode() & 0o777,
            0o660
        );
        no_publication(&root);
        fs::set_permissions(&old, fs::Permissions::from_mode(0o600)).unwrap();
    }
    agent::check_safety_copy(&root).unwrap();
    let link = base.join("other");
    fs::hard_link(&old, &link).unwrap();
    assert!(book.inspect(&root, &path, None, &owner(), owner).is_err());
    no_publication(&root);
    fs::remove_file(&link).unwrap();
    let token = ticket(&book, &root, &path);
    let stage = book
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
    assert!(stage.restart_required);
    assert!(!root.join(DATABASE).exists());
    let intent = fs::read_to_string(root.join(RESTORE_INTENT_FILE)).unwrap();
    assert!(!intent.contains(&token));
    assert!(!intent.contains("agentRestoreReview"));
    assert!(root.join(PENDING_RESTORE_DIR).join(agent::ARCHIVE).exists());
    assert_eq!(fs::read(&old).unwrap(), b"old");
}

#[cfg(unix)]
#[test]
fn r391_preflight_preserves_writable_or_linked_legacy_directories() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let (tmp, root) = folder();
    let parent = root.join("backups");
    let other = tmp.path().join("foreign");
    fs::create_dir(&other).unwrap();
    symlink(&other, &parent).unwrap();
    assert!(agent::check_safety_copy(&root).is_err());
    assert!(fs::read_dir(&other).unwrap().next().is_none());
    fs::remove_file(&parent).unwrap();
    fs::create_dir(&parent).unwrap();
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o777)).unwrap();
    assert_eq!(
        agent::check_safety_copy(&root).unwrap_err(),
        "AGENT_SAFETY_COPY_UNVERIFIED"
    );
    assert_eq!(
        fs::metadata(&parent).unwrap().permissions().mode() & 0o777,
        0o777
    );
}

#[cfg(windows)]
#[path = "windows_review_tests.rs"]
mod windows;

#[test]
fn r391_cancel_releases_only_the_original_review_and_cannot_revoke_a_new_selection() {
    let (_tmp, root) = folder();
    let book = Reviews::default();
    let path = root.join("one.taobak");
    let make = || {
        book.issue(&root, &path, &owner(), &owner(), manifest())
            .unwrap()
            .agent_restore_review
            .unwrap()
    };
    let stale = make();
    let current = make();
    book.withdraw(&owner(), &path, &stale).unwrap();
    book.withdraw(&owner(), &root.join("two.taobak"), &current)
        .unwrap();
    assert!(
        book.withdraw(
            &Origin {
                main: false,
                ..owner()
            },
            &path,
            &current
        )
        .is_err()
    );
    assert_eq!(book.0.lock().unwrap().as_ref().unwrap().token, current);
    book.withdraw(
        &Origin {
            unlocked: false,
            ..owner()
        },
        &path,
        &current,
    )
    .unwrap();
    assert!(
        book.take(&root, &path, &owner(), &owner(), Some(&current))
            .is_err()
    );
    no_publication(&root);
}

#[test]
fn r391_writer_guard_rejects_the_original_epoch_even_after_unlock() {
    let volatile = crate::orchestration::OrchestrationService::open_in_memory("preview").unwrap();
    assert!(
        volatile
            .agent_restore_guard(volatile.vault_epoch())
            .is_err()
    );
    let (_tmp, root) = folder();
    let host =
        crate::orchestration::OrchestrationService::open_persistent(&root, "review").unwrap();
    let epoch = host.vault_epoch();
    drop(host.agent_restore_guard(epoch).unwrap());
    host.on_vault_locked(5000).unwrap();
    assert!(host.agent_restore_guard(epoch).is_err());
    host.on_vault_unlocked();
    assert!(host.agent_restore_guard(epoch).is_err());
    drop(host.agent_restore_guard(host.vault_epoch()).unwrap());
    host.shutdown();
    assert!(host.agent_restore_guard(host.vault_epoch()).is_err());
}

#[test]
fn r391_legacy_archive_preserves_an_unpaired_staging_tree_instead_of_deleting_it() {
    let (tmp, root) = folder();
    let path = archive(&tmp, "plain", false);
    let stage = root.join(PENDING_RESTORE_DIR);
    Directory::create(&stage).unwrap();
    fs::write(stage.join("previous"), b"older material").unwrap();
    let book = Reviews::default();
    assert_eq!(
        book.stage(
            &root,
            &path,
            None,
            None,
            None,
            &owner(),
            owner,
            || -> Result<()> { panic!("not an Agent restore") }
        )
        .unwrap_err(),
        "AGENT_RESTORE_ALREADY_PENDING"
    );
    assert_eq!(fs::read(stage.join("previous")).unwrap(), b"older material");
    assert!(!root.join(RESTORE_INTENT_FILE).exists());
    assert!(!root.join(JOURNAL_FILE).exists());
}

#[test]
fn r1886_archive_identity_and_agent_approval_are_both_checked_before_publication() {
    let (tmp, root) = folder();
    let path = archive(&tmp, "agent", true);
    let book = Reviews::default();
    let inspection = book.inspect(&root, &path, None, &owner(), owner).unwrap();
    let id = inspection.review_id;
    let token = inspection.agent_restore_review.unwrap();
    assert_eq!(id.len(), 64);
    let mismatched = if id.starts_with('0') { "1" } else { "0" }.repeat(64);
    let attempt = |id: &str, approval: Option<&str>| {
        book.stage(
            &root,
            &path,
            None,
            Some(id),
            approval,
            &owner(),
            owner,
            || Ok(()),
        )
    };
    assert_eq!(
        attempt(&mismatched, Some(&token)).unwrap_err(),
        "BACKUP_REVIEW_CHANGED"
    );
    no_publication(&root);
    assert_eq!(attempt(&id, Some(&token)).unwrap_err(), EXPIRED);
    assert!(attempt(&id, None).is_err());
    no_publication(&root);
    let fresh = ticket(&book, &root, &path);
    assert!(attempt(&id, Some(&fresh)).unwrap().restart_required);
    let intent = fs::read_to_string(root.join(RESTORE_INTENT_FILE)).unwrap();
    assert!(!intent.contains("reviewId") && !intent.contains(&fresh));
}

#[test]
fn r1888_mixed_agent_archive_returns_full_receipt_and_excludes_legacy_browser_staging() {
    use crate::backup::{
        legacy_browser,
        restore::{RestoreIntent, mixed_tests},
    };
    let (tmp, root) = folder();
    let src = tmp.path().canonicalize().unwrap().join("mixed");
    Directory::create(&src).unwrap();
    let database = src.join(DATABASE);
    OrchestrationStore::open_in_memory("mixed")
        .unwrap()
        .backup_to_path(&database)
        .unwrap();
    let portable = src.join("portable.json");
    fs::write(&portable, mixed_tests::portable()).unwrap();
    let path = src.join("mixed.taobak");
    pack_staged_archive(
        &[
            StagedFile {
                archive_path: agent::ARCHIVE.into(),
                disk_path: database,
            },
            StagedFile {
                archive_path: legacy_browser::MEMBER.into(),
                disk_path: portable,
            },
        ],
        "0.6.9",
        "custom",
        None,
        &path,
    )
    .unwrap();
    let book = Reviews::default();
    let preview = book.inspect(&root, &path, None, &owner(), owner).unwrap();
    let staged = book
        .stage(
            &root,
            &path,
            None,
            Some(&preview.review_id),
            preview.agent_restore_review.as_deref(),
            &owner(),
            owner,
            || Ok(()),
        )
        .unwrap();
    assert_eq!(staged.manifest, preview.manifest);
    assert_eq!(staged.manifest.files.len(), 2);
    assert!(staged.restart_required);
    let intent: RestoreIntent =
        serde_json::from_slice(&fs::read(root.join(RESTORE_INTENT_FILE)).unwrap()).unwrap();
    assert_eq!(intent.manifest.files.len(), 1);
    assert_eq!(intent.manifest.files[0].path, agent::ARCHIVE);
    assert!(
        root.join(PENDING_RESTORE_DIR)
            .join(agent::ARCHIVE)
            .is_file()
    );
    assert!(!root.join(PENDING_RESTORE_DIR).join("browser").exists());
}

#[path = "resume_review_tests.rs"]
mod resume_tests;
