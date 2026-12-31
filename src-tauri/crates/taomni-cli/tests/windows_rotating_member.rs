#![cfg(windows)]
//! A disposable first backup with no old rolling files. A verified private
//! sidecar and the complete original journal are both required.
#[path = "common/journal_case.rs"]
mod fixture;
use fixture::*;
use serde_json::json;
use std::fs;
use taomni_profile_locks::windows_private_files::{
    create_sqlite_directory, read_private, write_private_atomic,
};

#[test]
#[ignore = "Hosted Windows only. Separate CLI processes must agree on the unmodified prefix"]
fn windows_cli_requires_the_original_journal_and_same_rotation_step_for_each_private_ordinal() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let profile =
        Disposable(std::env::temp_dir().join(format!("taomni-ordinal-{}", uuid::Uuid::new_v4())));
    let root = &profile.0;
    create_sqlite_directory(root).unwrap();
    let saved = prepare(root);
    let scope = ("--agent-rotating-members", "--agent-rotating-member");
    let preview = |code| scoped(root, scope, None, &[], None, code);
    let old = invoke(root, None, &[], None, 0);
    let unrelated = old["current"]["members"][0]["review"].as_str().unwrap();
    assert_eq!(preview(3)["error"]["code"], "AGENT_ROTATION_UNSAFE_OR_BUSY");
    let archive = saved.join("previous-agent");
    create_sqlite_directory(&archive).unwrap();
    preview(3);
    let rolling = root.join("backups/pre_restore_safety_copy");
    let wal = rolling.join("orchestration.db-wal");
    let original = fs::read(saved.join("3")).unwrap();
    write_private_atomic(&wal, &original, false).unwrap();
    let retained = || {
        [
            root.join(JOURNAL),
            root.join(INTENT),
            root.join(DB),
            root.join(".profile-state.json"),
            saved.join("0"),
            saved.join("3"),
            root.join(".pending_restore/databases/orchestration.db"),
            wal.clone(),
        ]
        .map(|p| fs::read(p).unwrap())
    };
    let before = retained();
    invoke(root, None, &[], None, 3);
    let inspect = preview(0);
    let current = &inspect["current"];
    assert_eq!(inspect["scope"], scope.0);
    assert_eq!(current["id"], ID);
    assert_eq!(current["remainingChanges"], 2);
    assert_eq!(current["completedSteps"], 1);
    assert_eq!(current["totalSteps"], 2);
    assert_eq!(current["moved"], json!([]));
    assert_eq!(current["remainingOld"], json!([]));
    assert_eq!(current["published"], json!(["orchestration.db-wal"]));
    assert_eq!(current["pendingPublish"], json!([DB]));
    let first = Some((ID, "0"));
    let next = Some((ID, "3"));
    let review = current["members"][0]["review"].as_str().unwrap();
    let confirm = ["--completed-steps", "1", FLAGS[0], FLAGS[1]];
    let attempt = |selection, flags: &[&str], token: &str, code| {
        scoped(root, scope, selection, flags, Some(token), code)
    };
    attempt(first, &FLAGS, review, 2);
    attempt(first, &confirm[..3], review, 2);
    attempt(
        first,
        &["--completed-steps", "01", FLAGS[0], FLAGS[1]],
        review,
        2,
    );
    attempt(
        first,
        &["--completed-steps", "2", FLAGS[0], FLAGS[1]],
        review,
        4,
    );
    attempt(first, &confirm, unrelated, 4);
    attempt(next, &confirm, review, 4);
    attempt(Some((EPOCH, "0")), &confirm, review, 4);
    let held = fs::File::open(&wal).unwrap();
    attempt(first, &confirm, review, 3);
    drop(held);
    write_private_atomic(&wal, &original, true).unwrap();
    assert_eq!(
        attempt(first, &confirm, review, 4)["error"]["code"],
        "PROFILE_REVIEW_CHANGED"
    );
    assert!(read_private(&saved.join("0"), 64).is_err());
    let fresh = preview(0);
    let approved = fresh["current"]["members"][0]["review"].as_str().unwrap();
    let sibling = fresh["current"]["members"][1]["review"].as_str().unwrap();
    let done = attempt(first, &confirm, approved, 0);
    assert_eq!(done["scope"], scope.1);
    assert_eq!(done["ordinal"], 0);
    assert_eq!(done["applied"], true);
    assert_eq!(done["rotationChanged"], false);
    assert_eq!(done["journalChanged"], false);
    assert_eq!(done["verifiedOriginalJournal"], true);
    assert_eq!(done["verifiedReadOnlyHistory"], true);
    assert_eq!(done["current"]["remainingChanges"], 1);
    assert_eq!(done["current"]["completedSteps"], 1);
    assert_eq!(done["current"]["pendingPublish"], json!([DB]));
    assert!(done["current"]["members"][1]["review"].is_null());
    attempt(first, &confirm, approved, 4);
    attempt(next, &confirm, sibling, 4);
    assert_eq!(read_private(&saved.join("0"), 64).unwrap(), original);
    assert!(read_private(&saved.join("3"), 64).is_err());
    let outstanding = preview(0);
    let token = outstanding["current"]["members"][1]["review"]
        .as_str()
        .unwrap();
    drop(attempt(next, &confirm, token, 0));
    attempt(next, &confirm, token, 4);
    let verified = preview(0);
    assert_eq!(verified["current"]["remainingChanges"], 0);
    assert_eq!(verified["current"]["completedSteps"], 1);
    assert_eq!(read_private(&saved.join("3"), 64).unwrap(), original);
    assert!(fs::read_dir(&archive).unwrap().next().is_none());
    assert!(!rolling.join(DB).exists());
    assert_eq!(retained(), before);
    write_private_atomic(&rolling.join(DB), &original, false).unwrap();
    preview(3);
    assert_eq!(retained(), before);
}

