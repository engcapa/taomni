//! Actual first-restore cleanup order and recovery, Windows hosted only.
use super::*;
use taomni_profile_locks::windows_private_files::{read_private, review_closed_agent_member};

#[test]
#[ignore = "Hosted Windows: authorized publication, independent commit record, NTFS and two ordinary restarts"]
fn native_agent_after_cleanup_uses_the_original_commit_record_without_reissuing_it() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for previous in [false, true] {
        run_closed(previous);
    }
}

fn run_closed(previous: bool) {
    let (temp, profile) = root();
    let owner = ProfileRoot::prepare(&profile).unwrap();
    let mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    let exclusive = ProfileRestoreLease::try_acquire(&owner).unwrap();
    let before = generation::current(&profile).unwrap();
    let (path, desktop, earlier) = staged_fixture(&temp, &profile, previous);
    agent_copies::INTERRUPT_AFTER_CLEANUP.with(|stop| stop.set(true));
    assert_eq!(
        apply_pending_restore(&profile).unwrap_err(),
        "Hosted interruption after intent and staging cleanup"
    );
    let next = generation::current(&profile).unwrap();
    assert_ne!(next, before);
    let control = profile.join(JOURNAL_FILE);
    let read = fs::read(&control).unwrap();
    let journal: RestoreJournal = serde_json::from_slice(&read).unwrap();
    assert!(journal.committed && journal.entries.len() == 8);
    assert_eq!(journal.profile_generation.as_ref(), Some(&next));
    let member = &journal.entries[0];
    assert_eq!(member.path, path);
    let folder = member.saved.parent().unwrap();
    let id = folder
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix("restore-")
        .unwrap();
    let backups = profile.join("backups");
    let receipt = backups.join(format!("agent-commit-{id}.sha256"));
    let isolated = temp.path().join("independent.txt");
    // Save the producer-issued record separately before changing any
    // permissions. Never derive a review value from the surviving journal.
    fs::copy(&receipt, &isolated).unwrap();
    let bytes = read_private(&receipt, 65).unwrap();
    assert_eq!(bytes.len(), 65);
    assert_eq!(fs::read(&isolated).unwrap(), bytes);
    assert_eq!(
        bytes,
        format!("{}\n", file_sha256(&control).unwrap()).as_bytes()
    );
    assert!(
        crate::backup::engine::list_backups(&backups)
            .unwrap()
            .is_empty()
    );
    // A direct invocation of the normal history action cannot remove
    // the evidence, even though it shares the directory with archives.
    let name = receipt.file_name().unwrap().to_str().unwrap();
    assert!(crate::backup::engine::delete_backup_item(&backups, name).is_err());
    assert!(
        crate::backup::engine::delete_backup_item(&backups, &format!("{name}:other.taobak"))
            .is_err()
    );
    for archive in ["Unmodified legacy.zip", "旧会话 1.2.taobak"] {
        let path = backups.join(archive);
        write_private_atomic(&path, b"temporary QA archive", false).unwrap();
        let entries = crate::backup::engine::list_backups(&backups).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].file_name, archive);
        crate::backup::engine::delete_backup_item(&backups, archive).unwrap();
        assert!(!path.exists());
    }
    assert_eq!(read_private(&receipt, 65).unwrap(), bytes);
    let expected: [u8; 32] = hex::decode(fs::read_to_string(&isolated).unwrap().trim())
        .unwrap()
        .try_into()
        .unwrap();
    let intent = profile.join(RESTORE_INTENT_FILE);
    let staging = profile.join(PENDING_RESTORE_DIR);
    let rolling = backups.join("pre_restore_safety_copy");
    assert!(!intent.exists() && !staging.exists());
    let snapshot = || {
        [
            control.clone(),
            member.saved.clone(),
            journal.entries[4].saved.clone(),
            rolling.join(DATABASE),
            rolling.join("taomni.db"),
            path.clone(),
            desktop.clone(),
        ]
        .map(|p| file_sha256(&p).unwrap())
    };
    let original = snapshot();
    assert_eq!(original[1], original[3]);
    assert_eq!(original[2], original[4]);
    share(&member.saved);
    drop(exclusive);
    let message = ProfileLease::prepare(&profile, || {}).err().unwrap();
    assert!(message.contains("--agent-closed-members"));
    assert!(!message.contains(id) && !message.contains(&original[0]));
    assert_eq!(generation::current(&profile).unwrap(), next);
    assert_eq!(fs::read(&control).unwrap(), read);
    assert!(
        review_closed_agent_member(&profile, expected, None, |_, _, _, _| panic!(
            "active profile"
        ))
        .is_err()
    );
    drop(mode);
    assert!(
        review_published_agent_member(&profile, None, |_, _, _, _| panic!("intent absent"))
            .is_err()
    );
    assert!(review_committed_agent_member(&profile, None, |_, _| panic!("intent absent")).is_err());
    assert!(
        review_closed_agent_member(&profile, [1; 32], None, |_, _, _, _| panic!(
            "wrong reference"
        ))
        .is_err()
    );
    let mut proof = vec![];
    let mut moved = 0;
    review_closed_agent_member(&profile, expected, None, |view, rotation, others, token| {
        assert_eq!(view.id, id);
        assert_eq!(view.guarded_files, 1);
        assert_eq!(others, 1);
        assert_eq!(view.members.len(), 1);
        assert_eq!(view.members[0].name, DATABASE);
        assert_eq!(view.remaining(), 1);
        assert_eq!(rotation.published, [DATABASE]);
        moved = rotation.moved.len();
        assert_eq!(moved, usize::from(previous));
        proof = token.to_vec();
        false
    })
    .unwrap();
    assert!(!proof.is_empty());
    let (after, _, _) = review_closed_agent_member(
        &profile,
        expected,
        Some((id, 0, moved, 1, 1)),
        |_, _, _, token| token == proof,
    )
    .unwrap()
    .unwrap();
    assert_eq!(after.remaining(), 0);
    assert_eq!(snapshot(), original);
    assert!(!staging.exists() && !intent.exists());
    assert_eq!(read_private(&receipt, 65).unwrap(), bytes);
    // The next regular startup should not generate a new record if only
    // the independently preserved copy survives.
    fs::remove_file(&receipt).unwrap();
    let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    for _ in 0..2 {
        let _ready = ProfileLease::prepare(&profile, || {}).unwrap();
        assert_eq!(generation::current(&profile).unwrap(), next);
        assert!(!staging.exists() && !intent.exists() && !control.exists() && !receipt.exists());
    }
    assert_eq!(fs::read(&isolated).unwrap(), bytes);
    assert_eq!(file_sha256(&member.saved).unwrap(), original[1]);
    assert_eq!(
        file_sha256(&rolling.join("taomni.db")).unwrap(),
        original[4]
    );
    assert_eq!(
        OrchestrationStore::open(&path, "after")
            .unwrap()
            .max_concurrent_slots(),
        7
    );
    if let Some(hash) = earlier {
        assert_eq!(
            file_sha256(&folder.join("previous-agent").join(DATABASE)).unwrap(),
            hash
        );
    }
}

