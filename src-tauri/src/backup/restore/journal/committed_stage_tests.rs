//! Disposable private profiles exercise the restart transaction. Native
//! access, file sharing and concurrent application exits require hosted runs.
use super::*;
use crate::backup::control;
use crate::runtime::generation;
use committed_stage::Stage;

#[path = "legacy_stage_tests.rs"]
mod legacy;

fn stage(profile: &Path) -> PathBuf {
    let pending = profile.join(PENDING_RESTORE_DIR);
    Directory::create(&pending).unwrap();
    let databases = pending.join("databases");
    Directory::create(&databases).unwrap();
    write(&databases.join(DATABASE), b"archive");
    databases
}

fn include(journal: &mut RestoreJournal, profile: &Path, safety: &Path, name: &str) {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        journal.entries.push(RollbackEntry {
            path: profile.join(format!("{name}{suffix}")),
            saved: safety.join(journal.entries.len().to_string()),
            existed: false,
            saved_sha256: None,
        });
    }
}

#[test]
fn r1641_fixed_sets_reject_duplicate_and_partial_roles_without_claiming_mixed_or_uncommitted_data()
{
    let (_temp, profile) = root();
    let (mut journal, _, safety) = backup_set(&profile);
    let observe = |j: &RestoreJournal| Stage::capture(&profile, j, None);
    assert!(observe(&journal).unwrap().is_some());
    journal.committed = false;
    assert!(observe(&journal).unwrap().is_none());
    journal.committed = true;
    journal.plugin_owners.push("other".into());
    assert!(observe(&journal).unwrap().is_none());
    journal.plugin_owners.clear();
    include(&mut journal, &profile, &safety, "notes.db");
    assert!(observe(&journal).unwrap().is_some());
    let last = journal.entries.pop().unwrap();
    assert!(observe(&journal).is_err());
    journal.entries.push(last);
    journal.entries.last_mut().unwrap().path = profile.join("notes.db");
    assert!(observe(&journal).is_err());
    journal.entries.last_mut().unwrap().path = profile.join("settings.json");
    assert!(observe(&journal).unwrap().is_none());
    journal.entries.truncate(4);
    journal.agent_copies = None;
    assert!(observe(&journal).unwrap().is_none());
}

#[test]
fn r1641_unknown_staging_blocks_before_generation_rotation_and_control_consumption() {
    let (_temp, profile) = root();
    let (journal, rolling, safety) = backup_set(&profile);
    write(&profile.join(DATABASE), b"live");
    let databases = stage(&profile);
    let control = profile.join(JOURNAL_FILE);
    control::write_json(&control, &journal).unwrap();
    let original = source::Stamp::capture(&control).unwrap();
    let generation = generation::current(&profile).unwrap();
    for relative in [
        "other-private",
        "databases/notes.db",
        "databases/orchestration.db-shm",
    ] {
        let unexpected = profile.join(PENDING_RESTORE_DIR).join(relative);
        write(&unexpected, b"keep");
        let error = apply_pending_restore(&profile).unwrap_err();
        assert!(error.contains("committed Agent staging cleanup"), "{error}");
        assert!(!error.contains(profile.to_str().unwrap()));
        assert_eq!(fs::read(&unexpected).unwrap(), b"keep");
        original.recheck(&control).unwrap();
        assert_eq!(generation::current(&profile).unwrap(), generation);
        assert!(!safety.join("previous-agent").exists());
        assert_eq!(
            fs::read(rolling.join(DATABASE)).unwrap(),
            b"previous backup"
        );
        fs::remove_file(unexpected).unwrap();
    }
    Directory::create(&databases.join("other")).unwrap();
    assert!(apply_pending_restore(&profile).is_err());
    original.recheck(&control).unwrap();
    assert!(databases.join("other").is_dir());
}

