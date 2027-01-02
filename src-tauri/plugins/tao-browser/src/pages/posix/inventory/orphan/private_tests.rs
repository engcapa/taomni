use super::super::{Entry, Inventory, Runtime};
use super::*;
use crate::{
    pages::{contexts::Root, owners},
    runtime::Owner,
};
use sha2::{Digest, Sha256};
use std::{
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
};
const OWNER: &str = ".temporary-owner.json";

fn index(data: &Path) -> Inventory {
    let files = ["taomni_browser", "libcef.so"]
        .into_iter()
        .map(|name| {
            let path = data.join(name);
            fs::write(&path, name).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
            (
                name.to_owned(),
                Entry {
                    executable: name == "taomni_browser",
                    bytes: name.len() as u64,
                    sha256: format!("{:x}", Sha256::digest(name)),
                },
            )
        })
        .collect();
    Inventory {
        schema: 3,
        cef: String::new(),
        platform: String::new(),
        files,
        source: data.to_owned(),
    }
}

fn owner() -> Owner {
    Owner {
        host: Uuid::new_v4(),
        window: Uuid::new_v4(),
        identity: Uuid::new_v4(),
        generation: Uuid::new_v4(),
        surface: Uuid::new_v4(),
        route_revision: 1,
    }
}

fn interrupted(data: &Path) -> PathBuf {
    let owner = owner();
    let root = Root::temporary(data, &owner).unwrap();
    let ticket = root.ticket();
    let context = root.context(&owner, true).unwrap();
    let parent = context.root().parent().unwrap().to_owned();
    assert!(!parent.join(LOCK).exists());
    assert!(recover_with(&parent, || Ok(())).is_err());
    // The engine failed its final Q handshake despite a verified OS exit.
    let runtime = Runtime::stage(&index(data), &context, owner.generation, false).unwrap();
    assert!(parent.join(LOCK).exists());
    runtime.retire().unwrap();
    context.private_engine_reaped();
    context.quarantine();
    drop((context, root));
    assert!(ticket.quarantined());
    assert!(!ticket.available());
    assert!(parent.join(MARKER).exists());
    parent
}

#[test]
fn private_exit_recovery_never_reopens_or_deletes_another_identity() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let regular = Root::claim(&data, &owner()).unwrap();
    fs::write(data.join("cef/state"), b"preserve").unwrap();
    drop(regular);
    let parent = interrupted(&data);
    let proc = data.join("proc");
    fs::create_dir(&proc).unwrap();
    owners::recover(&data, |path| recover_with(path, || inactive(&proc))).unwrap();
    assert!(!parent.exists());
    assert_eq!(fs::read(data.join("cef/state")).unwrap(), b"preserve");
    let _next = Root::claim(&data, &owner()).unwrap();
}

#[test]
fn no_retirement_without_the_exact_execution_and_positive_reap() {
    for mode in [
        "never-started",
        "no-reap",
        "another-execution",
        "not-retired",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().canonicalize().unwrap();
        let owner = owner();
        let root = Root::temporary(&data, &owner).unwrap();
        let context = root.context(&owner, true).unwrap();
        let parent = context.root().parent().unwrap().to_owned();
        let marker = parent.join(MARKER);
        let original = fs::read(&marker).unwrap();
        match mode {
            "never-started" => context.private_engine_reaped(),
            "no-reap" => Runtime::stage(&index(&data), &context, owner.generation, false)
                .unwrap()
                .retire()
                .unwrap(),
            "another-execution" => {
                Runtime::stage(&index(&data), &context, owner.generation, false)
                    .unwrap()
                    .retire()
                    .unwrap();
                root.context(&owner, true).unwrap().private_engine_reaped();
            }
            "not-retired" => {
                let _runtime =
                    Runtime::stage(&index(&data), &context, owner.generation, false).unwrap();
                context.private_engine_reaped();
            }
            _ => unreachable!(),
        }
        context.quarantine();
        drop((context, root));
        assert_eq!(fs::read(&marker).unwrap(), original, "{mode}");
        assert!(recover_with(&parent, || Ok(())).is_err(), "{mode}");
        assert!(parent.join(OWNER).is_file());
        assert_eq!(fs::read(&marker).unwrap(), original);
    }
}

