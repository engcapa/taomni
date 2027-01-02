//! Real NTFS, separate evidence and owner-only DACL narrowing.
use super::*;
use crate::windows_private_files::{
    review_closed_agent_member, review_replaced_agent_member, review_uncommitted_agent_member,
};

fn complete(root: &Path) -> (PathBuf, [u8; 32]) {
    let saved = prepare(root);
    let previous = saved.join("previous-agent");
    let rolling = root.join(PRIOR);
    fs::rename(rolling.join(MAIN), previous.join(MAIN)).unwrap();
    write(&rolling, WAL, b"pending");
    write(&rolling, MAIN, b"primary");
    write(&rolling, OTHER, b"desktop");
    // Establish a separate reference while BOTH control files are live.
    let approved = Sha256::digest(fs::read(root.join(CONTROL)).unwrap()).into();
    (saved, approved)
}

fn reject(root: &Path, witness: [u8; 32]) {
    assert!(
        review_closed_agent_member(root, witness, None, |_, _, _, _| panic!("ineligible")).is_err()
    );
}
fn inspect(root: &Path, witness: [u8; 32]) -> (JournalReview, Vec<u8>) {
    let mut output = None;
    assert!(
        review_closed_agent_member(root, witness, None, |plan, progress, guarded, proof| {
            assert_eq!(plan.id, ID);
            assert_eq!(progress.moved, [MAIN]);
            assert_eq!(progress.published, [WAL, MAIN]);
            assert_eq!(guarded, 1);
            output = Some((plan.clone(), proof.to_owned()));
            false
        })
        .unwrap()
        .is_none()
    );
    output.unwrap()
}

#[test]
#[ignore = "Hosted Windows only with full NTFS handles and independent original evidence"]
fn native_closed_ordinal_requires_two_absences_a_matching_original_record_and_fresh_rechecks() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = &temp.path().join("profile");
    let (saved, witness) = complete(root);
    reject(root, witness);
    let mut prior = Vec::new();
    review_published_agent_member(root, None, |_, _, _, token| {
        prior = token.to_vec();
        false
    })
    .unwrap();
    fs::remove_file(root.join(INTENT)).unwrap();
    reject(root, witness);
    fs::remove_dir_all(root.join(".pending_restore")).unwrap();
    refuse(root);
    assert!(review_published_agent_member(root, None, |_, _, _, _| panic!()).is_err());
    assert!(review_rotating_agent_member(root, None, |_, _, _| panic!()).is_err());
    assert!(review_replaced_agent_member(root, None, |_, _, _| panic!()).is_err());
    assert!(review_uncommitted_agent_member(root, None, |_, _, _, _| panic!()).is_err());
    reject(root, [0; 32]);
    reject(root, [1; 32]);
    let (plan, token) = inspect(root, witness);
    assert_eq!(plan.guarded_files, 1);
    assert_eq!(plan.remaining(), 2);
    assert_ne!(token, prior);
    let apply = |n, proof: &[u8]| {
        review_closed_agent_member(root, witness, Some((ID, n, 1, 2, 1)), |_, _, _, raw| {
            raw == proof
        })
        .unwrap()
    };
    assert!(apply(4, &token).is_none());
    assert!(apply(0, &prior).is_none());
    assert!(
        review_closed_agent_member(root, witness, Some((ID, 0, 1, 2, 0)), |_, _, _, _| panic!())
            .unwrap()
            .is_none()
    );
    assert!(
        review_closed_agent_member(root, witness, Some((ID, 0, 1, 2, 1)), |_, _, _, _| false)
            .unwrap()
            .is_none()
    );
    let snapshot = || {
        [
            root.join(CONTROL),
            root.join(STATE),
            root.join(MAIN),
            root.join(OTHER),
            saved.join("0"),
            saved.join("3"),
            saved.join("4"),
            saved.join("previous-agent").join(MAIN),
            root.join(PRIOR).join(WAL),
            root.join(PRIOR).join(MAIN),
            root.join(PRIOR).join(OTHER),
        ]
        .map(|p| fs::read(p).unwrap())
    };
    let before = snapshot();
    write_private_atomic(&saved.join("4"), b"desktop", true).unwrap();
    assert!(apply(0, &token).is_none());
    let (_, fresh) = inspect(root, witness);
    assert_eq!(apply(0, &fresh).unwrap().0.remaining(), 1);
    assert_eq!(read_private(&saved.join("0"), 16).unwrap(), b"primary");
    assert!(read_private(&saved.join("3"), 16).is_err());
    assert!(apply(3, &fresh).is_none());
    assert_eq!(
        apply(3, &inspect(root, witness).1).unwrap().0.remaining(),
        0
    );
    assert_eq!(snapshot(), before);
    assert!(!root.join(INTENT).exists() && !root.join(".pending_restore").exists());
}

