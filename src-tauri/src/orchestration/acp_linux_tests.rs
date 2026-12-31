use super::*;
use sha2::{Digest, Sha256};
use std::os::fd::AsRawFd;
use std::{
    cell::Cell,
    fs::{self, Permissions},
    io::{Read, Write},
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
};
use tempfile::TempDir;

fn sample(dir: &TempDir, name: &str, bytes: &[u8]) -> (PathBuf, String) {
    let path = dir.path().canonicalize().unwrap().join(name);
    fs::write(&path, bytes).unwrap();
    fs::set_permissions(&path, Permissions::from_mode(0o700)).unwrap();
    (path, hex::encode(Sha256::digest(bytes)))
}

#[test]
fn r941_either_program_replacement_invalidates_the_original_but_cannot_edit_its_copy() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = b"version 1";
    for name in ["peer", "cli"] {
        let (path, hash) = sample(&dir, name, bytes);
        let sealed = capture(&path, &hash, &|| true).unwrap();
        assert!(sealed.current(&path));
        assert!(sealed.contents().write_all(b"replace").is_err());
        let (other, _) = sample(&dir, "other", bytes);
        fs::rename(other, &path).unwrap();
        assert!(!sealed.current(&path));
        fs::write(path, b"version 2").unwrap();
        let mut copy = Vec::new();
        sealed.contents().read_to_end(&mut copy).unwrap();
        assert_eq!(copy, bytes);
    }
}

#[test]
fn r941_deny_noncanonical_repeated_or_changed_binaries_and_late_revocation() {
    let dir = tempfile::tempdir().unwrap();
    let (path, hash) = sample(&dir, "peer", &vec![3; 160 * 1024]);
    assert!(capture(&path, &"0".repeat(64), &|| true).is_err());
    let alias = path.with_file_name("other");
    symlink(&path, &alias).unwrap();
    assert!(capture(&alias, &hash, &|| true).is_err());
    fs::remove_file(&alias).unwrap();
    fs::hard_link(&path, &alias).unwrap();
    assert!(capture(&path, &hash, &|| true).is_err());
    fs::remove_file(alias).unwrap();
    let calls = Cell::new(0);
    assert!(
        capture(&path, &hash, &|| {
            calls.set(calls.get() + 1);
            calls.get() < 3
        })
        .is_err()
    );
    assert_eq!(calls.get(), 3);
    fs::set_permissions(&path, Permissions::from_mode(0o600)).unwrap();
    assert!(capture(&path, &hash, &|| true).is_err());
}

#[test]
fn r941_linux_text_command_has_no_profile_worktree_cli_lease_network_broker_or_user_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let (one, a) = sample(&dir, "host-cli", b"host command");
    let (two, b) = sample(&dir, "host-peer", b"provider");
    let pair = Pair {
        cli: capture(&one, &a, &|| true).unwrap(),
        worker: capture(&two, &b, &|| true).unwrap(),
    };
    let mounted = [
        (pair.cli.contents().as_raw_fd(), CLI),
        (pair.worker.contents().as_raw_fd(), WORKER),
    ];
    let (planned, original) = pair.command(&b);
    assert!(original.cli.current(&one) && original.worker.current(&two));
    let cmd = planned.as_std();
    assert_eq!(cmd.get_program(), linux_sandbox::BWRAP);
    assert_eq!(cmd.get_current_dir(), Some(Path::new("/")));
    assert_eq!(cmd.get_envs().count(), 0);
    let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
    for flag in [
        "--die-with-parent",
        "--unshare-all",
        "--unshare-user",
        "--unshare-pid",
        "--disable-userns",
        "--new-session",
        "--clearenv",
    ] {
        assert!(args.contains(&flag), "{flag}");
    }
    assert_eq!(args.iter().filter(|s| **s == "--ro-bind-data").count(), 2);
    for (fd, name) in mounted {
        assert!(args.windows(5).any(|a| a
            == [
                "--perms",
                "0500",
                "--ro-bind-data",
                fd.to_string().as_str(),
                name
            ]));
    }
    for value in [
        "--share-net",
        "--bind",
        "/workspace",
        "/etc/ssl",
        "/usr",
        "/usr/bin",
        "/etc/resolv.conf",
        "/bin",
    ] {
        assert!(!args.contains(&value));
    }
    assert!(
        !args
            .iter()
            .any(|a| a.contains("TAOMNI_") || a.contains(dir.path().to_str().unwrap()))
    );
    assert!(args.ends_with(&[
        "--",
        CLI,
        "--taomni-verified-worker-v1",
        "acp-v2",
        &b,
        "--acp"
    ]));
}