#[test]
fn a_successful_private_exit_leaves_no_additional_state() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let owner = owner();
    let root = Root::temporary(&data, &owner).unwrap();
    let ticket = root.ticket();
    let context = root.context(&owner, true).unwrap();
    let parent = context.root().parent().unwrap().to_owned();
    let receipt = fs::read(parent.join(OWNER)).unwrap();
    let runtime = Runtime::stage(&index(&data), &context, owner.generation, true).unwrap();
    runtime.retire().unwrap();
    context.private_engine_reaped();
    assert_eq!(fs::read(parent.join(OWNER)).unwrap(), receipt);
    assert_eq!(fs::read(parent.join(MARKER)).unwrap().len(), 36);
    drop((context, root));
    assert!(ticket.released());
    assert!(!parent.exists());
}

#[test]
fn a_live_writer_busy_process_or_unavailable_census_preserves_the_quarantine() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let parent = interrupted(&data);
    let marker = parent.join(MARKER);
    let proof = fs::read(&marker).unwrap();
    let locked = file(&marker, 1024).unwrap();
    locked.try_lock().unwrap();
    assert!(recover_with(&parent, || panic!("census preceded writer lock")).is_err());
    drop(locked);
    let proc = data.join("proc");
    assert!(recover_with(&parent, || inactive(&proc)).is_err());
    let task = proc.join("312");
    fs::create_dir_all(&task).unwrap();
    fs::write(task.join("comm"), "Worker\n").unwrap();
    symlink("/old/taomni_browser (deleted)", task.join("exe")).unwrap();
    assert!(recover_with(&parent, || inactive(&proc)).is_err());
    assert_eq!(fs::read(&marker).unwrap(), proof);
    fs::remove_dir_all(&task).unwrap();
    recover_with(&parent, || inactive(&proc)).unwrap();
    assert!(!parent.exists());
}

#[test]
fn substituted_owner_marker_or_cef_directory_during_the_census_stays_quarantined() {
    for changed in [
        OWNER,
        MARKER,
        "cef",
        "generation",
        "mode",
        "unknown",
        "runtime",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().canonicalize().unwrap();
        let parent = interrupted(&data);
        let marker = parent.join(MARKER);
        let original = fs::read(&marker).unwrap();
        let mut scanned = false;
        let result = recover_with(&parent, || {
            scanned = true;
            let item = parent.join(changed);
            let old = data.join("saved");
            match changed {
                OWNER | MARKER => {
                    fs::rename(&item, &old)?;
                    fs::copy(&old, &item)?;
                }
                "cef" => {
                    fs::rename(&item, &old)?;
                    fs::create_dir(&item)?;
                    fs::set_permissions(&item, fs::Permissions::from_mode(0o700))?;
                }
                "generation" => {
                    let owner = parent.join(OWNER);
                    let mut value =
                        serde_json::from_slice::<serde_json::Value>(&fs::read(&owner)?)?;
                    value["generation"] = serde_json::Value::String(Uuid::new_v4().to_string());
                    fs::write(&owner, serde_json::to_vec(&value)?)?;
                }
                "mode" => fs::set_permissions(&marker, fs::Permissions::from_mode(0o640))?,
                "unknown" => fs::write(parent.join(".v2-cache"), "hold")?,
                "runtime" => fs::create_dir(parent.join(format!("{RUNTIME}{}", Uuid::new_v4())))?,
                _ => unreachable!(),
            }
            Ok(())
        });
        assert!(scanned && result.is_err(), "{changed}");
        assert_eq!(fs::read(&marker).unwrap(), original, "{changed}");
        assert!(parent.join(OWNER).is_file());
    }
}

