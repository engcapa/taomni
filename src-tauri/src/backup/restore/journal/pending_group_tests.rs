//! Use the production archive, interrupted direct restore, independent
//! original witnesses and normal startup. No cleanup authority can be
//! obtained by inspecting or protecting a single member.
use super::*;
use remaining::{GroupReview, Primary, review_group};

type Pair = ([u8; 32], [u8; 32]);

fn preview(profile: &Path, pair: Pair, target: Primary) -> (GroupReview, Vec<u8>) {
    let mut pending = None;
    let result = review_group(
        profile,
        pair.0,
        pair.1,
        None,
        target,
        None,
        |view, proof| {
            pending = Some((view.clone(), proof.to_vec()));
            false
        },
    )
    .unwrap();
    assert!(result.is_none());
    pending.unwrap()
}

fn migrate(notes: bool) {
    let (temp, profile) = root();
    let owner = ProfileRoot::prepare(&profile).unwrap();
    let mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    let exclusive = ProfileRestoreLease::try_acquire(&owner).unwrap();
    let initial = generation::current(&profile).unwrap();
    let (agent, desktop, prior) = staged_databases(&temp, &profile, true, true, notes);
    let roles = &[Primary::Notes, Primary::Agent, Primary::Sessions][usize::from(!notes)..];
    let journal = interrupt_at_pending(&profile, roles.len() * 4);
    let restored = generation::current(&profile).unwrap();
    assert_ne!(restored, initial);
    assert_eq!(journal.profile_generation.as_ref(), Some(&restored));
    let files = records(&profile, &journal);
    let pair = companion::independently_keep(&temp, &files);
    let control = profile.join(JOURNAL_FILE);
    let pending = profile.join(PENDING_RESTORE_DIR);
    let stage = pending.join("databases");
    let rolling = profile.join("backups/pre_restore_safety_copy");
    let saved = journal.entries[0].saved.parent().unwrap();
    let previous = saved.join("previous-agent").join(DATABASE);
    let mut kept = vec![
        files[0].clone(),
        files[1].clone(),
        control.clone(),
        previous.clone(),
        agent.clone(),
        desktop.clone(),
        profile.join("notes.db"),
        profile.join("vault.db"),
    ];
    for entry in journal.entries.iter().filter(|e| e.existed) {
        let name = entry.path.file_name().unwrap();
        kept.extend([entry.saved.clone(), stage.join(name), rolling.join(name)]);
    }
    let read = || {
        kept.iter()
            .map(|p| file_sha256(p).unwrap())
            .collect::<Vec<_>>()
    };
    let original = read();
    for role in roles {
        share(&stage.join(role.name()));
    }
    drop(exclusive);
    let error = ProfileLease::prepare(&profile, || {}).err().unwrap();
    assert!(error.contains("--staged-group") && !error.contains(profile.to_str().unwrap()));
    assert_eq!(read(), original);
    assert!(
        review_group(
            &profile,
            pair.0,
            pair.1,
            None,
            Primary::Agent,
            None,
            |_, _| panic!("busy")
        )
        .is_err()
    );
    drop(mode);
    assert!(remaining::review(&profile, pair.0, pair.1, None, |_, _| panic!("old scope")).is_err());
    let (last, _) = preview(&profile, pair, Primary::Sessions);
    for (i, &role) in roles.iter().enumerate() {
        let (selected, token) = preview(&profile, pair, role);
        assert_eq!(selected.row.staged_files, roles.len());
        assert_eq!(selected.row.numbered_files, roles.len());
        assert_eq!(selected.row.previous_files, 1);
        assert!(selected.row.change);
        assert_eq!(selected.members.len(), roles.len());
        for (j, member) in selected.members.iter().enumerate() {
            assert_eq!(member.primary, roles[j]);
            assert_eq!(member.shared_read, j >= i);
            assert_eq!(
                member.bytes,
                fs::metadata(stage.join(roles[j].name())).unwrap().len()
            );
        }
        assert!(
            review_group(
                &profile,
                pair.0,
                pair.1,
                None,
                role,
                Some(&selected),
                |_, _| false
            )
            .unwrap()
            .is_none()
        );
        let applied = review_group(
            &profile,
            pair.0,
            pair.1,
            None,
            role,
            Some(&selected),
            |view, now| view == &selected && now == token.as_slice(),
        )
        .unwrap()
        .unwrap();
        assert!(!applied.row.change);
        assert_eq!(preview(&profile, pair, role).0, applied);
        assert!(
            review_group(
                &profile,
                pair.0,
                pair.1,
                None,
                Primary::Sessions,
                Some(&last),
                |_, _| panic!("obsolete")
            )
            .unwrap()
            .is_none()
        );
        for (j, member) in applied.members.iter().enumerate() {
            let path = stage.join(member.primary.name());
            let bytes = read_private(&path, member.bytes as usize);
            if j <= i {
                assert_eq!(bytes.unwrap().len() as u64, member.bytes);
            } else {
                assert!(bytes.is_err());
            }
        }
        if i + 1 < roles.len() {
            let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
            let denial = ProfileLease::prepare(&profile, || {}).err().unwrap();
            assert!(denial.contains("--staged-group"));
        }
        assert_eq!(read(), original);
        assert_eq!(generation::current(&profile).unwrap(), restored);
        assert!(!profile.join(RESTORE_INTENT_FILE).exists());
    }
    let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
    for _ in 0..2 {
        let _live = ProfileLease::prepare(&profile, || {}).unwrap();
        assert!(!control.exists() && !pending.exists());
        assert_eq!(generation::current(&profile).unwrap(), restored);
        assert!(files.iter().all(|file| file.exists()));
    }
    drop(_mode);
    assert!(
        review_group(
            &profile,
            pair.0,
            pair.1,
            None,
            Primary::Agent,
            None,
            |_, _| panic!("cleaned")
        )
        .is_err()
    );
    assert_eq!(file_sha256(&previous).unwrap(), prior.unwrap());
    assert_eq!(
        OrchestrationStore::open(&agent, "verified")
            .unwrap()
            .max_concurrent_slots(),
        7
    );
}

#[test]
#[ignore = "Hosted Windows only with an actual interrupted SQLite restore and restarts between ACL changes"]
fn native_pending_group_requires_each_staged_primary_to_be_private_before_a_normal_restart() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    migrate(false);
    migrate(true);
}