#[test]
fn r1642_an_instruction_requires_every_original_and_the_exact_recorded_inventory() {
    let (_temp, profile) = root();
    let (journal, rolling, _) = backup_set(&profile);
    write(&profile.join(DATABASE), b"live");
    let control = profile.join(JOURNAL_FILE);
    let instruction = profile.join(RESTORE_INTENT_FILE);
    control::write_json(&control, &journal).unwrap();
    let before = generation::current(&profile).unwrap();
    let mut intent = RestoreIntent {
        resumed_staging: None,
        staged_at: 42,
        manifest: manifest(b"archive"),
    };
    let reject = |intent: &RestoreIntent| {
        control::write_json(&instruction, intent).unwrap();
        let first = source::Stamp::capture(&instruction).unwrap();
        let second = source::Stamp::capture(&control).unwrap();
        assert!(
            apply_pending_restore(&profile)
                .unwrap_err()
                .contains("committed Agent staging cleanup")
        );
        first.recheck(&instruction).unwrap();
        second.recheck(&control).unwrap();
        assert_eq!(generation::current(&profile).unwrap(), before);
    };
    reject(&intent);
    let databases = stage(&profile);
    intent.manifest = manifest(b"altered");
    reject(&intent);
    intent.manifest = manifest(b"archive");
    intent.manifest.files[0].size_bytes += 1;
    reject(&intent);
    intent.manifest = manifest(b"archive");
    intent.manifest.files[0].path = "databases/notes.db".into();
    reject(&intent);
    intent.manifest = manifest(b"archive");
    intent.resumed_staging = Some("wrong-original-tree".into());
    reject(&intent);
    intent.resumed_staging = None;
    control::write_json(&instruction, &intent).unwrap();
    apply_pending_restore(&profile).unwrap();
    assert!(!control.exists() && !instruction.exists() && !databases.parent().unwrap().exists());
    assert_eq!(fs::read(profile.join(DATABASE)).unwrap(), b"live");
    assert_eq!(fs::read(rolling.join(DATABASE)).unwrap(), b"live backup");
    let after = generation::current(&profile).unwrap();
    assert_ne!(after, before);
    apply_pending_restore(&profile).unwrap();
    assert_eq!(generation::current(&profile).unwrap(), after);
}

#[test]
fn r1643_an_absence_or_replaced_primary_cannot_turn_into_cleanup_authority() {
    let (_temp, profile) = root();
    let (journal, _, _) = backup_set(&profile);
    let observe = || Stage::capture(&profile, &journal, None).unwrap().unwrap();
    let mut absent = observe();
    let databases = stage(&profile);
    assert!(absent.clear(|| panic!("unexpected staging")).is_err());
    let primary = databases.join(DATABASE);
    let mut changed = observe();
    assert!(
        changed
            .clear(|| {
                fs::rename(&primary, profile.join("original")).unwrap();
                write(&primary, b"archive");
                Ok(())
            })
            .is_err()
    );
    assert_eq!(fs::read(&primary).unwrap(), b"archive");
    assert_eq!(fs::read(profile.join("original")).unwrap(), b"archive");
    let mut later = observe();
    assert!(
        later
            .clear(|| {
                write(&databases.join("new"), b"unrelated");
                Ok(())
            })
            .is_err()
    );
    assert!(primary.is_file() && databases.join("new").is_file());
}

#[cfg(unix)]
#[test]
fn r1643_swapped_parent_symlink_and_hard_link_never_become_a_private_remainder() {
    use std::os::unix::fs::symlink;
    for outer in [false, true] {
        let (_temp, profile) = root();
        let (journal, _, _) = backup_set(&profile);
        let databases = stage(&profile);
        let mut seen = Stage::capture(&profile, &journal, None).unwrap().unwrap();
        let parent = if outer {
            databases.parent().unwrap()
        } else {
            &databases
        };
        let parked = profile.join("original");
        fs::rename(parent, &parked).unwrap();
        Directory::create(parent).unwrap();
        if outer {
            Directory::create(&databases).unwrap();
        }
        let primary = databases.join(DATABASE);
        write(&primary, b"archive");
        seen.clear(|| panic!("changed folder")).unwrap_err();
        assert_eq!(fs::read(&primary).unwrap(), b"archive");
        let alias = profile.join("other");
        fs::hard_link(&primary, &alias).unwrap();
        assert!(Stage::capture(&profile, &journal, None).is_err());
        fs::remove_file(&primary).unwrap();
        symlink(&alias, &primary).unwrap();
        assert!(Stage::capture(&profile, &journal, None).is_err());
        assert_eq!(fs::read(alias).unwrap(), b"archive");
    }
}

