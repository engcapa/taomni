//! One real completed replacement in each possible two-store order.
//! Only the normal restart may roll it back using the original journal.
use super::*;
use taomni_profile_locks::windows_private_files::{
    review_replaced_agent_member, review_uncommitted_agent_member,
};

#[test]
#[ignore = "Hosted Windows NTFS, real two-store replacement, DACL protection and two normal restarts"]
fn native_agent_replaced_ordinal_keeps_each_original_manifest_order_until_a_normal_rollback() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    exercise(false, false);
    exercise(true, false);
    exercise(false, true);
}

fn exercise(agent_first: bool, stale: bool) {
    let (temp, profile) = root();
    let owner = ProfileRoot::prepare(&profile).unwrap();
    let desktop_lease = LegacyDesktopLease::try_acquire(&owner).unwrap();
    let lock = ProfileRestoreLease::try_acquire(&owner).unwrap();
    let epoch = generation::current(&profile).unwrap();
    let (agent_db, desktop_db, earlier) =
        staged_fixture_in_order(&temp, &profile, true, agent_first);
    agent_copies::INTERRUPT_FIRST_FILE.with(|stop| stop.set(true));
    assert_eq!(
        apply_pending_restore(&profile).unwrap_err(),
        "Hosted interruption after the first file replacement"
    );
    let next = generation::current(&profile).unwrap();
    assert_ne!(epoch, next);
    let control = profile.join(JOURNAL_FILE);
    let intent = profile.join(RESTORE_INTENT_FILE);
    let pending = profile.join(PENDING_RESTORE_DIR);
    let journal: RestoreJournal = serde_json::from_slice(&fs::read(&control).unwrap()).unwrap();
    assert!(!journal.committed && journal.agent_copies.is_some());
    assert_eq!(journal.profile_generation.as_ref(), Some(&next));
    assert_eq!(journal.entries.len(), 8);
    let first = &journal.entries[0];
    assert_eq!(first.path, agent_db);
    assert_eq!(journal.entries[4].path, desktop_db);
    let directory = first.saved.parent().unwrap();
    let id = directory
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .strip_prefix("restore-")
        .unwrap();
    let retired = directory.join("previous-agent");
    let rolling = profile
        .join("backups/pre_restore_safety_copy")
        .join(DATABASE);
    let sources = [
        agent_db.clone(),
        desktop_db.clone(),
        first.saved.clone(),
        journal.entries[4].saved.clone(),
        pending.join(agent::ARCHIVE),
        pending.join("databases/taomni.db"),
        control.clone(),
        intent.clone(),
        rolling.clone(),
    ];
    let snapshot = || sources.each_ref().map(|p| file_sha256(p).unwrap());
    let before = snapshot();
    assert_eq!(before[8], earlier.unwrap());
    assert_eq!(before[0], before[if agent_first { 4 } else { 2 }]);
    assert_eq!(before[1], before[if agent_first { 3 } else { 5 }]);
    assert_ne!(before[2], before[4]);
    assert_ne!(before[3], before[5]);
    drop(lock);
    share(&first.saved);
    let expected = if stale {
        generation::begin_restore(&profile).unwrap()
    } else {
        next.clone()
    };
    let message = ProfileLease::prepare(&profile, || {}).err().unwrap();
    assert!(message.contains("--agent-replaced-members"));
    assert!(!message.contains(id));
    assert_eq!(generation::current(&profile).unwrap(), expected);
    assert_eq!(snapshot(), before);
    assert!(
        review_replaced_agent_member(&profile, None, |_, _, _| panic!("desktop open")).is_err()
    );
    drop(desktop_lease);
    assert!(
        review_uncommitted_agent_member(&profile, None, |_, _, _, _| panic!("unchanged")).is_err()
    );
    assert!(review_committed_agent_member(&profile, None, |_, _| panic!("committed")).is_err());
    assert!(review_rotating_agent_member(&profile, None, |_, _, _| panic!("rotation")).is_err());
    assert!(
        review_published_agent_member(&profile, None, |_, _, _, _| panic!("published")).is_err()
    );
    if stale {
        assert_ne!(next, expected);
        assert!(
            review_replaced_agent_member(&profile, None, |_, _, _| panic!("generation")).is_err()
        );
        assert_eq!(snapshot(), before);
        return;
    }
    let mut evidence = Vec::new();
    assert!(
        review_replaced_agent_member(&profile, None, |view, progress, proof| {
            assert_eq!(view.id, id);
            assert_eq!(view.guarded_files, 1);
            assert_eq!(view.remaining(), 1);
            assert_eq!(view.members[0].name, DATABASE);
            assert_eq!(view.members[0].ordinal, 0);
            assert_eq!(
                progress.replaced,
                [if agent_first { "agent" } else { "desktop" }]
            );
            assert_eq!(
                progress.waiting,
                [if agent_first { "desktop" } else { "agent" }]
            );
            assert!(progress.removed.is_empty() && progress.retained.is_empty());
            assert_eq!(progress.absent.len(), 6);
            evidence = proof.to_vec();
            false
        })
        .unwrap()
        .is_none()
    );
    assert!(!evidence.is_empty());
    let selection = Some((id, 0, 1, 0));
    let (after, progress) = review_replaced_agent_member(&profile, selection, |_, _, proof| {
        proof == evidence.as_slice()
    })
    .unwrap()
    .unwrap();
    assert_eq!(after.remaining(), 0);
    assert_eq!(progress.replaced.len(), 1);
    assert!(
        review_replaced_agent_member(&profile, selection, |_, _, _| true)
            .unwrap()
            .is_none()
    );
    assert_eq!(snapshot(), before);
    assert!(!retired.exists());
    assert_eq!(generation::current(&profile).unwrap(), next);
    let desktop_lease = LegacyDesktopLease::try_acquire(&owner).unwrap();
    for _ in 0..2 {
        let _ready = ProfileLease::prepare(&profile, || {}).unwrap();
        assert_eq!(generation::current(&profile).unwrap(), next);
        for gone in [&control, &intent, &pending, &retired] {
            assert!(!gone.exists());
        }
        for (index, source) in [(0, 2), (1, 3), (2, 2), (3, 3), (8, 8)] {
            assert_eq!(file_sha256(&sources[index]).unwrap(), before[source]);
        }
    }
    assert_eq!(
        OrchestrationStore::open_read_only(&agent_db, "restored")
            .unwrap()
            .max_concurrent_slots(),
        4
    );
    assert_eq!(
        OrchestrationStore::open_read_only(&rolling, "earlier")
            .unwrap()
            .max_concurrent_slots(),
        2
    );
    drop(desktop_lease);
    assert!(
        review_replaced_agent_member(&profile, selection, |_, _, _| panic!("expired")).is_err()
    );
}
