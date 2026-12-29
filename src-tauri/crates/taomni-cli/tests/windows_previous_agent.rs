#![cfg(windows)]
//! Real companion invocation with disposable historical sets. No login,
//! existing data, network, restore payload or real application is used.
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

fn invoke(profile: &Path, id: Option<&str>, proof: Option<&str>, status: i32) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_taomni-cli"));
    child.args(["orchestration", "profile-privacy"]);
    match id {
        Some(id) => {
            child.args(["--agent-previous", id]);
            if proof.is_some() {
                child.arg("--verified-read-only-history");
            }
        }
        None => {
            child.arg("--agent-previous-list");
        }
    }
    child.arg("--profile-dir").arg(profile);
    if let Some(proof) = proof {
        child.args(["--confirm-review", proof]);
    }
    let result = child.arg("--json").stdin(Stdio::null()).output().unwrap();
    assert_eq!(result.status.code(), Some(status));
    assert!(result.stderr.is_empty());
    let value: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(value["ok"], status == 0);
    for hidden in [
        "S-1-",
        "taomni-previous-",
        "notes.db",
        "credentials",
        "private archive",
        "live data",
        "restore_intent",
        "profile-use",
        "journal.json",
        "previous-agent/",
        "recovery payload",
    ] {
        assert!(!value.to_string().contains(hidden));
    }
    value
}

fn acl(target: &Path, share: bool) {
    let binary = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
    let opt = if share {
        ["/grant:r", "*S-1-1-0:R"]
    } else {
        ["/remove:g", "*S-1-1-0"]
    };
    assert!(
        Command::new(binary)
            .arg(target)
            .args(opt)
            .output()
            .unwrap()
            .status
            .success()
    );
}

fn create(base: &Path, id: &str) -> PathBuf {
    let safety = base.join(format!("restore-{id}"));
    create_sqlite_directory(&safety).unwrap();
    write_private_atomic(&safety.join("23"), b"recovery payload", false).unwrap();
    let folder = safety.join("previous-agent");
    create_sqlite_directory(&folder).unwrap();
    for name in ["orchestration.db", "orchestration.db-wal"] {
        let file = folder.join(name);
        write_private_atomic(&file, b"private archive", false).unwrap();
        acl(&file, true);
    }
    acl(&folder, true);
    folder
}

#[test]
#[ignore = "Hosted Windows CLI, two previous-agent families and interrupted NTFS protection"]
fn windows_cli_protects_one_canonical_previous_agent_generation() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let path = std::env::temp_dir().join(format!("taomni-previous-{}", uuid::Uuid::new_v4()));
    create_sqlite_directory(&path).unwrap();
    let disposable = Disposable(path);
    let root = &disposable.0;
    for name in [
        "taomni.db",
        "vault.db",
        "notes.db",
        ".profile-use.lock",
        "orchestration.writer.lock",
        "orchestration.db",
        "restore_intent.json",
    ] {
        write_private_atomic(&root.join(name), b"live data", false).unwrap();
    }
    let base = root.join("backups");
    assert_eq!(invoke(root, None, None, 0)["copies"], json!([]));
    assert!(!base.exists());
    create_sqlite_directory(&base).unwrap();
    let a = "3d1ac8c2-492a-4733-b7fb-5cb69fbb2164";
    let b = "658abe91-e78a-4b1d-9001-a3b58b1272fc";
    let second = create(&base, b);
    let first = create(&base, a);
    let rolling = base.join("pre_restore_safety_copy");
    create_sqlite_directory(&rolling).unwrap();
    write_private_atomic(&rolling.join("orchestration.db"), b"current", false).unwrap();
    let list = invoke(root, None, None, 0);
    assert!(list.get("review").is_none());
    assert_eq!(list["copies"].as_array().unwrap().len(), 2);
    assert_eq!(list["copies"][0]["id"], a);
    assert_eq!(list["copies"][1]["id"], b);
    assert_eq!(
        invoke(root, Some("../rolling"), None, 2)["error"]["code"],
        "INVALID_INPUT"
    );
    let read = |id: &str| invoke(root, Some(id), None, 0);
    let preview = read(a);
    assert!(!preview["applied"].as_bool().unwrap());
    assert_eq!(preview["selected"], list["copies"][0]);
    assert_eq!(preview["selected"]["changeDirectory"], true);
    assert_eq!(preview["selected"]["databaseBytes"], "15");
    let proof = preview["review"].as_str().unwrap();
    invoke(root, Some(b), Some(proof), 4);
    let main = first.join("orchestration.db");
    let wal = first.join("orchestration.db-wal");
    let held = fs::File::open(&wal).unwrap();
    invoke(root, Some(a), Some(proof), 3);
    drop(held);
    assert!(read_private(&main, 64).is_err());
    // A partial repair is never reversed. Even returning the ACL to
    // the prior read sharing cannot authorize the old confirmation.
    acl(&main, false);
    invoke(root, Some(a), Some(proof), 4);
    assert_eq!(
        read(a)["selected"]["changeFiles"],
        json!(["orchestration.db-wal"])
    );
    acl(&main, true);
    invoke(root, Some(a), Some(proof), 4);
    let fresh = read(a);
    let accepted = fresh["review"].as_str().unwrap();
    let done = invoke(root, Some(a), Some(accepted), 0);
    assert_eq!(done["selected"], fresh["selected"]);
    assert_eq!(done["verifiedReadOnlyHistory"], true);
    assert_eq!(done["applied"], true);
    assert_eq!(done["current"]["changeDirectory"], false);
    assert_eq!(done["current"]["changeFiles"], json!([]));
    assert_eq!(read(a)["selected"], done["current"]);
    invoke(root, Some(a), Some(accepted), 4);
    assert!(read(a)["review"].is_null());
    assert_eq!(read(b)["selected"], list["copies"][1]);
    assert!(read_private(&second.join("orchestration.db"), 64).is_err());
    for file in [main, wal] {
        assert_eq!(read_private(&file, 64).unwrap(), b"private archive");
    }
    assert_eq!(
        fs::read(first.parent().unwrap().join("23")).unwrap(),
        b"recovery payload"
    );
    assert_eq!(
        fs::read(rolling.join("orchestration.db")).unwrap(),
        b"current"
    );
    for name in ["restore_intent.json", "orchestration.db"] {
        assert_eq!(fs::read(root.join(name)).unwrap(), b"live data");
    }
}