#[test]
fn r1644_each_cleanup_interruption_preserves_the_exact_remainder_and_journal() {
    for stop in 0..5 {
        let (_temp, profile) = root();
        let (mut journal, rolling, safety) = backup_set(&profile);
        write(&profile.join(DATABASE), b"live");
        let databases = stage(&profile);
        for name in ["taomni.db", "notes.db"] {
            include(&mut journal, &profile, &safety, name);
            write(&databases.join(name), b"companion");
        }
        let path = profile.join(JOURNAL_FILE);
        control::write_json(&path, &journal).unwrap();
        let original = source::Stamp::capture(&path).unwrap();
        let mut seen = Stage::capture(&profile, &journal, None).unwrap().unwrap();
        let mut count = 0;
        let failure = seen.clear(|| {
            original.recheck(&path)?;
            if count == stop {
                return Err("withdrawn".into());
            }
            count += 1;
            Ok(())
        });
        assert_eq!(failure, Err("withdrawn".into()));
        original.recheck(&path).unwrap();
        assert!(databases.parent().unwrap().is_dir());
        assert_eq!(databases.is_dir(), stop < 4);
        for (index, name) in ["notes.db", "taomni.db", DATABASE].into_iter().enumerate() {
            assert_eq!(databases.join(name).is_file(), index >= stop);
        }
        drop(seen);
        apply_pending_restore(&profile).unwrap();
        assert!(!path.exists() && !databases.parent().unwrap().exists());
        assert_eq!(fs::read(rolling.join(DATABASE)).unwrap(), b"live backup");
        assert_eq!(fs::read(profile.join(DATABASE)).unwrap(), b"live");
    }
}

#[test]
fn r1644_initial_cleanup_without_a_handoff_never_sweeps_an_unobserved_child_or_a_new_instruction() {
    for extra in [false, true] {
        let (_temp, profile) = root();
        let (journal, _, _) = backup_set(&profile);
        let databases = stage(&profile);
        let instruction = profile.join(RESTORE_INTENT_FILE);
        let control = profile.join(JOURNAL_FILE);
        let intent = RestoreIntent {
            resumed_staging: None,
            staged_at: 42,
            manifest: manifest(b"archive"),
        };
        control::write_json(&instruction, &intent).unwrap();
        control::write_json(&control, &journal).unwrap();
        let original = source::Stamp::capture(&control).unwrap();
        let observed = source::Stamp::capture(&instruction).unwrap();
        let staged = Stage::capture(&profile, &journal, Some(&observed)).unwrap();
        fs::remove_file(&instruction).unwrap();
        let unexpected = if extra {
            databases.join("other")
        } else {
            instruction.clone()
        };
        let mut calls = 0;
        let result = committed_stage::clear_initial(
            &profile,
            staged,
            #[cfg(windows)]
            None,
            || {
                calls += 1;
                if calls == 2 {
                    write(&unexpected, b"new");
                }
                original.recheck(&control)?;
                source::Stamp::check_optional(&instruction, None)
            },
        );
        assert!(result.is_err());
        original.recheck(&control).unwrap();
        assert_eq!(fs::read(&unexpected).unwrap(), b"new");
        assert_eq!(fs::read(databases.join(DATABASE)).unwrap(), b"archive");
    }
}

fn commit_three(profile: &Path) -> (RestoreJournal, PathBuf, PathBuf) {
    let (mut journal, _, safety) = backup_set(profile);
    write(&profile.join(DATABASE), b"live");
    let databases = stage(profile);
    let mut archive = manifest(b"archive");
    for name in ["taomni.db", "notes.db"] {
        include(&mut journal, profile, &safety, name);
        write(&databases.join(name), b"companion");
        archive.add_file(format!("databases/{name}"), bytes_sha256(b"companion"), 9);
    }
    let path = profile.join(RESTORE_INTENT_FILE);
    let intent = RestoreIntent {
        resumed_staging: None,
        staged_at: 42,
        manifest: archive,
    };
    control::write_json(&path, &intent).unwrap();
    let original = source::Stamp::capture(&path).unwrap();
    let observed = Stage::capture(profile, &journal, Some(&original))
        .unwrap()
        .unwrap();
    journal.staged_objects_v1 = Some(observed.original_objects(&journal).unwrap());
    assert_eq!(journal.staged_objects_v1.as_ref().unwrap().len(), 5);
    control::write_json(&profile.join(JOURNAL_FILE), &journal).unwrap();
    drop(observed);
    fs::remove_file(path).unwrap();
    (journal, databases, safety)
}

