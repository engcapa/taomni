use super::*;

fn original() -> Identity {
    let file = Node {
        device: 123,
        inode: 7,
        mode: libc::S_IFREG | 0o755,
        uid: 1000,
        gid: 1000,
        size: 400,
        links: 1,
        changed: (100, 7),
    };
    Identity {
        directory: Node {
            mode: libc::S_IFDIR | 0o755,
            inode: 8,
            links: 2,
            ..file.clone()
        },
        file,
    }
}

#[test]
fn r1171_linux_cli_distinguishes_read_only_media_from_a_noexec_mount() {
    let id = original();
    for flags in [
        StatVfsMountFlags::empty(),
        StatVfsMountFlags::RDONLY,
        StatVfsMountFlags::NOSUID | StatVfsMountFlags::NODEV,
    ] {
        assert_eq!(id.ready(flags, Ok(())), Ok(()));
        for access in [Ok(()), Err(rustix::io::Errno::ACCESS)] {
            assert_eq!(
                id.ready(flags | StatVfsMountFlags::NOEXEC, access),
                Err(Problem::NoExec)
            );
        }
    }
}

#[test]
fn r1171_linux_cli_requires_mode_and_effective_access_even_if_the_other_check_succeeds() {
    let empty = StatVfsMountFlags::empty();
    let mut id = original();
    assert_eq!(
        id.ready(empty, Err(rustix::io::Errno::ACCESS)),
        Err(Problem::Access)
    );
    assert_eq!(
        id.ready(empty, Err(rustix::io::Errno::NOSYS)),
        Err(Problem::Unknown)
    );
    id.file.mode = libc::S_IFREG | 0o600;
    assert_eq!(id.ready(empty, Ok(())), Err(Problem::Access));
}

#[test]
fn r1171_linux_cli_checks_both_owners_and_rejects_writable_or_nonordinary_objects() {
    for uid in [0, 1000] {
        let mut id = original();
        id.file.uid = uid;
        assert!(id.verify(1000).is_ok());
        id.directory.uid = 0;
        assert!(id.verify(1000).is_ok());
    }
    let original = original();
    for mode in [0o002, 0o020, 0o2000, 0o4000] {
        let mut id = original.clone();
        id.file.mode |= mode;
        assert_eq!(id.verify(1000), Err(Problem::Unsafe));
    }
    for mode in [libc::S_IFLNK, libc::S_IFDIR, libc::S_IFIFO, libc::S_IFSOCK] {
        let mut id = original.clone();
        id.file.mode = mode | 0o755;
        assert_eq!(id.verify(1000), Err(Problem::Unsafe));
    }
    for change in [
        |id: &mut Identity| id.directory.uid += 1,
        |id: &mut Identity| id.file.uid += 1,
        |id: &mut Identity| id.directory.mode |= 0o002,
        |id: &mut Identity| id.directory.mode |= 0o020,
        |id: &mut Identity| id.directory.mode = libc::S_IFREG | 0o755,
        |id: &mut Identity| id.file.links += 1,
        |id: &mut Identity| id.file.size = 0,
        |id: &mut Identity| id.file.size = 256 * 1024 * 1024 + 1,
    ] {
        let mut id = original.clone();
        change(&mut id);
        assert_eq!(id.verify(1000), Err(Problem::Unsafe));
    }
}

fn sibling() -> CliBinaryResolution {
    CliBinaryResolution {
        path: "/opt/taomni/bin/taomni-cli".into(),
        core_version: env!("CARGO_PKG_VERSION").into(),
        is_bundled_sibling: true,
        appimage_ephemeral_mount: false,
    }
}

#[test]
fn r1171_linux_cli_diagnostics_do_not_expose_an_unusable_path_or_enable_comparison() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("bin");
    let cli = sibling();
    let mut revisions = std::collections::HashSet::new();
    for (failure, code) in [
        (Problem::NoExec, "noExec"),
        (Problem::Access, "access"),
        (Problem::Unsafe, "unsafe"),
        (Problem::Changed, "changed"),
        (Problem::Unknown, "unknown"),
    ] {
        let result = review(&dir, Some(&cli), "g", 1, Err(failure));
        assert_eq!(result.state, "missing");
        assert!(result.path.is_none() && result.compatibility.is_none());
        assert!(revisions.insert(result.revision.clone()));
        let reply = serde_json::to_value(result).unwrap();
        assert_eq!(reply["executionIssue"], code);
        assert!(!reply.to_string().contains("/opt/"));
        assert!(reply.get("identity").is_none());
    }
    assert!(!dir.exists());
}