#[test]
fn unverified_private_content_and_partial_or_spliced_receipts_are_preserved() {
    for kind in [
        "linked",
        "redirect",
        "partial",
        "other",
        "same-bytes",
        "borrowed",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().canonicalize().unwrap();
        let parent = interrupted(&data);
        let marker = parent.join(MARKER);
        let user = data.join("ordinary");
        fs::write(&user, "mine").unwrap();
        match kind {
            "linked" => fs::hard_link(&user, parent.join("cef/link")).unwrap(),
            "redirect" => symlink(&user, parent.join("cef/link")).unwrap(),
            "partial" => fs::write(&marker, &fs::read(&marker).unwrap()[..60]).unwrap(),
            "other" => {
                let second = interrupted(&data);
                fs::copy(second.join(MARKER), &marker).unwrap();
            }
            "same-bytes" => {
                fs::rename(&marker, data.join("old")).unwrap();
                fs::copy(data.join("old"), &marker).unwrap();
            }
            "borrowed" => fs::write(parent.join(".v2-cache"), "foreign").unwrap(),
            _ => unreachable!(),
        }
        let before = fs::read(&marker).unwrap();
        assert!(recover_with(&parent, || Ok(())).is_err(), "{kind}");
        assert_eq!(fs::read(&marker).unwrap(), before);
        assert_eq!(fs::read(&user).unwrap(), b"mine");
        assert!(parent.join(OWNER).is_file());
    }
}

#[test]
fn replacing_the_root_after_the_last_census_does_not_authorize_cleanup() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap();
    let parent = interrupted(&data);
    let marker = parent.join(MARKER);
    let locked = file(&marker, 1024).unwrap();
    locked.try_lock().unwrap();
    let contents = fs::read(&marker).unwrap();
    let (nonce, suffix) = contents.split_at(36);
    let receipt = Receipt::verify(
        &parent,
        &locked,
        Uuid::try_parse_ascii(nonce).unwrap(),
        suffix,
    )
    .unwrap();
    fs::remove_file(marker).unwrap();
    let root = parent.join("cef");
    fs::rename(&root, data.join("previous")).unwrap();
    fs::create_dir(&root).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    let unrelated = root.join("other-identity");
    fs::write(&unrelated, "retain").unwrap();
    assert!(receipt.clean(&parent).is_err());
    assert_eq!(fs::read(unrelated).unwrap(), b"retain");
    assert!(parent.join(OWNER).is_file());
    assert!(!parent.join(".closed-owner.json").exists());
}

#[test]
fn a_disappearing_task_requires_an_entire_new_census() {
    for late_engine in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let task = dir.path().join("123");
        fs::create_dir(&task).unwrap();
        fs::write(task.join("comm"), "Worker\n").unwrap();
        let mut polls = 0;
        let scan = scan_until_stable(dir.path(), |_| {
            polls += 1;
            fs::remove_dir_all(&task).unwrap();
            if late_engine {
                let new = dir.path().join("456");
                fs::create_dir(&new).unwrap();
                fs::write(new.join("comm"), "Worker\n").unwrap();
                symlink("/installed/taomni_browser", new.join("exe")).unwrap();
            }
        });
        assert_eq!(polls, 1);
        assert_eq!(scan.is_ok(), !late_engine);
    }
}

#[test]
fn pid_reuse_and_unresolved_images_are_never_treated_as_departures() {
    for replace in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let task = dir.path().join("123");
        fs::create_dir(&task).unwrap();
        fs::write(task.join("comm"), "Worker\n").unwrap();
        let mut polls = 0;
        let scan = scan_until_stable(dir.path(), |_| {
            polls += 1;
            if replace {
                fs::rename(&task, dir.path().join("stale")).unwrap();
                fs::create_dir(&task).unwrap();
                fs::write(task.join("comm"), "Unrelated\n").unwrap();
                symlink("/usr/bin/other", task.join("exe")).unwrap();
            }
        });
        assert!(scan.is_err());
        assert!((1..=20).contains(&polls));
        if replace {
            assert_eq!(polls, 1);
        }
    }
}

#[test]
fn repeated_departures_share_one_small_rescan_budget() {
    let dir = tempfile::tempdir().unwrap();
    let task = |n: usize| dir.path().join(n.to_string());
    let create = |n| {
        fs::create_dir(task(n)).unwrap();
        fs::write(task(n).join("comm"), "Worker\n").unwrap();
    };
    let mut pid = 100;
    create(pid);
    let scan = scan_until_stable(dir.path(), |_| {
        fs::remove_dir_all(task(pid)).unwrap();
        pid += 1;
        assert!(pid <= 120);
        create(pid);
    });
    assert!(scan.is_err());
    assert!(pid > 100);
    assert!(task(pid).exists());
}