#[test]
fn r1816_new_commits_resume_only_after_a_prefix_of_the_original_five_objects() {
    for stop in 0..=5 {
        let (_temp, profile) = root();
        let (journal, databases, _) = commit_three(&profile);
        let mut seen = Stage::capture(&profile, &journal, None).unwrap().unwrap();
        let mut count = 0;
        let result = seen.clear(|| {
            if count == stop {
                return Err("interrupted".into());
            }
            count += 1;
            Ok(())
        });
        assert_eq!(result.is_ok(), stop == 5);
        assert_eq!(count, stop);
        drop(seen);
        apply_pending_restore(&profile).unwrap();
        assert!(!profile.join(JOURNAL_FILE).exists());
        assert!(!databases.parent().unwrap().exists());
        assert_eq!(fs::read(profile.join(DATABASE)).unwrap(), b"live");
    }
}

#[test]
fn r1817_restart_rejects_wrong_removal_order_and_identical_content_replacements_before_rebinding() {
    for case in 0..6 {
        let (_temp, profile) = root();
        let (_, databases, safety) = commit_three(&profile);
        let path = profile.join(JOURNAL_FILE);
        let original = source::Stamp::capture(&path).unwrap();
        let epoch = generation::current(&profile).unwrap();
        let db = databases.join(DATABASE);
        match case {
            0 => fs::remove_file(&db).unwrap(),
            1 => {
                fs::rename(&db, profile.join("saved")).unwrap();
                write(&db, b"archive");
            }
            2 => {
                fs::remove_file(databases.join("notes.db")).unwrap();
                fs::remove_file(&db).unwrap();
            }
            3 => {
                fs::rename(&databases, profile.join("preserved")).unwrap();
                Directory::create(&databases).unwrap();
            }
            4 => {
                let pending = databases.parent().unwrap();
                fs::rename(pending, profile.join("preserved")).unwrap();
                Directory::create(pending).unwrap();
            }
            _ => fs::write(&db, b"changed").unwrap(),
        }
        let error = apply_pending_restore(&profile).unwrap_err();
        assert!(
            error.contains("committed Agent staging cleanup"),
            "{case} {error}"
        );
        assert!(!error.contains(profile.to_str().unwrap()));
        original.recheck(&path).unwrap();
        assert_eq!(generation::current(&profile).unwrap(), epoch);
        assert!(!safety.join("previous-agent").exists());
        assert!(profile.join(PENDING_RESTORE_DIR).is_dir());
        if case == 1 {
            assert_eq!(fs::read(&db).unwrap(), b"archive");
        }
        if case == 5 {
            assert_eq!(fs::read(&db).unwrap(), b"changed");
        }
    }
}

#[test]
fn r1818_restart_cannot_enroll_a_legacy_set_or_reinterpret_a_malformed_receipt() {
    let (_temp, profile) = root();
    let (mut journal, _, _) = commit_three(&profile);
    let mut doc = serde_json::to_value(&journal).unwrap();
    doc["staged_objects_v1"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<RestoreJournal>(doc).is_err());
    let original = journal.staged_objects_v1.take().unwrap();
    let legacy = Stage::capture(&profile, &journal, None).unwrap().unwrap();
    assert!(legacy.original_objects(&journal).is_err());
    drop(legacy);
    for case in 0..6 {
        let mut changed = original.clone();
        match case {
            0 => {
                changed.pop();
            }
            1 => changed.swap(0, 1),
            2 => changed[1] = changed[0].clone(),
            3 => changed[0] = "A".repeat(64),
            4 => changed[2] = "0".repeat(64),
            _ => changed.push("f".repeat(64)),
        }
        journal.staged_objects_v1 = Some(changed);
        assert!(Stage::capture(&profile, &journal, None).is_err());
    }
    journal.staged_objects_v1 = Some(original);
    journal.committed = false;
    assert!(Stage::capture(&profile, &journal, None).is_err());
    journal.committed = true;
    journal.plugin_owners.push("other".into());
    assert!(Stage::capture(&profile, &journal, None).is_err());
}
