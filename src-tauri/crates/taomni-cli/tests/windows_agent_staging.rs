#![cfg(windows)]
//! Hosted Windows CLI contract. Every file belongs to this disposable root.
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use taomni_profile_locks::windows_private_files::{
    create_sqlite_directory, read_private, write_private_atomic,
};

struct Disposable(PathBuf);
impl Drop for Disposable {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn invoke(profile: &Path, scope: &str, expected: Option<&str>, code: i32) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_taomni-cli"));
    command
        .args(["orchestration", "profile-privacy", scope, "--profile-dir"])
        .arg(profile);
    if let Some(token) = expected {
        command.args(["--confirm-review", token]);
    }
    let output = command.arg("--json").stdin(Stdio::null()).output().unwrap();
    assert_eq!(output.status.code(), Some(code));
    assert!(output.stderr.is_empty());
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["ok"], code == 0);
    let text = value.to_string();
    for hidden in [
        "taomni-staged-",
        "S-1-",
        "private payload",
        "intent.json",
        "other.db",
        "notes.db",
        "vault.db",
        "journal.json",
        "profile-use",
        "private live",
    ] {
        assert!(!text.contains(hidden));
    }
    value
}

fn share(path: &Path) {
    let icacls = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
    let output = Command::new(icacls)
        .arg(path)
        .args(["/grant", "*S-1-1-0:R"])
        .output()
        .unwrap();
    assert!(output.status.success());
}

#[test]
#[ignore = "Hosted Windows CLI, icacls and disposable NTFS staging branch"]
fn windows_cli_protects_only_the_reviewed_agent_staging_branch() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let path = std::env::temp_dir().join(format!("taomni-staged-{}", uuid::Uuid::new_v4()));
    create_sqlite_directory(&path).unwrap();
    let disposable = Disposable(path.clone());
    let root = &disposable.0;
    for name in [
        "taomni.db",
        "vault.db",
        "notes.db",
        ".profile-use.lock",
        "orchestration.writer.lock",
        "orchestration.db",
    ] {
        write_private_atomic(&root.join(name), b"private live", false).unwrap();
    }
    let pending = root.join(".pending_restore");
    let databases = pending.join("databases");
    let target = databases.join("orchestration.db");
    let other = databases.join("other.db");
    let intent = root.join("restore_intent.json");
    let journal = root.join("restore_journal.json");
    let scope = "--agent-staging";
    let run = |token: Option<&str>, code| invoke(root, scope, token, code);
    assert_eq!(
        run(None, 3)["error"]["code"],
        "AGENT_STAGING_UNSAFE_OR_BUSY"
    );
    assert!(!pending.exists());
    create_sqlite_directory(&pending).unwrap();
    create_sqlite_directory(&databases).unwrap();
    write_private_atomic(&target, b"private payload", false).unwrap();
    write_private_atomic(&other, b"unrelated", false).unwrap();
    share(&target);
    share(&databases);
    share(&pending);
    let first = run(None, 0);
    assert_eq!(first["scope"], "agent-staging");
    assert_eq!(first["applied"], false);
    assert_eq!(first["liveDatabase"], true);
    assert_eq!(first["stagedIntent"], false);
    assert_eq!(first["changeStagingDirectory"], true);
    assert_eq!(first["changeDatabasesDirectory"], true);
    assert_eq!(first["files"], json!(["orchestration.db"]));
    assert_eq!(first["changeFiles"], first["files"]);
    assert!(read_private(&target, 128).is_err());
    assert!(!intent.exists());
    let held = fs::File::open(&target).unwrap();
    run(first["review"].as_str(), 3);
    drop(held);
    write_private_atomic(&intent, b"private instruction", false).unwrap();
    assert_eq!(
        run(first["review"].as_str(), 4)["error"]["code"],
        "PROFILE_REVIEW_CHANGED"
    );
    let different = invoke(root, "--agent-safety-copy", None, 0);
    assert_eq!(
        run(different["review"].as_str(), 4)["error"]["code"],
        "PROFILE_REVIEW_CHANGED"
    );
    write_private_atomic(&journal, b"existing journal", false).unwrap();
    run(None, 3);
    assert_eq!(fs::read(&journal).unwrap(), b"existing journal");
    fs::remove_file(&journal).unwrap();
    let old = run(None, 0);
    fs::write(&target, b"private payload updated").unwrap();
    run(old["review"].as_str(), 4);
    assert!(read_private(&target, 128).is_err());
    let preview = run(None, 0);
    assert_eq!(preview["stagedIntent"], true);
    let done = run(preview["review"].as_str(), 0);
    assert_eq!(done["applied"], true);
    assert_eq!(done["review"], preview["review"]);
    let final_state = run(None, 0);
    assert_eq!(final_state["changeFiles"], json!([]));
    assert_eq!(final_state["changeStagingDirectory"], false);
    assert_eq!(final_state["changeDatabasesDirectory"], false);
    assert_eq!(final_state["applied"], false);
    run(preview["review"].as_str(), 4);
    assert_eq!(
        read_private(&target, 128).unwrap(),
        b"private payload updated"
    );
    assert_eq!(
        read_private(&root.join("orchestration.db"), 128).unwrap(),
        b"private live"
    );
    assert_eq!(read_private(&intent, 128).unwrap(), b"private instruction");
    assert_eq!(read_private(&other, 128).unwrap(), b"unrelated");
    assert!(!journal.exists() && !root.join("backups").exists());
    drop(disposable);
    assert!(!path.try_exists().unwrap());
}