#[test]
#[ignore = "Hosted Windows only, stale records, unavailable evidence and changed roles"]
fn native_closed_ordinal_refuses_races_untrusted_writers_mismatched_guards_and_incomplete_sets() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for issue in 0..15 {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("profile");
        let (saved, witness) = complete(root);
        fs::remove_file(root.join(INTENT)).unwrap();
        fs::remove_dir_all(root.join(".pending_restore")).unwrap();
        let copy = saved.join("0");
        let rolling = root.join(PRIOR);
        let primary = fs::read(&copy).unwrap();
        let extra = saved.join("9");
        match issue {
            0 => {
                fs::remove_file(root.join(CONTROL)).unwrap();
            }
            1 => {
                write_private_atomic(
                    &root.join(STATE),
                    json!({"generation":ID,"formatVersion":1})
                        .to_string()
                        .as_bytes(),
                    true,
                )
                .unwrap();
            }
            2 => {
                fs::remove_file(rolling.join(OTHER)).unwrap();
            }
            3 => {
                fs::remove_file(saved.join("previous-agent").join(MAIN)).unwrap();
            }
            4 => {
                write_private_atomic(&saved.join("4"), b"other", true).unwrap();
            }
            5 => {
                write_private_atomic(&rolling.join(OTHER), b"other", true).unwrap();
            }
            6 => {
                fs::hard_link(&copy, saved.join("fake")).unwrap();
            }
            7 => {
                fs::remove_file(&copy).unwrap();
                broad(&saved, "0", "(A;;GW;;;WD)", &primary);
            }
            8 => {
                fs::remove_file(root.join(LOCK)).unwrap();
            }
            9 => {
                write_private_atomic(&extra, b"unrelated", false).unwrap();
            }
            10 => {
                write(&rolling, "notes.db", b"unexplained");
            }
            11 => {
                write_private_atomic(&rolling.join(WAL), b"other", true).unwrap();
            }
            12 => {
                let mut bytes = fs::read(root.join(CONTROL)).unwrap();
                bytes.push(b' ');
                write_private_atomic(&root.join(CONTROL), &bytes, true).unwrap();
            }
            13 | 14 => {
                assert!(
                    review_closed_agent_member(
                        root,
                        witness,
                        Some((ID, 0, 1, 2, 1)),
                        |_, _, _, _| {
                            if issue == 13 {
                                write(root, INTENT, b"returned");
                            } else {
                                create_sqlite_directory(&root.join(".pending_restore")).unwrap();
                            }
                            true
                        }
                    )
                    .is_err()
                );
            }
            _ => unreachable!(),
        }
        reject(root, witness);
        assert_eq!(fs::read(&copy).unwrap(), primary);
        assert!(read_private(&copy, 16).is_err());
    }
}

