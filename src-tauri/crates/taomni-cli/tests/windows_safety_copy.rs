#![cfg(windows)]
//! Only the Windows workflow runs this against a disposable profile.
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use taomni_profile_locks::windows_private_files::{
    PrivateSqliteDirectory, create_sqlite_directory, read_private, write_private_atomic,
};

struct Profile(PathBuf);

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(profile: &Path, scope: Option<&str>, token: Option<&str>, exit: i32) -> Value {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_taomni-cli"));
    cmd.args(["orchestration", "profile-privacy"]);
    if let Some(flag) = scope {
        cmd.arg(flag);
    }
    cmd.arg("--profile-dir").arg(profile);
    if let Some(review) = token {
        cmd.args(["--confirm-review", review]);
    }
    let result = cmd.arg("--json").stdin(Stdio::null()).output().unwrap();
    assert_eq!(result.status.code(), Some(exit));
    assert!(result.stderr.is_empty());
    let value: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(value["ok"], exit == 0);
    let raw = value.to_string();
    for hidden in [
        "taomni-copy-",
        "private-test",
        "S-1-",
        "notes.db",
        "vault.db",
        "restore_intent.json",
        "other.db",
    ] {
        assert!(!raw.contains(hidden));
    }
    value
}

#[test]
#[ignore = "Windows CLI, icacls and isolated NTFS profile on a hosted runner"]
fn windows_cli_applies_only_the_fresh_agent_safety_review() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let path = std::env::temp_dir().join(format!("taomni-copy-{}", uuid::Uuid::new_v4()));
    create_sqlite_directory(&path).unwrap();
    let profile = Profile(path);
    let root = &profile.0;
    for name in [
        "taomni.db",
        "vault.db",
        "notes.db",
        ".profile-use.lock",
        "orchestration.writer.lock",
        "orchestration.db",
    ] {
        write_private_atomic(&root.join(name), b"private-test", false).unwrap();
    }
    let backups = root.join("backups");
    let rolling = backups.join("pre_restore_safety_copy");
    create_sqlite_directory(&backups).unwrap();
    create_sqlite_directory(&rolling).unwrap();
    let old = rolling.join("orchestration.db");
    let other = rolling.join("other.db");
    write_private_atomic(&old, b"private-test", false).unwrap();
    write_private_atomic(&other, b"unrelated", false).unwrap();
    let grant = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
    for path in [&old, &rolling, &backups] {
        assert!(
            Command::new(&grant)
                .arg(path)
                .args(["/grant", "*S-1-1-0:R"])
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    let scope = Some("--agent-safety-copy");
    let normal = run(root, None, None, 0);
    let first = run(root, scope, None, 0);
    assert_eq!(first["applied"], false);
    assert_eq!(first["scope"], "agent-safety-copy");
    assert_eq!(first["changeBackupsDirectory"], true);
    assert_eq!(first["changeSafetyDirectory"], true);
    assert_eq!(first["liveDatabase"], true);
    assert_eq!(first["stagedIntent"], false);
    assert_eq!(
        first["changeFiles"],
        serde_json::json!(["orchestration.db"])
    );
    assert_ne!(first["review"], normal["review"]);
    assert_eq!(
        run(root, scope, normal["review"].as_str(), 4)["error"]["code"],
        "PROFILE_REVIEW_CHANGED"
    );
    let held = fs::File::open(&old).unwrap();
    assert_eq!(
        run(root, scope, None, 3)["error"]["code"],
        "AGENT_SAFETY_COPY_UNSAFE_OR_BUSY"
    );
    drop(held);
    fs::write(&old, b"new private-test").unwrap();
    run(root, scope, first["review"].as_str(), 4);
    assert!(read_private(&old, 128).is_err());
    let current = run(root, scope, None, 0);
    let applied = run(root, scope, current["review"].as_str(), 0);
    assert_eq!(applied["review"], current["review"]);
    assert_eq!(applied["applied"], true);
    let complete = run(root, scope, None, 0);
    assert_eq!(complete["changeFiles"], serde_json::json!([]));
    assert_eq!(complete["changeBackupsDirectory"], false);
    assert_eq!(complete["changeSafetyDirectory"], false);
    run(root, scope, current["review"].as_str(), 4);
    assert!(PrivateSqliteDirectory::open(&backups).is_ok());
    assert!(PrivateSqliteDirectory::open(&rolling).is_ok());
    assert_eq!(read_private(&old, 128).unwrap(), b"new private-test");
    assert_eq!(
        read_private(&root.join("orchestration.db"), 128).unwrap(),
        b"private-test"
    );
    assert_eq!(read_private(&other, 128).unwrap(), b"unrelated");
    let path = root.clone();
    drop(profile);
    assert!(!path.try_exists().unwrap());
}

#[test]
#[ignore = "Windows CLI, icacls and isolated NTFS profile on a hosted runner"]
fn windows_cli_ordinary_review_rejects_scope_switch_and_new_private_companions() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let path = std::env::temp_dir().join(format!("taomni-copy-{}", uuid::Uuid::new_v4()));
    create_sqlite_directory(&path).unwrap();
    let profile = Profile(path);
    let root = &profile.0;
    let db = root.join("orchestration.db");
    for name in [
        "taomni.db",
        "notes.db",
        "vault.db",
        "orchestration.db",
        "other.db",
    ] {
        write_private_atomic(&root.join(name), b"private-test", false).unwrap();
    }
    let grant = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
    assert!(
        Command::new(grant)
            .arg(&db)
            .args(["/grant", "*S-1-1-0:R"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let first = run(root, None, None, 0);
    let expected = first["review"].as_str().unwrap();
    assert_eq!(first["files"], serde_json::json!(["orchestration.db"]));
    assert_eq!(first["includesProfileRoot"], false);
    assert_eq!(first["applied"], false);
    assert!(read_private(&db, 128).is_err());
    assert_eq!(run(root, None, None, 0), first);
    let scope = Some("--include-profile-root");
    let extra = run(root, scope, None, 0);
    assert_eq!(extra["includesProfileRoot"], true);
    assert_eq!(extra["changesProfileRoot"], false);
    assert_eq!(extra["files"], first["files"]);
    assert_ne!(extra["review"], first["review"]);
    assert_eq!(
        run(root, scope, Some(expected), 4)["error"]["code"],
        "PROFILE_REVIEW_CHANGED"
    );
    let wal = root.join("orchestration.db-wal");
    write_private_atomic(&wal, b"private-test-wal", false).unwrap();
    assert_eq!(
        run(root, None, Some(expected), 4)["error"]["code"],
        "PROFILE_REVIEW_CHANGED"
    );
    let fresh = run(root, None, None, 0);
    assert_eq!(fresh["files"], first["files"]);
    assert_ne!(fresh["review"], first["review"]);
    assert!(read_private(&db, 128).is_err());
    let hold = fs::File::open(&wal).unwrap();
    assert_eq!(
        run(root, None, fresh["review"].as_str(), 3)["error"]["code"],
        "PROFILE_UNSAFE_OR_BUSY"
    );
    drop(hold);
    let current = run(root, None, None, 0);
    let done = run(root, None, current["review"].as_str(), 0);
    assert_eq!(done["applied"], true);
    assert_eq!(done["review"], current["review"]);
    assert_eq!(run(root, None, None, 0)["files"], serde_json::json!([]));
    run(root, None, current["review"].as_str(), 4);
    assert_eq!(read_private(&wal, 128).unwrap(), b"private-test-wal");
    for name in [
        "taomni.db",
        "notes.db",
        "vault.db",
        "orchestration.db",
        "other.db",
    ] {
        assert_eq!(
            read_private(&root.join(name), 128).unwrap(),
            b"private-test"
        );
    }
    let path = root.clone();
    drop(profile);
    assert!(!path.try_exists().unwrap());
}
