#![cfg(windows)]
//! A completed first publication with no predecessor. Each list, selection
//! and subsequent check goes through a separate hosted Windows process.
#[path = "common/journal_case.rs"]
mod fixture;
use fixture::*;
use serde_json::json;
use std::fs;
use taomni_profile_locks::windows_private_files::{
    create_sqlite_directory, read_private, write_private_atomic,
};

#[test]
#[ignore = "Hosted Windows NTFS only, using separate matching CLI processes"]
fn windows_cli_complete_publication_needs_both_counts_and_one_fresh_ordinal_approval() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let profile =
        Disposable(std::env::temp_dir().join(format!("taomni-ordinal-{}", uuid::Uuid::new_v4())));
    let root = &profile.0;
    create_sqlite_directory(root).unwrap();
    let saved = prepare(root);
    let scope = ("--agent-published-members", "--agent-published-member");
    let partial = ("--agent-rotating-members", "--agent-rotating-member");
    let preview = |status| scoped(root, scope, None, &[], None, status);
    let initial = invoke(root, None, &[], None, 0);
    let old = initial["current"]["members"][0]["review"].as_str().unwrap();
    assert_eq!(
        preview(3)["error"]["code"],
        "AGENT_PUBLICATION_UNSAFE_OR_BUSY"
    );
    let previous = saved.join("previous-agent");
    create_sqlite_directory(&previous).unwrap();
    preview(3);
    let rolling = root.join("backups/pre_restore_safety_copy");
    let wal = rolling.join("orchestration.db-wal");
    let primary = rolling.join(DB);
    let original = fs::read(saved.join("0")).unwrap();
    write_private_atomic(&wal, &original, false).unwrap();
    let during = scoped(root, partial, None, &[], None, 0);
    let earlier = during["current"]["members"][0]["review"].as_str().unwrap();
    preview(3);
    write_private_atomic(&primary, &original, false).unwrap();
    invoke(root, None, &[], None, 3);
    scoped(root, partial, None, &[], None, 3);
    let before = || {
        [
            root.join(JOURNAL),
            root.join(INTENT),
            root.join(".profile-state.json"),
            root.join(DB),
            root.join(".pending_restore/databases/orchestration.db"),
            saved.join("0"),
            saved.join("3"),
            primary.clone(),
            wal.clone(),
        ]
        .map(|p| fs::read(p).unwrap())
    };
    let unchanged = before();
    let initial = preview(0);
    let current = &initial["current"];
    assert_eq!(initial["scope"], scope.0);
    assert_eq!(initial["agentPublished"], true);
    assert_eq!(initial["applied"], false);
    assert_eq!(current["remainingChanges"], 2);
    assert_eq!(current["moved"], json!([]));
    assert_eq!(current["published"], json!(["orchestration.db-wal", DB]));
    assert_eq!(current["remainingOld"], json!([]));
    assert_eq!(current["pendingPublish"], json!([]));
    assert_eq!(current["movedFiles"], 0);
    assert_eq!(current["publishedFiles"], 2);
    assert_eq!(current["matchedGuardedCopies"], 0);
    let token = current["members"][0]["review"].as_str().unwrap();
    let first = Some((ID, "0"));
    let second = Some((ID, "3"));
    let approve = [
        "--moved-files",
        "0",
        "--published-files",
        "2",
        FLAGS[0],
        FLAGS[1],
    ];
    let attempt = |choice, flags: &[&str], ticket: &str, code| {
        scoped(root, scope, choice, flags, Some(ticket), code)
    };
    attempt(first, &FLAGS, token, 2);
    attempt(first, &approve[..5], token, 2);
    attempt(
        first,
        &["--completed-steps", "2", FLAGS[0], FLAGS[1]],
        token,
        2,
    );
    attempt(
        first,
        &[
            "--moved-files",
            "1",
            "--published-files",
            "2",
            FLAGS[0],
            FLAGS[1],
        ],
        token,
        4,
    );
    attempt(
        first,
        &[
            "--moved-files",
            "0",
            "--published-files",
            "1",
            FLAGS[0],
            FLAGS[1],
        ],
        token,
        4,
    );
    attempt(first, &approve, old, 4);
    attempt(first, &approve, earlier, 4);
    attempt(second, &approve, token, 4);
    attempt(Some((EPOCH, "0")), &approve, token, 4);
    let held = fs::File::open(&wal).unwrap();
    attempt(first, &approve, token, 3);
    drop(held);
    write_private_atomic(&primary, &original, true).unwrap();
    assert_eq!(
        attempt(first, &approve, token, 4)["error"]["code"],
        "PROFILE_REVIEW_CHANGED"
    );
    assert!(read_private(&saved.join("0"), 64).is_err());
    let current = preview(0);
    let a = current["current"]["members"][0]["review"].as_str().unwrap();
    let b = current["current"]["members"][1]["review"].as_str().unwrap();
    assert_ne!(a, b);
    let result = attempt(first, &approve, a, 0);
    assert_eq!(result["scope"], scope.1);
    assert_eq!(result["applied"], true);
    assert_eq!(result["agentPublished"], true);
    assert_eq!(result["ordinal"], 0);
    assert_eq!(result["verifiedOriginalJournal"], true);
    assert_eq!(result["verifiedReadOnlyHistory"], true);
    assert_eq!(result["rotationChanged"], false);
    assert_eq!(result["journalChanged"], false);
    assert_eq!(result["current"]["members"][0]["change"], false);
    assert_eq!(result["current"]["members"][1]["change"], true);
    assert!(result["current"]["members"][1]["review"].is_null());
    assert_eq!(result["current"]["remainingChanges"], 1);
    assert_eq!(result["current"]["publishedFiles"], 2);
    assert_eq!(read_private(&saved.join("0"), 64).unwrap(), original);
    assert!(read_private(&saved.join("3"), 64).is_err());
    attempt(first, &approve, a, 4);
    attempt(second, &approve, b, 4);
    let fresh = preview(0);
    let review = fresh["current"]["members"][1]["review"].as_str().unwrap();
    drop(attempt(second, &approve, review, 0));
    attempt(second, &approve, review, 4);
    let verified = preview(0);
    assert_eq!(verified["current"]["remainingChanges"], 0);
    assert_eq!(verified["current"]["movedFiles"], 0);
    assert_eq!(verified["current"]["publishedFiles"], 2);
    assert_eq!(read_private(&saved.join("3"), 64).unwrap(), original);
    assert!(fs::read_dir(&previous).unwrap().next().is_none());
    assert_eq!(before(), unchanged);
    fs::remove_file(root.join(INTENT)).unwrap();
    preview(3);
    assert!(root.join(JOURNAL).exists());
}