#[test]
#[ignore = "Hosted Windows only with isolated NTFS copies and original controls"]
fn native_retained_record_requires_three_absences_and_cannot_authorize_an_acl_change() {
    use crate::windows_private_files::pending_agent_restore::inspect_retained_members;
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = &temp.path().join("profile");
    let (saved, witness) = complete(root);
    let journal = fs::read(root.join(CONTROL)).unwrap();
    let check = || inspect_retained_members(root, witness, journal.as_slice());
    assert!(check().is_err());
    fs::remove_file(root.join(INTENT)).unwrap();
    assert!(check().is_err());
    fs::remove_dir_all(root.join(".pending_restore")).unwrap();
    assert!(check().is_err());
    fs::remove_file(root.join(CONTROL)).unwrap();
    reject(root, witness);
    assert!(inspect_retained_members(root, [0; 32], journal.as_slice()).is_err());
    assert!(inspect_retained_members(root, [1; 32], journal.as_slice()).is_err());
    let mut edited = journal.clone();
    edited.push(b' ');
    assert!(inspect_retained_members(root, witness, edited.as_slice()).is_err());

    for _ in 0..2 {
        let (plan, rotation, guarded) = check().unwrap();
        assert_eq!(plan.id, ID);
        assert_eq!(plan.guarded_files, 1);
        assert_eq!(plan.remaining(), 2);
        assert_eq!(plan.members.len(), 2);
        assert_eq!(rotation.published, [WAL, MAIN]);
        assert_eq!(guarded, 1);
        assert!(!root.join(CONTROL).exists());
        assert_eq!(fs::read(saved.join("0")).unwrap(), b"primary");
        assert_eq!(fs::read(saved.join("3")).unwrap(), b"pending");
        reject(root, witness);
    }
    write(root, INTENT, b"new");
    assert!(check().is_err());
    fs::remove_file(root.join(INTENT)).unwrap();
    create_sqlite_directory(&root.join(".pending_restore")).unwrap();
    assert!(check().is_err());
    fs::remove_dir(root.join(".pending_restore")).unwrap();
    let state = fs::read(root.join(STATE)).unwrap();
    write(
        root,
        STATE,
        json!({"formatVersion":1,"generation":ID})
            .to_string()
            .as_bytes(),
    );
    assert!(check().is_err());
    write(root, STATE, &state);
    assert!(check().is_ok());
    fs::write(saved.join("3"), b"changed").unwrap();
    assert!(check().is_err());
    assert!(!root.join(CONTROL).exists());
}

#[test]
#[ignore = "Hosted Windows only with isolated NTFS copies and independent evidence"]
fn r2554_only_published_primary_can_confirm_content_with_one_original_absent() {
    use crate::windows_private_files::pending_agent_restore::{
        inspect_retained_members, inspect_retained_published_primary,
    };
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = &temp.path().join("profile");
    let (saved, witness) = complete(root);
    let journal = fs::read(root.join(CONTROL)).unwrap();
    let read = |ordinal, hash: String| {
        let mut raw = format!("{hash}\n").into_bytes();
        raw.extend_from_slice(&journal);
        inspect_retained_published_primary(root, raw.as_slice(), witness, EPOCH, ID, ordinal)
    };
    let check = || read(0, hash(b"primary"));
    assert!(check().is_err());
    fs::remove_file(root.join(INTENT)).unwrap();
    fs::remove_dir_all(root.join(".pending_restore")).unwrap();
    fs::remove_file(root.join(CONTROL)).unwrap();
    assert!(check().is_err());
    let outside = temp.path().join("held");
    fs::rename(saved.join("0"), &outside).unwrap();
    assert!(inspect_retained_members(root, witness, journal.as_slice()).is_err());
    assert!(read(0, hash(b"wrong")).is_err());
    assert!(read(4, hash(b"primary")).is_err());
    for _ in 0..2 {
        let member = check().unwrap();
        assert_eq!(
            (member.id.as_str(), member.name, member.ordinal),
            (ID, MAIN, 0)
        );
        assert!(!saved.join("0").exists());
        assert!(!root.join(CONTROL).exists());
        assert_eq!(fs::read(root.join(PRIOR).join(MAIN)).unwrap(), b"primary");
        assert_eq!(fs::read(root.join(MAIN)).unwrap(), b"current");
    }
    write(root, INTENT, b"new");
    assert!(check().is_err());
    fs::remove_file(root.join(INTENT)).unwrap();
    write(&root.join(PRIOR), MAIN, b"changed");
    assert!(check().is_err());
    write(&root.join(PRIOR), MAIN, b"primary");
    assert!(check().is_ok());
    fs::rename(saved.join("3"), temp.path().join("held-wal")).unwrap();
    assert!(check().is_err());
    reject(root, witness);
}