#[test]
fn r1171_linux_cli_review_revision_changes_with_file_parent_epoch_or_eligibility() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("bin");
    let mut cli = sibling();
    let current = || review(&dir, Some(&cli), "g", 1, Ok(original()));
    let first = current();
    assert!(first.execution_issue.is_none());
    assert_eq!(first.state, "available");
    assert!(
        serde_json::to_value(&first)
            .unwrap()
            .get("identity")
            .is_none()
    );
    assert_eq!(first.revision, current().revision);
    let rev = |id| review(&dir, Some(&cli), "g", 1, Ok(id)).revision;
    for change in [
        |id: &mut Identity| id.directory.inode += 1,
        |id: &mut Identity| id.file.inode += 1,
        |id: &mut Identity| id.file.changed.1 += 1,
        |id: &mut Identity| id.file.device += 1,
        |id: &mut Identity| id.directory.changed.0 += 1,
    ] {
        let mut replaced = original();
        change(&mut replaced);
        assert_ne!(first.revision, rev(replaced));
    }
    assert_ne!(
        first.revision,
        review(&dir, Some(&cli), "g", 2, Ok(original())).revision
    );
    assert_ne!(
        first.revision,
        review(&dir, Some(&cli), "g", 1, Err(Problem::Access)).revision
    );
    cli.appimage_ephemeral_mount = true;
    assert_eq!(
        review(&dir, Some(&cli), "g", 1, Ok(original())).state,
        "temporary"
    );
    assert!(!dir.exists());
}

#[test]
#[ignore = "Hosted only. Requires an executable scratch volume and a noexec /dev/shm."]
fn hosted_linux_companion_permissions_mount_replacement_and_shortcut_removal() {
    use super::super::{install_user_shim, runnable_cli, uninstall_user_shim};
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;
    let source = PathBuf::from(std::env::var_os("TAOMNI_QA_CLI").expect("hosted companion"));
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let core = root.join("taomni");
    let bin = root.join("taomni-cli");
    let profile = tempfile::tempdir().unwrap();
    let shim_dir = profile.path().join("bin");
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    fs::copy(&source, &bin).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    let cli = runnable_cli(&core).unwrap();
    let current = || review(&shim_dir, Some(&cli), "g", 1, inspect(&bin));
    let before = current();
    assert_eq!(before.state, "available");
    let measure = |review| super::super::payload::measure(review, || Ok(()), current);
    let payload = serde_json::to_value(measure(current()).unwrap()).unwrap();
    let expected = hex::encode(Sha256::digest(fs::read(&source).unwrap()));
    assert_eq!(payload["artifact"]["sha256"], expected);
    assert_eq!(
        payload["artifact"]["bytes"],
        fs::metadata(&source).unwrap().len()
    );
    assert!(!shim_dir.exists());
    let pinned_before_copy = current();
    let other = root.join("next");
    fs::copy(&bin, &other).unwrap();
    fs::rename(&other, &bin).unwrap();
    assert_ne!(before.revision, current().revision);
    assert!(measure(pinned_before_copy).is_err());
    assert_eq!(
        serde_json::to_value(measure(current()).unwrap()).unwrap()["artifact"],
        payload["artifact"]
    );
    let previous = current();
    let altered = fs::OpenOptions::new().append(true).open(&bin).unwrap();
    std::io::Write::write_all(&mut &altered, b"modified").unwrap();
    drop(altered);
    assert!(measure(previous).is_err());
    assert_ne!(
        serde_json::to_value(measure(current()).unwrap()).unwrap()["artifact"]["sha256"],
        expected
    );
    fs::copy(&source, &bin).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    let pinned = current();
    let checks = std::cell::Cell::new(0);
    assert!(
        super::super::publish_user_shim(&shim_dir, &bin, || {
            checks.set(checks.get() + 1);
            if checks.get() == 4 {
                fs::set_permissions(&bin, fs::Permissions::from_mode(0o644)).unwrap();
            }
            pinned.identity.as_ref() == inspect(&bin).ok().as_ref()
        })
        .is_err()
    );
    assert_eq!(checks.get(), 4);
    assert!(!shim_dir.join("taomni-cli").exists());
    assert_eq!(current().state, "stale");
    assert!(uninstall_user_shim(&shim_dir.join("taomni-cli")).unwrap());
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    let shim = install_user_shim(&shim_dir, &bin).unwrap();
    assert_eq!(current().state, "installed");
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(runnable_cli(&core).is_err());
    assert_eq!(current().execution_issue, Some("access"));
    assert!(measure(current()).is_err());
    assert_eq!(current().state, "stale");
    assert!(uninstall_user_shim(&shim).unwrap());
    assert!(bin.is_file());
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o777)).unwrap();
    assert_eq!(inspect(&bin), Err(Problem::Unsafe));
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    fs::hard_link(&bin, &other).unwrap();
    assert_eq!(inspect(&bin), Err(Problem::Unsafe));
    fs::remove_file(&bin).unwrap();
    symlink(&other, &bin).unwrap();
    assert!(runnable_cli(&core).is_err());
    assert_eq!(observation(&core, None), Some(Err(Problem::Unsafe)));
    let mount = tempfile::tempdir_in("/dev/shm").unwrap();
    let denied = mount.path().join("taomni-cli");
    fs::set_permissions(mount.path(), fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(&denied, b"not executed").unwrap();
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(inspect(&denied), Err(Problem::NoExec));
}