#[test]
#[ignore = "Hosted Windows only. Separate processes verify one finished publication while the intent remains."]
fn windows_cli_published_copy_keeps_original_intent_and_does_not_authorize_numbered_cleanup() {
    use std::{path::PathBuf, process::Command};
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let storage =
        Disposable(std::env::temp_dir().join(format!("taomni-ordinal-{}", uuid::Uuid::new_v4())));
    let root = &storage.0;
    create_sqlite_directory(root).unwrap();
    let saved = prepare(root);
    create_sqlite_directory(&saved.join("previous-agent")).unwrap();
    let rolling = root.join("backups/pre_restore_safety_copy");
    let bytes = fs::read(saved.join("0")).unwrap();
    for name in ["orchestration.db-wal", DB] {
        let file = rolling.join(name);
        write_private_atomic(&file, &bytes, false).unwrap();
        let tool =
            PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
        assert!(
            Command::new(tool)
                .arg(file)
                .args(["/grant:r", "*S-1-1-0:R"])
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    let peek = |status| {
        scoped(
            root,
            ("--agent-published-copies", ""),
            None,
            &[],
            None,
            status,
        )
    };
    let apply = |flags: &[&str], token: &str, status| {
        scoped(
            root,
            ("--agent-protect-published-copy", ""),
            None,
            flags,
            Some(token),
            status,
        )
    };
    let unchanged = || {
        [
            root.join(INTENT),
            root.join(JOURNAL),
            root.join(DB),
            saved.join("0"),
            saved.join("3"),
            rolling.join("orchestration.db-wal"),
            rolling.join(DB),
        ]
        .map(|p| fs::read(p).unwrap())
    };
    let original = unchanged();
    let seen = peek(0);
    assert_eq!(seen["scope"], "published-copy");
    assert_eq!(seen["intentMatched"], true);
    assert_eq!(seen["current"]["remainingCopyChanges"], 2);
    assert_eq!(seen["current"]["publishedCompanions"], 0);
    let members = seen["current"]["members"].as_array().unwrap();
    assert!(!members.is_empty() && members.iter().all(|m| m["review"].is_null()));
    let rows = seen["current"]["copies"].as_array().unwrap();
    let token = rows[1]["review"].as_str().unwrap();
    let other = rows[0]["review"].as_str().unwrap();
    let mut flags = [
        ID,
        "--moved-files",
        "0",
        "--published-files",
        "2",
        "--published-companions",
        "0",
        "--verified-original-intent",
        "--family",
        "rolling",
        "--agent-file",
        DB,
        "--bytes",
        rows[1]["bytes"].as_str().unwrap(),
        "--verified-both-families",
        "--verified-all-members",
        "--verified-original-journal",
        "--verified-read-only-history",
    ];
    apply(&flags, other, 4);
    flags[6] = "1";
    apply(&flags, token, 4);
    flags[6] = "0";
    assert_eq!(unchanged(), original);
    let post = apply(&flags, token, 0);
    assert_eq!(post["applied"], true);
    assert_eq!(post["current"]["remainingCopyChanges"], 1);
    assert_eq!(post["restoreAuthorized"], false);
    assert!(post["current"]["copies"][0]["review"].is_null());
    apply(&flags, token, 4);
    flags[11] = "orchestration.db-wal";
    apply(&flags, other, 4);
    let current = peek(0);
    let fresh = current["current"]["copies"][0]["review"].as_str().unwrap();
    assert_ne!(fresh, other);
    apply(&flags, fresh, 0);
    assert_eq!(peek(0)["current"]["remainingCopyChanges"], 0);
    assert_eq!(unchanged(), original);
    let ordinal = scoped(root, ("--agent-published-members", ""), None, &[], None, 0);
    assert_eq!(ordinal["current"]["remainingChanges"], 2);
    fs::remove_file(root.join(INTENT)).unwrap();
    peek(3);
}