#[test]
#[ignore = "Hosted Windows only with isolated numbered files on NTFS"]
fn native_unattributed_numbers_only_report_current_sharing_in_an_exclusive_numbered_folder() {
    use crate::windows_private_files::pending_agent_restore::inspect_unattributed_numbers;

    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    // Construct an independent numbered-only fixture. Never remove a
    // control file or a previous family to make a live profile eligible.
    for conflict in [
        "extra", "previous", "journal", "intent", "stage", "writable", "link",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("profile");
        create_sqlite_directory(root).unwrap();
        for name in ["backups", ".profile-locks"] {
            create_sqlite_directory(&root.join(name)).unwrap();
        }
        for name in [
            ".profile-use.lock",
            ".mobile-mode.lock",
            ".backup-operation.lock",
            LOCK,
            ".profile-locks/vault-operations.lock",
            "orchestration.writer.lock",
            MAIN,
            OTHER,
            "notes.db",
            "vault.db",
        ] {
            write(root, name, b"current");
        }
        write(
            root,
            STATE,
            json!({"formatVersion":1,"generation":EPOCH})
                .to_string()
                .as_bytes(),
        );
        let saved = root.join("backups").join(format!("restore-{ID}"));
        create_sqlite_directory(&saved).unwrap();
        let observe = || inspect_unattributed_numbers(root, ID, EPOCH);
        assert!(observe().is_err());
        write(&saved, "11", b"unclassified");
        broad(&saved, "3", "(A;;GR;;;WD)", b"unclassified");
        assert!(
            inspect_unattributed_numbers(root, ID, "31b4436f-441e-4627-a98d-302579666d19").is_err()
        );
        assert!(inspect_unattributed_numbers(root, EPOCH, ID).is_err());
        for path in [
            root.join(LOCK),
            root.join(".backup-operation.lock"),
            saved.join("3"),
        ] {
            let held = File::open(path).unwrap();
            assert!(observe().is_err());
            drop(held);
        }
        for _ in 0..2 {
            assert_eq!(observe().unwrap(), [(3, true), (11, false)]);
            assert!(read_private(&saved.join("3"), 16).is_err());
            assert_eq!(fs::read(saved.join("3")).unwrap(), b"unclassified");
            assert_eq!(
                read_private(&saved.join("11"), 16).unwrap(),
                b"unclassified"
            );
            assert_eq!(fs::read_dir(&saved).unwrap().count(), 2);
            assert!(!root.join(CONTROL).exists());
            assert!(!root.join(INTENT).exists());
            assert!(!root.join(".pending_restore").exists());
        }
        match conflict {
            "extra" => write(&saved, "01", b"unclassified"),
            "previous" => create_sqlite_directory(&saved.join("previous-agent")).unwrap(),
            "journal" => write(root, CONTROL, b"unclassified"),
            "intent" => write(root, INTENT, b"unclassified"),
            "stage" => create_sqlite_directory(&root.join(".pending_restore")).unwrap(),
            "writable" => broad(&saved, "0", "(A;;GW;;;WD)", b"unclassified"),
            "link" => fs::hard_link(saved.join("11"), temp.path().join("alias")).unwrap(),
            _ => unreachable!(),
        }
        assert!(observe().is_err(), "{conflict}");
    }
}
