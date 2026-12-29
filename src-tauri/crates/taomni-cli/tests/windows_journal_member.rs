#![cfg(windows)]
//! Each preview and each selected change is a separate isolated CLI process.
#[path = "common/journal_case.rs"]
mod fixture;
use fixture::*;
use std::fs;
use taomni_profile_locks::windows_private_files::{
    create_sqlite_directory, read_private, write_private_atomic,
};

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