#[test]
#[ignore = "Hosted Windows only. Protect a copied sidecar before the next primary is published"]
fn windows_cli_rotating_copy_pins_the_only_sidecar_without_authorizing_primary_or_numbered_files() {
    use std::{path::PathBuf, process::Command};
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let profile =
        Disposable(std::env::temp_dir().join(format!("taomni-ordinal-{}", uuid::Uuid::new_v4())));
    let root = &profile.0;
    create_sqlite_directory(root).unwrap();
    let saved = prepare(root);
    create_sqlite_directory(&saved.join("previous-agent")).unwrap();
    let rolling = root.join("backups/pre_restore_safety_copy");
    let name = "orchestration.db-wal";
    let wal = rolling.join(name);
    let bytes = fs::read(saved.join("0")).unwrap();
    let peek = |status| {
        scoped(
            root,
            ("--agent-rotating-copies", ""),
            None,
            &[],
            None,
            status,
        )
    };
    let apply = |flags: &[&str], token: &str, status| {
        scoped(
            root,
            ("--agent-protect-rotating-copy", ""),
            None,
            flags,
            Some(token),
            status,
        )
    };
    peek(3);
    write_private_atomic(&wal, &bytes, false).unwrap();
    let ordinal = scoped(root, ("--agent-rotating-members", ""), None, &[], None, 0);
    let tool = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
    assert!(
        Command::new(tool)
            .arg(&wal)
            .args(["/grant:r", "*S-1-1-0:R"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let retained = || {
        [
            root.join(JOURNAL),
            root.join(INTENT),
            root.join(DB),
            saved.join("0"),
            saved.join("3"),
            root.join(".pending_restore/databases/orchestration.db"),
            wal.clone(),
        ]
        .map(|p| fs::read(p).unwrap())
    };
    let before = retained();
    scoped(root, ("--agent-published-copies", ""), None, &[], None, 3);
    let first = peek(0);
    assert_eq!(first["scope"], "rotating-copy");
    assert_eq!(first["intentMatched"], true);
    let current = &first["current"];
    assert_eq!(current["remainingCopyChanges"], 1);
    assert_eq!(current["movedFiles"], 0);
    assert_eq!(current["remainingOldFiles"], 0);
    assert_eq!(current["publishedFiles"], 1);
    assert_eq!(current["pendingFiles"], 1);
    assert_eq!(current["published"], json!([name]));
    assert_eq!(current["pendingPublish"], json!([DB]));
    assert_eq!(current["remainingChanges"], 2);
    assert!(current["members"][0]["review"].is_null());
    let row = &current["copies"][0];
    let token = row["review"].as_str().unwrap();
    let mut flags = [
        ID,
        "--moved-files",
        "0",
        "--remaining-old",
        "0",
        "--published-files",
        "1",
        "--pending-files",
        "1",
        "--verified-original-intent",
        "--family",
        "rolling",
        "--agent-file",
        name,
        "--bytes",
        row["bytes"].as_str().unwrap(),
        "--verified-both-families",
        "--verified-all-members",
        "--verified-original-journal",
        "--verified-read-only-history",
    ];
    apply(
        &flags,
        ordinal["current"]["members"][0]["review"].as_str().unwrap(),
        4,
    );
    flags[8] = "0";
    apply(&flags, token, 2);
    flags[8] = "2";
    apply(&flags, token, 4);
    flags[8] = "1";
    flags[13] = DB;
    apply(&flags, token, 2);
    flags[13] = name;
    let held = fs::File::open(&wal).unwrap();
    apply(&flags, token, 3);
    drop(held);
    assert!(read_private(&wal, 64).is_err());
    assert_eq!(retained(), before);
    let done = apply(&flags, token, 0);
    assert_eq!(done["applied"], true);
    assert_eq!(done["current"]["remainingCopyChanges"], 0);
    assert!(done["current"]["copies"][0]["review"].is_null());
    for field in [
        "rotationChanged",
        "journalChanged",
        "numberedChanged",
        "stagedChanged",
        "restoreAuthorized",
        "filesMoved",
        "filesRemoved",
    ] {
        assert_eq!(done[field], false);
    }
    apply(&flags, token, 4);
    assert_eq!(read_private(&wal, 64).unwrap(), bytes);
    assert_eq!(peek(0)["current"]["remainingChanges"], 2);
    assert!(read_private(&saved.join("0"), 64).is_err());
    assert!(!rolling.join(DB).exists());
    assert_eq!(retained(), before);
    fs::remove_file(root.join(INTENT)).unwrap();
    peek(3);
}