#[test]
#[ignore = "Hosted Windows: original protected control and collision with an existing witness"]
fn native_agent_commit_record_never_overwrites_an_existing_receipt_or_creates_a_backup_root() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let (temp, profile) = root();
    let owner = ProfileRoot::prepare(&profile).unwrap();
    let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    let _exclusive = ProfileRestoreLease::try_acquire(&owner).unwrap();
    staged_fixture(&temp, &profile, false);
    let intent: RestoreIntent =
        serde_json::from_slice(&fs::read(profile.join(RESTORE_INTENT_FILE)).unwrap()).unwrap();
    agent_copies::INTERRUPT_AFTER_COMPATIBILITY.with(|v| v.set(true));
    assert!(apply_pending_restore(&profile).is_err());
    let raw = fs::read(profile.join(JOURNAL_FILE)).unwrap();
    let journal: RestoreJournal = serde_json::from_slice(&raw).unwrap();
    let folder = journal.entries[0].saved.parent().unwrap();
    let id = folder
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix("restore-")
        .unwrap();
    let path = profile.join(format!("backups/agent-commit-{id}.sha256"));
    assert!(!path.exists());
    write_private_atomic(&path, b"already exists", false).unwrap();
    agent_copies::save_commit_record(&profile, &intent, &journal);
    assert_eq!(read_private(&path, 65).unwrap(), b"already exists");
    assert_eq!(fs::read(profile.join(JOURNAL_FILE)).unwrap(), raw);
    let fresh = temp.path().join("no-backup-root");
    agent::prepare_profile(&fresh).unwrap();
    agent_copies::save_commit_record(&fresh, &intent, &journal);
    assert!(!fresh.join("backups").exists());
    apply_pending_restore(&profile).unwrap();
    assert_eq!(read_private(&path, 65).unwrap(), b"already exists");
}

#[path = "closed_copy_tests.rs"]
mod cleaned;
