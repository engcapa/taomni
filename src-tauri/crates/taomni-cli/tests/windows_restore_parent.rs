#![cfg(windows)]
//! Independent CLI process and actual NTFS security descriptors. The
//! review and restart are simulated by separate invocations, never by
//! running against a user's profile.
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use taomni_profile_locks::windows_private_files::{
    PrivateSqliteDirectory, create_sqlite_directory, read_private, write_private_atomic,
};

const A: &str = "3d1ac8c2-492a-4733-b7fb-5cb69fbb2164";
const B: &str = "658abe91-e78a-4b1d-9001-a3b58b1272fc";
const FLAGS: [&str; 2] = ["--verified-agent-rotation", "--verified-read-only-history"];

struct Disposable(PathBuf);

impl Drop for Disposable {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn invoke(
    root: &Path,
    id: Option<&str>,
    declarations: &[&str],
    proof: Option<&str>,
    status: i32,
) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_taomni-cli"));
    child.args(["orchestration", "profile-privacy"]);
    if let Some(id) = id {
        child.args(["--agent-restore-parent", id]);
    } else {
        child.arg("--agent-restore-parent-list");
    }
    child.args(declarations).arg("--profile-dir").arg(root);
    if let Some(key) = proof {
        child.args(["--confirm-review", key]);
    }
    let out = child.arg("--json").stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(status));
    assert!(out.stderr.is_empty());
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["ok"], status == 0);
    for hidden in [
        "S-1-",
        "taomni-parent-",
        "notes.db",
        "restore_intent",
        "previous-agent/",
        "restore_journal",
        "writer.lock",
        "private content",
        "live data",
        "guard data",
    ] {
        assert!(!value.to_string().contains(hidden));
    }
    value
}

fn create(base: &Path, id: &str) -> PathBuf {
    let target = base.join(format!("restore-{id}"));
    create_sqlite_directory(&target).unwrap();
    let prev = target.join("previous-agent");
    create_sqlite_directory(&prev).unwrap();
    write_private_atomic(&prev.join("orchestration.db"), b"private content", false).unwrap();
    for n in ["23", "3"] {
        write_private_atomic(&target.join(n), b"guard data", false).unwrap();
    }
    let icacls = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
    assert!(
        Command::new(icacls)
            .arg(&target)
            .args(["/grant:r", "*S-1-1-0:R"])
            .output()
            .unwrap()
            .status
            .success()
    );
    target
}

#[test]
#[ignore = "Hosted Windows CLI, private profile, exact NTFS restore parents and lost receipt"]
fn windows_cli_checks_the_selected_restore_parent_after_interruption() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let path = std::env::temp_dir().join(format!("taomni-parent-{}", uuid::Uuid::new_v4()));
    create_sqlite_directory(&path).unwrap();
    let disposable = Disposable(path);
    let root = &disposable.0;
    for name in [
        "taomni.db",
        "notes.db",
        "vault.db",
        ".profile-use.lock",
        "orchestration.writer.lock",
        "orchestration.db",
        "restore_intent.json",
    ] {
        write_private_atomic(&root.join(name), b"live data", false).unwrap();
    }
    let operation = root.join(".backup-operation.lock");
    invoke(root, None, &[], None, 3);
    assert!(!operation.exists());
    write_private_atomic(&operation, b"", false).unwrap();
    let base = root.join("backups");
    assert_eq!(invoke(root, None, &[], None, 0)["parents"], json!([]));
    assert!(!base.exists());
    create_sqlite_directory(&base).unwrap();
    let other = create(&base, B);
    let first = create(&base, A);
    let list = invoke(root, None, &[], None, 0);
    assert_eq!(list["scope"], "agent-restore-parent-list");
    assert!(list.get("review").is_none() && list.get("numbered").is_none());
    assert_eq!(list["parents"].as_array().unwrap().len(), 2);
    assert_eq!(list["parents"][0]["id"], A);
    assert_eq!(list["parents"][1]["id"], B);
    invoke(root, Some("../other"), &[], None, 2);
    let preview = || invoke(root, Some(A), &[], None, 0);
    let read = preview();
    assert_eq!(read["scope"], "agent-restore-parent");
    assert_eq!(read["selected"], list["parents"][0]);
    assert_eq!(read["selected"]["changeDirectory"], true);
    assert_eq!(read["selected"]["databaseBytes"], "15");
    assert_eq!(read["selected"]["numberedBytes"], "20");
    assert_eq!(
        read["numbered"],
        json!([{"ordinal":3,"bytes":"10"},{"ordinal":23,"bytes":"10"}])
    );
    assert_eq!(read["applied"], false);
    assert_eq!(read["verifiedAgentRotation"], false);
    assert_eq!(read["verifiedReadOnlyHistory"], false);
    assert!(read["current"].is_null());
    let token = read["review"].as_str().unwrap();
    for flags in [&FLAGS[..1], &FLAGS[1..], &[]] {
        invoke(root, Some(A), flags, Some(token), 2);
    }
    invoke(root, Some(B), &FLAGS, Some(token), 4);
    let guard = first.join("3");
    let busy = fs::File::open(&guard).unwrap();
    invoke(root, Some(A), &FLAGS, Some(token), 3);
    drop(busy);
    write_private_atomic(&guard, b"guard data", true).unwrap();
    invoke(root, Some(A), &FLAGS, Some(token), 4);
    assert!(PrivateSqliteDirectory::open(&first).is_err());
    let fresh = preview();
    let proof = fresh["review"].as_str().unwrap();
    assert_ne!(proof, token);
    let applied = invoke(root, Some(A), &FLAGS, Some(proof), 0);
    assert_eq!(applied["selected"], fresh["selected"]);
    assert_eq!(applied["verifiedAgentRotation"], true);
    assert_eq!(applied["verifiedReadOnlyHistory"], true);
    assert_eq!(applied["current"]["changeDirectory"], false);
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["membersChanged"], false);
    assert_eq!(applied["restoreAuthorized"], false);
    assert!(applied["review"].is_null());
    // An invocation after a lost response must establish actual state.
    // A reviewed proof cannot be used to request another change.
    invoke(root, Some(A), &FLAGS, Some(proof), 4);
    let next = preview();
    assert_eq!(next["selected"], applied["current"]);
    assert_eq!(next["applied"], false);
    assert!(next["review"].is_null());
    let after = invoke(root, None, &[], None, 0);
    assert_eq!(after["parents"][0], next["selected"]);
    assert_eq!(after["parents"][1], list["parents"][1]);
    assert!(PrivateSqliteDirectory::open(&first).is_ok());
    assert!(PrivateSqliteDirectory::open(&other).is_err());
    assert_eq!(read_private(&guard, 64).unwrap(), b"guard data");
    assert_eq!(
        read_private(&first.join("previous-agent/orchestration.db"), 64).unwrap(),
        b"private content"
    );
    assert_eq!(
        read_private(&root.join("restore_intent.json"), 64).unwrap(),
        b"live data"
    );
    assert_eq!(
        read_private(&root.join("orchestration.db"), 64).unwrap(),
        b"live data"
    );
}
