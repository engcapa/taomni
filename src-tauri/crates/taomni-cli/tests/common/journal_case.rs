//! Shared disposable profile, exact process checks and sanitized reply assertions.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use taomni_profile_locks::windows_private_files::{create_sqlite_directory, write_private_atomic};

pub(super) const ID: &str = "f712acb1-03e7-44e9-aae0-73c9d6cabcc3";
pub(super) const EPOCH: &str = "384514f5-8c9d-47ae-9e8c-b498173ce071";
pub(super) const FLAGS: [&str; 2] = [
    "--verified-original-journal",
    "--verified-read-only-history",
];
pub(super) const JOURNAL: &str = "restore_journal.json";
pub(super) const INTENT: &str = "restore_intent.json";
pub(super) const DB: &str = "orchestration.db";

pub(super) struct Disposable(pub(super) PathBuf);

impl Drop for Disposable {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn invoke(
    root: &Path,
    selection: Option<(&str, &str)>,
    flags: &[&str],
    token: Option<&str>,
    status: i32,
) -> Value {
    scoped(
        root,
        ("--agent-journal-members", "--agent-journal-member"),
        selection,
        flags,
        token,
        status,
    )
}

pub(super) fn scoped(
    root: &Path,
    scope: (&str, &str),
    selection: Option<(&str, &str)>,
    flags: &[&str],
    token: Option<&str>,
    status: i32,
) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_taomni-cli"));
    child.args(["orchestration", "profile-privacy"]);
    if let Some((id, n)) = selection {
        child.args([scope.1, id, "--ordinal", n]);
    } else {
        child.arg(scope.0);
    }
    child.args(flags).arg("--profile-dir").arg(root);
    if let Some(review) = token {
        child.args(["--confirm-review", review]);
    }
    let out = child.arg("--json").stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(status));
    assert!(out.stderr.is_empty());
    let result: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(result["ok"], status == 0);
    for private in [
        EPOCH,
        "S-1-",
        "taomni-ordinal-",
        "taomni.db",
        "vault.db",
        "notes.db",
        "backups",
        JOURNAL,
        INTENT,
        "generation",
        "writer.lock",
        "original bytes",
        "staged bytes",
        "payload/",
        "saved_sha256",
    ] {
        assert!(!result.to_string().contains(private));
    }
    if status == 0 {
        assert_eq!(result["committed"], true);
        assert_eq!(result["current"]["id"], ID);
        assert_eq!(result["restoreAuthorized"], false);
    } else {
        assert!(result.get("current").is_none());
        assert!(result.get("review").is_none());
    }
    result
}

fn write(root: &Path, name: &str, bytes: &[u8]) {
    write_private_atomic(&root.join(name), bytes, false).unwrap();
}

pub(super) fn prepare(root: &Path) -> PathBuf {
    let directory = format!("restore-{ID}");
    for d in [
        "backups",
        "backups/pre_restore_safety_copy",
        ".pending_restore",
        ".pending_restore/databases",
        ".profile-locks",
    ] {
        create_sqlite_directory(&root.join(d)).unwrap();
    }
    for marker in [
        ".mobile-mode.lock",
        ".profile-use.lock",
        ".backup-operation.lock",
        ".profile-locks/profile-state.lock",
        "taomni.db",
        "notes.db",
        "vault.db",
        "orchestration.writer.lock",
        DB,
    ] {
        write(root, marker, b"live");
    }
    write(
        root,
        ".profile-state.json",
        json!({"formatVersion":1,"generation":EPOCH})
            .to_string()
            .as_bytes(),
    );
    let archive = "databases/orchestration.db";
    let stage = b"staged bytes";
    write(&root.join(".pending_restore"), archive, stage);
    write(
        root,
        INTENT,
        json!({"staged_at":10,"manifest":{
            "formatVersion":1,"appName":"Taomni","appVersion":"unit","createdAt":7,
            "backupScope":"core","encrypted":false,"files":[{"path":archive,"sizeBytes":stage.len(),
            "sha256":hex::encode(Sha256::digest(stage))}]
        }})
        .to_string()
        .as_bytes(),
    );
    let saved = root.join("backups").join(&directory);
    create_sqlite_directory(&saved).unwrap();
    let mut entries = vec![];
    for (n, suffix) in ["", "-journal", "-shm", "-wal"].into_iter().enumerate() {
        let exists = matches!(n, 0 | 3);
        let path = saved.join(n.to_string());
        let mut row =
            json!({"path":root.join(format!("{DB}{suffix}")),"saved":path,"existed":exists});
        if exists {
            let data = b"original bytes";
            row["saved_sha256"] = json!(hex::encode(Sha256::digest(data)));
            write_private_atomic(&path, data, false).unwrap();
            let tool =
                PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
            assert!(
                Command::new(tool)
                    .arg(path)
                    .args(["/grant:r", "*S-1-1-0:R"])
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        }
        entries.push(row);
    }
    write(
        root,
        JOURNAL,
        json!({"agent_copies":{"directory":directory,"previous":[null,null,null,null]},
            "entries":entries,"committed":true,"plugin_owners":[],"profile_generation":EPOCH
        })
        .to_string()
        .as_bytes(),
    );
    saved
}
