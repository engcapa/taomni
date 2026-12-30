//! A real archive enters the direct Windows restore path, publishes both
//! records, and stops only at the existing hosted-only interrupt.
use super::*;
use taomni_profile_locks::windows_private_files::pending_agent_restore::{
    Companion, CompanionReview, review_companion,
};

type Witness = ([u8; 32], [u8; 32]);

pub(super) fn independently_keep(temp: &tempfile::TempDir, records: &[PathBuf; 2]) -> Witness {
    let custody = temp.path().join("separate");
    fs::create_dir(&custody).unwrap();
    let [commit, stage] = records.each_ref().map(|path| {
        let target = custody.join(path.file_name().unwrap());
        fs::copy(path, &target).unwrap();
        let raw = fs::read(&target).unwrap();
        assert_eq!(raw, read_private(path, 65).unwrap());
        assert_eq!(raw.len(), 65);
        assert_eq!(raw[64], b'\n');
        let bytes: [u8; 32] = hex::decode(&raw[..64]).unwrap().try_into().unwrap();
        bytes
    });
    assert_ne!(commit, stage);
    (commit, stage)
}

fn review(profile: &Path, records: Witness, member: Companion) -> (CompanionReview, Vec<u8>) {
    let mut found = None;
    let result = review_companion(
        profile,
        records.0,
        records.1,
        member,
        None,
        |row, evidence| {
            assert_eq!(row.companion, member);
            assert!(!evidence.is_empty());
            found = Some((row.clone(), evidence.to_vec()));
            false
        },
    )
    .unwrap();
    assert!(result.is_none());
    found.unwrap()
}

