#![cfg(windows)]
//! Each preview and each selected change is a separate isolated CLI process.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use taomni_profile_locks::windows_private_files::{
    create_sqlite_directory, read_private, write_private_atomic,
};

const ID: &str = "f712acb1-03e7-44e9-aae0-73c9d6cabcc3";
const EPOCH: &str = "384514f5-8c9d-47ae-9e8c-b498173ce071";
const FLAGS: [&str; 2] = [
    "--verified-original-journal",
    "--verified-read-only-history",
];
const JOURNAL: &str = "restore_journal.json";
const INTENT: &str = "restore_intent.json";
const DB: &str = "orchestration.db";

struct Disposable(PathBuf);

impl Drop for Disposable {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn invoke(
    root: &Path,
    selection: Option<(&str, &str)>,
    flags: &[&str],
    token: Option<&str>,
    status: i32,
) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_taomni-cli"));
    child.args(["orchestration", "profile-privacy"]);
    if let Some((id, n)) = selection {
        child.args(["--agent-journal-member", id, "--ordinal", n]);
    } else {
        child.arg("--agent-journal-members");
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

fn prepare(root: &Path) -> PathBuf {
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

#[test]
#[ignore = "Hosted Windows CLI with real NTFS, stale approvals, two separate changes and lost receipt"]
fn windows_cli_changes_only_one_reviewed_journal_member_and_requires_fresh_sibling_consent() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let profile =
        Disposable(std::env::temp_dir().join(format!("taomni-ordinal-{}", uuid::Uuid::new_v4())));
    let root = &profile.0;
    create_sqlite_directory(root).unwrap();
    let saved = prepare(root);
    let prior = || {
        [
            JOURNAL,
            INTENT,
            DB,
            "taomni.db",
            ".pending_restore/databases/orchestration.db",
        ]
        .map(|name| fs::read(root.join(name)).unwrap())
    };
    let unchanged = prior();
    let preview = || invoke(root, None, &[], None, 0);
    let read = preview();
    let members = &read["current"]["members"];
    assert_eq!(read["scope"], "agent-journal-members");
    assert_eq!(read["applied"], false);
    assert_eq!(read["current"]["remainingChanges"], 2);
    assert_eq!(members[0]["bytes"], "14");
    assert_eq!(members[0]["name"], DB);
    assert_eq!(members[1]["name"], "orchestration.db-wal");
    assert_eq!(members[1]["ordinal"], 3);
    let token = members[0]["review"].as_str().unwrap();
    let other = members[1]["review"].as_str().unwrap();
    assert_eq!(token.len(), 64);
    assert_ne!(token, other);
    let first = Some((ID, "0"));
    let second = Some((ID, "3"));
    for flags in [&FLAGS[..1], &FLAGS[1..], &[]] {
        invoke(root, first, flags, Some(token), 2);
    }
    invoke(root, None, &[], Some(token), 2);
    invoke(root, Some((ID, "00")), &FLAGS, Some(token), 2);
    invoke(root, Some((EPOCH, "0")), &FLAGS, Some(token), 4);
    invoke(root, second, &FLAGS, Some(token), 4);
    let held = fs::File::open(root.join(JOURNAL)).unwrap();
    let failure = invoke(root, first, &FLAGS, Some(token), 3);
    assert_eq!(failure["error"]["code"], "AGENT_JOURNAL_UNSAFE_OR_BUSY");
    drop(held);
    write_private_atomic(&root.join(JOURNAL), &unchanged[0], true).unwrap();
    let stale = invoke(root, first, &FLAGS, Some(token), 4);
    assert_eq!(stale["error"]["code"], "PROFILE_REVIEW_CHANGED");
    assert!(read_private(&saved.join("0"), 64).is_err());
    let live = preview();
    let primary = live["current"]["members"][0]["review"].as_str().unwrap();
    let wal = live["current"]["members"][1]["review"].as_str().unwrap();
    assert_ne!(primary, token);
    let applied = invoke(root, first, &FLAGS, Some(primary), 0);
    assert_eq!(applied["scope"], "agent-journal-member");
    assert_eq!(applied["ordinal"], 0);
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["journalChanged"], false);
    assert_eq!(applied["verifiedOriginalJournal"], true);
    assert_eq!(applied["verifiedReadOnlyHistory"], true);
    assert_eq!(applied["current"]["remainingChanges"], 1);
    assert!(applied["current"]["members"][1]["review"].is_null());
    assert_eq!(
        read_private(&saved.join("0"), 32).unwrap(),
        b"original bytes"
    );
    assert!(read_private(&saved.join("3"), 32).is_err());
    invoke(root, first, &FLAGS, Some(primary), 4);
    invoke(root, second, &FLAGS, Some(wal), 4);
    let next = preview();
    assert!(next["current"]["members"][0]["review"].is_null());
    assert_eq!(next["current"]["members"][0]["change"], false);
    let fresh = next["current"]["members"][1]["review"].as_str().unwrap();
    assert_ne!(fresh, wal);
    // Drop the reply. A new process must observe the committed permission.
    drop(invoke(root, second, &FLAGS, Some(fresh), 0));
    invoke(root, second, &FLAGS, Some(fresh), 4);
    let final_state = preview();
    assert_eq!(final_state["current"]["remainingChanges"], 0);
    assert!(final_state["current"]["members"][1]["review"].is_null());
    assert_eq!(
        read_private(&saved.join("3"), 32).unwrap(),
        b"original bytes"
    );
    assert_eq!(prior(), unchanged);
    assert!(!saved.join("previous-agent").exists());
    fs::remove_file(root.join(JOURNAL)).unwrap();
    invoke(root, None, &[], None, 3);
    assert!(!root.join(JOURNAL).exists());
}
