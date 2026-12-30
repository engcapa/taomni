//! Three equal-sized staged primaries. Build the real selection
//! before committing. Only the integration caller controls the point
//! at which its private, disposable restore is interrupted.
use super::fixture::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use taomni_profile_locks::windows_private_files::{
    create_sqlite_directory, pending_agent_restore, write_private_atomic,
};

pub(super) const SESSIONS: &str = "taomni.db";
pub(super) const NOTES: &str = "notes.db";
pub(super) const STAGED: &str = ".pending_restore/databases";
pub(super) const CONTENT: &[u8] = b"staged bytes";
pub(super) const ORIGINAL: &[u8] = b"original bytes";

pub(super) fn establish(root: &Path) -> (pending_agent_restore::Prepared, Vec<u8>, PathBuf) {
    let saved = prepare(root);
    let mut instruction: Value =
        serde_json::from_slice(&fs::read(root.join(INTENT)).unwrap()).unwrap();
    let mut journal: Value =
        serde_json::from_slice(&fs::read(root.join(JOURNAL)).unwrap()).unwrap();
    for control in [INTENT, JOURNAL] {
        fs::remove_file(root.join(control)).unwrap();
    }
    for slot in ["0", "3"] {
        fs::remove_file(saved.join(slot)).unwrap();
    }
    for db in [SESSIONS, NOTES] {
        write_private_atomic(&root.join(STAGED).join(db), CONTENT, false).unwrap();
        instruction["manifest"]["files"].as_array_mut().unwrap().push(
            json!({"path":format!("databases/{db}"),"sizeBytes":CONTENT.len(),"sha256":hex::encode(Sha256::digest(CONTENT))})
        );
    }
    let raw = serde_json::to_vec(&instruction).unwrap();
    write_private_atomic(&root.join(INTENT), &raw, false).unwrap();
    let prepared = pending_agent_restore::prepare(root, &raw).unwrap();
    let rolling = root.join("backups/pre_restore_safety_copy");
    create_sqlite_directory(&saved.join("previous-agent")).unwrap();
    let mut rows = Vec::new();
    for db in [NOTES, DB, SESSIONS] {
        for suffix in ["", "-journal", "-shm", "-wal"] {
            let path = saved.join(rows.len().to_string());
            let mut item = json!({"path":root.join(format!("{db}{suffix}")),"saved":path,"existed":suffix.is_empty()});
            if suffix.is_empty() {
                write_private_atomic(&path, ORIGINAL, false).unwrap();
                write_private_atomic(&rolling.join(db), ORIGINAL, false).unwrap();
                item["saved_sha256"] = json!(hex::encode(Sha256::digest(ORIGINAL)));
            }
            rows.push(item);
        }
    }
    journal["entries"] = json!(rows);
    let raw = serde_json::to_vec(&journal).unwrap();
    write_private_atomic(&root.join(JOURNAL), &raw, false).unwrap();
    (prepared, raw, saved)
}

pub(super) fn share(path: &Path, rule: &str) {
    let tool = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
    let out = Command::new(tool)
        .arg(path)
        .args(["/grant:r", rule])
        .output()
        .unwrap();
    assert!(out.status.success());
}

pub(super) fn start(profile: &Path, step: usize) -> ([String; 3], PathBuf) {
    let (prepared, raw, saved) = establish(profile);
    let (id, proof, handoff) = prepared.finish_direct(profile, &raw).unwrap();
    assert_eq!(id, ID);
    let commit = hex::encode(Sha256::digest(&raw));
    let stage = hex::encode(proof);
    let backup = profile.join("backups");
    let record = |kind: &str| backup.join(format!("agent-{kind}-{ID}.sha256"));
    for (kind, value) in [("commit", &commit), ("stage", &stage)] {
        write_private_atomic(&record(kind), format!("{value}\n").as_bytes(), false).unwrap();
    }
    fs::remove_file(profile.join(INTENT)).unwrap();
    let mut tail = None;
    let result = handoff.unwrap().finish_cleanup(|observed, n, digest| {
        assert_eq!(observed, ID);
        if n == step {
            tail = Some(hex::encode(digest));
            return Err(std::io::Error::other("hosted interruption"));
        }
        assert!(n < step);
        Ok(())
    });
    assert!(result.is_err());
    // Remove the two copies in this disposable profile only. Offline
    // authorization must require the owner's independent inputs.
    for kind in ["commit", "stage"] {
        fs::remove_file(record(kind)).unwrap();
    }
    ([commit, stage, tail.unwrap()], saved)
}
