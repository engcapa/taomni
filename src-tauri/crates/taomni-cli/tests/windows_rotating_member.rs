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
