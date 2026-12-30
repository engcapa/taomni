#![cfg(windows)]
//! Verify separate CLI invocations with disposable NTFS files only.
#[path = "common/journal_case.rs"]
mod fixture;
use fixture::*;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;
use taomni_profile_locks::windows_private_files::{
    create_sqlite_directory, read_private, write_private_atomic,
};

#[test]
#[ignore = "Hosted Windows NTFS only with matching CLI processes and an independent original digest"]
fn windows_cli_closed_members_require_the_independent_hash_and_never_authorize_restart() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let profile =
        Disposable(std::env::temp_dir().join(format!("taomni-ordinal-{}", uuid::Uuid::new_v4())));
    let root = &profile.0;
    create_sqlite_directory(root).unwrap();
    let saved = prepare(root);
    let scope = ("--agent-closed-members", "--agent-closed-member");
    let old = ("--agent-published-members", "--agent-published-member");
    let original = fs::read(root.join(JOURNAL)).unwrap();
    let digest = hex::encode(Sha256::digest(&original));
    let preview = |hash: &str, status| {
        scoped(
            root,
            scope,
            None,
            &["--commit-sha256", hash, "--verified-independent-record"],
            None,
            status,
        )
    };
    let select = |ordinal: &str, guards: &str, token: &str, status| {
        scoped(
            root,
            scope,
            Some((ID, ordinal)),
            &[
                "--moved-files",
                "0",
                "--published-files",
                "2",
                "--guarded-files",
                guards,
                FLAGS[0],
                FLAGS[1],
                "--commit-sha256",
                &digest,
                "--verified-independent-record",
            ],
            Some(token),
            status,
        )
    };
    let primary = saved.join("0");
    let wal = saved.join("3");
    let rolling = root.join("backups/pre_restore_safety_copy");
    let bytes = fs::read(&primary).unwrap();
    create_sqlite_directory(&saved.join("previous-agent")).unwrap();
    write_private_atomic(&rolling.join("orchestration.db-wal"), &bytes, false).unwrap();
    write_private_atomic(&rolling.join(DB), &bytes, false).unwrap();
    let authority = scoped(root, old, None, &[], None, 0);
    let prior = authority["current"]["members"][0]["review"]
        .as_str()
        .unwrap();
    preview(&digest, 3);
    fs::remove_file(root.join(INTENT)).unwrap();
    preview(&digest, 3);
    fs::remove_dir_all(root.join(".pending_restore")).unwrap();
    scoped(root, old, None, &[], None, 3);
    invoke(root, None, &[], None, 3);
    scoped(root, scope, None, &[], None, 2);
    let missing = preview(&"a".repeat(64), 3);
    assert_eq!(
        missing["error"]["code"],
        "AGENT_CLOSED_MEMBER_UNSAFE_OR_BUSY"
    );
    let current = preview(&digest, 0);
    assert_eq!(current["scope"], "agent-closed-members");
    for flag in [
        "intentAbsent",
        "stagingAbsent",
        "commitMatched",
        "agentPublished",
        "independentRecordAttested",
    ] {
        assert_eq!(current[flag], true);
    }
    for flag in [
        "activeVersionVerified",
        "archiveVerified",
        "applied",
        "restoreAuthorized",
    ] {
        assert_eq!(current[flag], false);
    }
    assert!(!current.to_string().contains(&digest));
    let plan = &current["current"];
    assert_eq!(plan["remainingChanges"], 2);
    assert_eq!(plan["guardedFiles"], 0);
    assert_eq!(plan["matchedGuardedCopies"], 0);
    assert_eq!(plan["moved"], json!([]));
    assert_eq!(plan["published"], json!(["orchestration.db-wal", DB]));
    let token = plan["members"][0]["review"].as_str().unwrap();
    let stale = plan["members"][1]["review"].as_str().unwrap();
    assert_ne!(prior, token);
    select("0", "0", prior, 4);
    select("0", "1", token, 4);
    select("3", "0", token, 4);
    assert!(read_private(&primary, 64).is_err());
    let after = select("0", "0", token, 0);
    assert_eq!(after["ordinal"], 0);
    assert_eq!(after["current"]["remainingChanges"], 1);
    for flag in [
        "activeVersionVerified",
        "archiveVerified",
        "restoreAuthorized",
        "journalChanged",
        "rotationChanged",
    ] {
        assert_eq!(after[flag], false);
    }
    assert!(after["current"]["members"][1]["review"].is_null());
    assert_eq!(read_private(&primary, 64).unwrap(), bytes);
    assert!(read_private(&wal, 64).is_err());
    select("0", "0", token, 4);
    select("3", "0", stale, 4);
    let latest = preview(&digest, 0);
    select(
        "3",
        "0",
        latest["current"]["members"][1]["review"].as_str().unwrap(),
        0,
    );
    assert_eq!(read_private(&wal, 64).unwrap(), bytes);
    assert_eq!(preview(&digest, 0)["current"]["remainingChanges"], 0);
    assert_eq!(fs::read(root.join(JOURNAL)).unwrap(), original);
    assert!(!root.join(INTENT).exists() && !root.join(".pending_restore").exists());
    assert!(
        !root
            .join(format!("backups/agent-commit-{ID}.sha256"))
            .exists()
    );
}