#[test]
#[ignore = "Hosted Windows NTFS only. Production SQLite restore and ordinary restart for each guarded primary"]
fn native_pending_other_databases_require_the_original_pair_and_only_the_selected_primary_changes()
{
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for (member, notes, previous) in [
        (Companion::Sessions, false, true),
        (Companion::Sessions, true, false),
        (Companion::Notes, true, true),
    ] {
        let (temp, profile) = root();
        let owner = ProfileRoot::prepare(&profile).unwrap();
        let mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
        let exclusive = ProfileRestoreLease::try_acquire(&owner).unwrap();
        let epoch = generation::current(&profile).unwrap();
        let (path, desktop, prior) = staged_databases(&temp, &profile, previous, previous, notes);
        let count = if notes { 3 } else { 2 };
        let journal = interrupt_at_pending(&profile, count * 4);
        let next = generation::current(&profile).unwrap();
        assert_ne!(next, epoch);
        assert_eq!(journal.profile_generation.as_ref(), Some(&next));
        let files = records(&profile, &journal);
        let pair = independently_keep(&temp, &files);
        let pending = profile.join(PENDING_RESTORE_DIR);
        let folder = pending.join("databases");
        let target = folder.join(member.name());
        let control = profile.join(JOURNAL_FILE);
        let numbered = journal.entries[0].saved.parent().unwrap();
        let rolling = profile.join("backups/pre_restore_safety_copy");
        let actual_files = journal
            .entries
            .iter()
            .filter(|e| e.existed)
            .collect::<Vec<_>>();
        assert_eq!(actual_files.len(), count);
        let mut protected = vec![
            control.clone(),
            path.clone(),
            desktop.clone(),
            profile.join("notes.db"),
            profile.join("vault.db"),
            files[0].clone(),
            files[1].clone(),
        ];
        for entry in &actual_files {
            let name = entry.path.file_name().unwrap();
            protected.extend([entry.saved.clone(), folder.join(name), rolling.join(name)]);
        }
        if previous {
            protected.push(numbered.join("previous-agent").join(DATABASE));
        }
        let fingerprints = || {
            protected
                .iter()
                .map(|p| file_sha256(p).unwrap())
                .collect::<Vec<_>>()
        };
        let bytes = fingerprints();
        let expected = fs::metadata(&target).unwrap().len();
        share(&target);
        assert!(read_private(&target, expected as usize).is_err());
        drop(exclusive);
        let error = ProfileLease::prepare(&profile, || {}).err().unwrap();
        assert!(error.contains("--companion-staged-remainder"));
        assert!(!error.contains(target.to_str().unwrap()));
        assert_eq!(generation::current(&profile).unwrap(), next);
        assert_eq!(fingerprints(), bytes);
        assert!(
            review_companion(&profile, pair.0, pair.1, member, None, |_, _| panic!(
                "busy"
            ))
            .is_err()
        );
        drop(mode);
        assert!(remaining::review(&profile, pair.0, pair.1, None, |_, _| panic!("Agent")).is_err());
        let wrong = if member == Companion::Notes {
            Companion::Sessions
        } else {
            Companion::Notes
        };
        assert!(
            review_companion(&profile, pair.0, pair.1, wrong, None, |_, _| panic!(
                "other role"
            ))
            .is_err()
        );
        for bad in [(pair.1, pair.0), (pair.0, [0; 32]), ([7; 32], pair.1)] {
            assert!(
                review_companion(&profile, bad.0, bad.1, member, None, |_, _| panic!(
                    "bad pair"
                ))
                .is_err()
            );
        }
        let (selected, ticket) = review(&profile, pair, member);
        assert!(selected.row.change);
        assert_eq!(selected.row.bytes, expected);
        assert_eq!(selected.row.staged_files, count);
        assert_eq!(selected.row.numbered_files, count);
        assert_eq!(selected.row.previous_files, usize::from(previous));
        assert!(
            review_companion(&profile, pair.0, pair.1, member, Some(&selected), |_, _| {
                false
            })
            .unwrap()
            .is_none()
        );
        assert!(read_private(&target, expected as usize).is_err());
        assert_eq!(fingerprints(), bytes);
        let confirmed = review_companion(
            &profile,
            pair.0,
            pair.1,
            member,
            Some(&selected),
            |actual, evidence| actual == &selected && evidence == ticket.as_slice(),
        )
        .unwrap()
        .unwrap();
        assert!(!confirmed.row.change);
        assert_eq!(review(&profile, pair, member).0, confirmed);
        assert!(
            review_companion(
                &profile,
                pair.0,
                pair.1,
                member,
                Some(&selected),
                |_, _| panic!("replay")
            )
            .unwrap()
            .is_none()
        );
        assert_eq!(
            read_private(&target, expected as usize).unwrap().len() as u64,
            expected
        );
        assert_eq!(fingerprints(), bytes);
        assert_eq!(generation::current(&profile).unwrap(), next);
        assert!(
            control.exists() && pending.exists() && !profile.join(RESTORE_INTENT_FILE).exists()
        );
        let _mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
        for _ in 0..2 {
            let _active = ProfileLease::prepare(&profile, || {}).unwrap();
            assert!(!control.exists() && !pending.exists());
            assert_eq!(generation::current(&profile).unwrap(), next);
            assert!(files.iter().all(|v| v.exists()));
        }
        drop(_mode);
        assert!(
            review_companion(&profile, pair.0, pair.1, member, None, |_, _| panic!(
                "cleaned"
            ))
            .is_err()
        );
        if let Some(sha) = prior {
            assert_eq!(
                file_sha256(&numbered.join("previous-agent").join(DATABASE)).unwrap(),
                sha
            );
        }
        for (database, version) in [
            (desktop, 4),
            (profile.join("notes.db"), if notes { 6 } else { 2 }),
        ] {
            let conn = rusqlite::Connection::open_with_flags(
                database,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .unwrap();
            let current: i64 = conn
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .unwrap();
            assert_eq!(current, version);
        }
        assert_eq!(
            OrchestrationStore::open(&path, "verified")
                .unwrap()
                .max_concurrent_slots(),
            7
        );
    }
}

#[test]
#[ignore = "Hosted Windows. A changed or shared guard must preserve every staged file and stop before recovery"]
fn native_pending_companion_does_not_repair_a_partial_package_or_two_shared_roles() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for damaged in [false, true] {
        let (temp, profile) = root();
        let owner = ProfileRoot::prepare(&profile).unwrap();
        let mode = LegacyDesktopLease::try_acquire(&owner).unwrap();
        let exclusive = ProfileRestoreLease::try_acquire(&owner).unwrap();
        let (active, desktop, _) = staged_databases(&temp, &profile, false, false, true);
        let journal = interrupt_at_pending(&profile, 12);
        let next = generation::current(&profile).unwrap();
        let records = records(&profile, &journal);
        let pair = independently_keep(&temp, &records);
        let staged = profile.join(PENDING_RESTORE_DIR).join("databases");
        let target = staged.join("notes.db");
        let peer = staged.join("taomni.db");
        share(&target);
        if damaged {
            fs::remove_file(&peer).unwrap()
        } else {
            share(&peer)
        }
        let probes = [
            active,
            desktop,
            profile.join("notes.db"),
            staged.join(DATABASE),
            target.clone(),
            profile.join(JOURNAL_FILE),
            records[0].clone(),
            records[1].clone(),
        ];
        let original = || probes.each_ref().map(|file| file_sha256(file).unwrap());
        let expected = original();
        drop(exclusive);
        for _ in 0..2 {
            assert!(ProfileLease::prepare(&profile, || {}).is_err());
            assert_eq!(generation::current(&profile).unwrap(), next);
            assert_eq!(original(), expected);
        }
        drop(mode);
        for choice in [Companion::Sessions, Companion::Notes] {
            assert!(
                review_companion(&profile, pair.0, pair.1, choice, None, |_, _| panic!(
                    "missing guards"
                ))
                .is_err()
            );
        }
        assert_eq!(original(), expected);
        assert_eq!(peer.exists(), !damaged);
        assert!(!profile.join(RESTORE_INTENT_FILE).exists());
        assert!(read_private(&target, 64 * 1024 * 1024).is_err());
    }
}