fn inspected(dir: &Path) -> CliReview {
    review(
        dir,
        Some(&sibling()),
        "original generation",
        1,
        Ok(original()),
    )
}

#[test]
fn r1181_only_an_explicit_measurement_returns_the_original_siblings_digest() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("bin");
    let snapshot = || inspected(&dir);
    let mut expected = serde_json::to_value(snapshot()).unwrap();
    assert!(expected.get("artifact").is_none());
    let locked = std::sync::Mutex::new(());
    let reply = super::super::payload::check(
        snapshot(),
        || Ok(locked.try_lock().unwrap()),
        || {
            assert!(locked.try_lock().is_err());
            snapshot()
        },
        |path, id, current| {
            assert_eq!(path, sibling().path);
            assert_eq!(id, &original());
            current()?;
            assert!(locked.try_lock().is_ok());
            Ok(("a".repeat(64), 400))
        },
    )
    .unwrap();
    expected["artifact"] = serde_json::json!({ "sha256": "a".repeat(64), "bytes": 400 });
    assert_eq!(serde_json::to_value(reply).unwrap(), expected);
    assert!(!expected.to_string().contains("original generation"));
    assert!(!dir.exists());
}

#[test]
fn r1181_revocation_before_during_or_after_the_read_discards_the_result() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("bin");
    for revoked in 0..=2 {
        let step = std::cell::Cell::new(0);
        let result = super::super::payload::check(
            inspected(&dir),
            || {
                let n = step.get();
                step.set(n + 1);
                if revoked == n {
                    Err(super::super::conflict())
                } else {
                    Ok(())
                }
            },
            || panic!("publishing with a stale epoch"),
            |_, _, current| {
                assert_ne!(revoked, 0);
                current()?;
                Ok(("b".repeat(64), 400))
            },
        );
        assert!(result.is_err());
        assert_eq!(step.get(), revoked + 1);
    }
}

#[test]
fn r1181_an_ineligible_or_missing_sibling_cannot_start_a_read() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("bin");
    for denied in [
        review(&dir, Some(&sibling()), "g", 1, Err(Problem::Access)),
        review(&dir, Some(&sibling()), "g", 1, Err(Problem::NoExec)),
        review(&dir, None, "g", 1, Ok(original())),
        super::super::review(&dir, Some(&sibling()), "g", 1),
    ] {
        assert!(
            super::super::payload::check(
                denied,
                || Ok(()),
                || unreachable!(),
                |_, _, _| unreachable!()
            )
            .is_err()
        );
    }
}

#[test]
fn r1181_replacement_or_ownership_changes_cancel_a_complete_measurement() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("bin");
    for change in [
        |v: &mut CliReview| v.identity.as_mut().unwrap().file.inode += 1,
        |v: &mut CliReview| v.identity.as_mut().unwrap().directory.inode += 1,
        |v: &mut CliReview| v.revision = "c".repeat(64),
        |v: &mut CliReview| v.path = Some("/other/taomni-cli".into()),
        |v: &mut CliReview| v.shim = "/new/profile/taomni-cli".into(),
        |v: &mut CliReview| v.state = "installed",
        |v: &mut CliReview| v.execution_issue = Some("changed"),
    ] {
        let mut next = inspected(&dir);
        change(&mut next);
        assert!(
            super::super::payload::check(
                inspected(&dir),
                || Ok(()),
                || next,
                |_, _, _| Ok(("a".repeat(64), 400)),
            )
            .is_err()
        );
    }
}

#[test]
fn r1181_neither_short_reads_nor_unexpected_digests_can_reach_the_owner() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("bin");
    let snapshot = || inspected(&dir);
    for result in [
        Ok(("a".repeat(64), 399)),
        Ok(("a".repeat(64), 401)),
        Ok(("A".repeat(64), 400)),
        Ok(("z".repeat(64), 400)),
        Ok(("0".repeat(63), 400)),
        Err(super::super::unavailable()),
    ] {
        assert!(
            super::super::payload::check(snapshot(), || Ok(()), snapshot, |_, _, _| result)
                .is_err()
        );
    }
}
