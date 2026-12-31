//! Real NTFS handles and sharing only on an isolated Windows runner. The
//! CLI cannot create any of these intermediate directories or move a file.
use super::*;

fn partial(root: &Path) -> PathBuf {
    let saved = prepare(root);
    let rolling = root.join(PRIOR);
    write(&rolling, WAL, b"older wal");
    let mut control: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join(CONTROL)).unwrap()).unwrap();
    control["agent_copies"]["previous"][1] = json!(hash(b"older wal"));
    write_private_atomic(&root.join(CONTROL), control.to_string().as_bytes(), true).unwrap();
    // A valid initial set is still ineligible for the new scope.
    deny(root);
    let (_, original) = review(root);
    fs::rename(rolling.join(MAIN), saved.join("previous-agent").join(MAIN)).unwrap();
    refuse(root);
    assert!(apply(root, 0, 1, &original).is_none());
    saved
}

fn deny(root: &Path) {
    assert!(
        review_rotating_agent_member(root, None, |_, _, _| panic!("unsafe partial set")).is_err()
    );
}

fn preview(root: &Path) -> (JournalReview, RotationProgress, Vec<u8>) {
    let mut view = None;
    assert!(
        review_rotating_agent_member(root, None, |current, position, proof| {
            view = Some((current.clone(), position.clone(), proof.to_vec()));
            true
        })
        .unwrap()
        .is_none()
    );
    view.unwrap()
}

fn apply(
    root: &Path,
    ordinal: u32,
    steps: usize,
    expected: &[u8],
) -> Option<(JournalReview, RotationProgress)> {
    review_rotating_agent_member(root, Some((ID, ordinal, steps)), |_, _, evidence| {
        evidence == expected
    })
    .unwrap()
}

#[test]
#[ignore = "Hosted Windows with isolated NTFS DACL, same-byte replacements and interrupted copies"]
fn native_rotating_journal_pins_every_prefix_member_and_changes_only_one_selected_ordinal() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = &temp.path().join("partial");
    let saved = partial(root);
    let rolling = root.join(PRIOR);
    let archive = saved.join("previous-agent");
    let keep = root.join("backups/restore-9ee7d2d8-5a30-4b10-98fb-90036aa0fd66");
    create_sqlite_directory(&keep).unwrap();
    write(&keep, "0", b"unrelated");
    let retained = || {
        [
            saved.join("0"),
            saved.join("3"),
            saved.join("4"),
            archive.join(MAIN),
            root.join(CONTROL),
            root.join(INTENT),
            root.join(STATE),
            root.join(MAIN),
            root.join(".pending_restore/databases/orchestration.db"),
            keep.join("0"),
        ]
        .map(|path| fs::read(path).unwrap())
    };
    let unchanged = retained();
    let (original, first, token) = preview(root);
    assert_eq!(original.remaining(), 2);
    assert_eq!(original.guarded_files, 1);
    assert_eq!(first.completed_steps(), 1);
    assert_eq!(first.total_steps(), 4);
    assert_eq!(first.moved, [MAIN]);
    assert_eq!(first.remaining_old, [WAL]);
    assert_eq!(first.pending_publish, [WAL, MAIN]);
    assert!(first.published.is_empty());
    assert!(apply(root, 0, 2, &token).is_none());
    assert!(apply(root, 4, 1, &token).is_none());
    assert!(apply(root, 1, 1, &token).is_none());
    assert!(
        review_rotating_agent_member(root, Some((EPOCH, 0, 1)), |_, _, _| true)
            .unwrap()
            .is_none()
    );
    for item in [
        archive.join(MAIN),
        rolling.join(WAL),
        saved.join("3"),
        root.join(CONTROL),
        root.join(LOCK),
    ] {
        let held = File::open(item).unwrap();
        deny(root);
        drop(held);
    }
    write_private_atomic(&archive.join(MAIN), b"before", true).unwrap();
    assert!(
        apply(root, 0, 1, &token).is_none(),
        "even an identical replacement invalidates the review"
    );
    let (_, _, new) = preview(root);
    assert_ne!(new, token);
    let extra = rolling.join("agent-restore-unfinished");
    assert!(
        review_rotating_agent_member(root, Some((ID, 0, 1)), |_, _, _| {
            write_private_atomic(&extra, b"temporary", false).unwrap();
            true
        })
        .is_err()
    );
    deny(root);
    fs::remove_file(extra).unwrap();
    let (_, _, old) = preview(root);
    fs::rename(rolling.join(WAL), archive.join(WAL)).unwrap();
    assert!(apply(root, 0, 1, &old).is_none());
    let (_, second, all_moved) = preview(root);
    assert_eq!(second.completed_steps(), 2);
    assert_eq!(second.moved, [MAIN, WAL]);
    assert!(second.published.is_empty());
    write(&rolling, WAL, b"pending");
    assert!(apply(root, 0, 2, &all_moved).is_none());
    let (_, published, before) = preview(root);
    assert_eq!(published.completed_steps(), 3);
    assert_eq!(published.published, [WAL]);
    assert_eq!(published.pending_publish, [MAIN]);
    let original_wal = fs::read(archive.join(WAL)).unwrap();
    let new_wal = fs::read(rolling.join(WAL)).unwrap();
    let held = File::open(rolling.join(WAL)).unwrap();
    deny(root);
    drop(held);
    write_private_atomic(&rolling.join(WAL), &new_wal, true).unwrap();
    assert!(apply(root, 0, 3, &before).is_none());
    let (_, _, latest) = preview(root);
    let (current, after) = apply(root, 0, 3, &latest).unwrap();
    assert_eq!(current.remaining(), 1);
    assert_eq!(after, published);
    assert!(read_private(&saved.join("3"), 32).is_err());
    assert!(apply(root, 3, 3, &latest).is_none());
    assert!(apply(root, 0, 3, &latest).is_none());
    let (fresh, position, remaining) = preview(root);
    assert_eq!(fresh, current);
    assert_eq!(position, published);
    assert_eq!(apply(root, 3, 3, &remaining).unwrap().0.remaining(), 0);
    assert_eq!(retained(), unchanged);
    assert_eq!(fs::read(archive.join(WAL)).unwrap(), original_wal);
    assert_eq!(fs::read(rolling.join(WAL)).unwrap(), new_wal);
    assert!(!rolling.join(MAIN).exists());
    assert_eq!(preview(root).0.remaining(), 0);
    write(&rolling, MAIN, b"primary");
    deny(root);
    refuse(root);
    assert_eq!(retained(), unchanged);
}

#[test]
#[ignore = "Hosted Windows with isolated NTFS invalid predecessor, publication and competing access"]
fn native_rotating_journal_rejects_wrong_bytes_or_shared_guards_at_each_stage() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    for i in 0..11 {
        let root = &temp.path().join(format!("unsafe-{i}"));
        let saved = partial(root);
        let archive = saved.join("previous-agent");
        let rolling = root.join(PRIOR);
        let primary = saved.join("0");
        let before = fs::read(root.join(CONTROL)).unwrap();
        match i {
            0 => write_private_atomic(&archive.join(MAIN), b"changed", true).unwrap(),
            1 => write_private_atomic(&rolling.join(WAL), b"changed", true).unwrap(),
            2 => write(&rolling, MAIN, b"primary"),
            3 => write(&archive, WAL, b"older wal"),
            4 => fs::hard_link(archive.join(MAIN), root.join("alias")).unwrap(),
            5 => write(&archive, "unexpected", b"other"),
            6 | 7 => {
                fs::remove_file(archive.join(MAIN)).unwrap();
                broad(
                    &archive,
                    MAIN,
                    if i == 6 {
                        "(A;;GR;;;WD)"
                    } else {
                        "(A;;GW;;;WD)"
                    },
                    b"before",
                );
            }
            8 => {
                fs::remove_file(&primary).unwrap();
                broad(&saved, "0", "(A;;GW;;;WD)", b"primary");
            }
            _ => {
                fs::rename(rolling.join(WAL), archive.join(WAL)).unwrap();
                if i == 9 {
                    write(&rolling, WAL, b"wrong");
                } else {
                    broad(&rolling, WAL, "(A;;GR;;;WD)", b"pending");
                }
            }
        }
        deny(root);
        assert!(read_private(&primary, 32).is_err());
        assert_eq!(fs::read(root.join(CONTROL)).unwrap(), before);
    }
}

fn copies(
    root: &Path,
) -> (
    pending_agent_restore::CopiesReview,
    RotationProgress,
    Vec<u8>,
) {
    let mut preview = None;
    let current = pending_agent_restore::review_rotating_copies(root, None, |v, p, evidence| {
        preview = Some((v.clone(), p.clone(), evidence.to_vec()));
        false
    })
    .unwrap();
    assert!(current.is_none());
    preview.unwrap()
}

#[test]
#[ignore = "Requires isolated Windows NTFS handles and evidence for both read-shared families"]
fn native_rotating_copies_follow_the_old_suffix_then_bind_the_new_reverse_prefix() {
    use pending_agent_restore::{CopyFamily, review_rotating_copies};
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = &temp.path().join("rotating-copies");
    let saved = partial(root);
    let archive = saved.join("previous-agent");
    let rolling = root.join(PRIOR);
    fs::remove_file(archive.join(MAIN)).unwrap();
    fs::remove_file(rolling.join(WAL)).unwrap();
    broad(&archive, MAIN, "(A;;GR;;;WD)", b"before");
    broad(&rolling, WAL, "(A;;GR;;;WD)", b"older wal");
    let preserve = || {
        [
            root.join(CONTROL),
            root.join(INTENT),
            root.join(MAIN),
            root.join(STATE),
            saved.join("0"),
            saved.join("3"),
            saved.join("4"),
            archive.join(MAIN),
            root.join(".pending_restore/databases/orchestration.db"),
        ]
        .map(|p| fs::read(p).unwrap())
    };
    let original = preserve();
    deny(root);
    let (first, step, proof) = copies(root);
    assert_eq!(step.remaining_old, [WAL]);
    assert_eq!(first.copies.len(), 2);
    assert!(first.copies.iter().all(|c| c.shared_read));
    assert_eq!(first.numbered.remaining(), 2);
    let previous = first.copies[0];
    let wal = first.copies[1];
    assert_eq!(previous.family, CopyFamily::Previous);
    assert_eq!(wal.family, CopyFamily::Rolling);
    let apply = |target, expected: &[u8]| {
        review_rotating_copies(root, Some(&target), |_, _, v| v == expected).unwrap()
    };
    let changed = apply(wal, &proof).unwrap().0;
    assert!(changed.copies[0].shared_read);
    assert!(!changed.copies[1].shared_read);
    assert_eq!(read_private(&rolling.join(WAL), 32).unwrap(), b"older wal");
    assert!(apply(previous, &proof).is_none());
    let (_, _, old) = copies(root);
    fs::rename(rolling.join(WAL), archive.join(WAL)).unwrap();
    assert!(apply(previous, &old).is_none());
    let (gap, position, ticket) = copies(root);
    assert!(position.remaining_old.is_empty() && position.published.is_empty());
    assert!(gap.copies.iter().all(|c| c.family == CopyFamily::Previous));
    broad(&rolling, WAL, "(A;;GR;;;WD)", b"pending");
    assert!(apply(previous, &ticket).is_none());
    let (both, p, prefix) = copies(root);
    assert_eq!(p.pending_publish, [MAIN]);
    assert_eq!(both.copies.len(), 3);
    assert_eq!(both.copies[1].name, both.copies[2].name);
    assert!(apply(wal, &proof).is_none());
    assert!(apply(previous, &prefix).is_some());
    assert!(apply(both.copies[2], &prefix).is_none());
    let (latest, _, fresh) = copies(root);
    let (done, end) = apply(latest.copies[2], &fresh).unwrap();
    assert!(done.copies.iter().all(|v| !v.shared_read));
    assert_eq!(end, p);
    assert_eq!(done.numbered, first.numbered);
    assert_eq!(read_private(&archive.join(WAL), 32).unwrap(), b"older wal");
    assert_eq!(read_private(&rolling.join(WAL), 32).unwrap(), b"pending");
    assert_eq!(preview(root).0.remaining(), 2);
    assert!(!rolling.join(MAIN).exists());
    assert_eq!(preserve(), original);
    write(&rolling, MAIN, b"primary");
    assert!(review_rotating_copies(root, None, |_, _, _| panic!()).is_err());
}

#[test]
#[ignore = "Requires isolated Windows NTFS DACL and same-byte replacements during interrupted rotation"]
fn native_rotating_copies_reject_record_loss_aliases_busy_handles_and_new_entries() {
    use pending_agent_restore::review_rotating_copies;
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    for i in 0..10 {
        let root = &temp.path().join(format!("refuse-{i}"));
        let saved = partial(root);
        let archive = saved.join("previous-agent");
        let rolling = root.join(PRIOR);
        fs::remove_file(archive.join(MAIN)).unwrap();
        broad(&archive, MAIN, "(A;;GR;;;WD)", b"before");
        let (view, _, old) = copies(root);
        let target = view.copies[0];
        let act = || review_rotating_copies(root, Some(&target), |_, _, proof| proof == old);
        match i {
            0 => fs::remove_file(root.join(INTENT)).unwrap(),
            1 => fs::remove_file(root.join(CONTROL)).unwrap(),
            2 => fs::hard_link(archive.join(MAIN), root.join("alias")).unwrap(),
            3 => write_private_atomic(&rolling.join(WAL), b"changed", true).unwrap(),
            4 => write(&rolling, MAIN, b"primary"),
            5 => {
                fs::remove_file(archive.join(MAIN)).unwrap();
                broad(&archive, MAIN, "(A;;GW;;;WD)", b"before");
            }
            6 => {
                let held = File::open(saved.join("3")).unwrap();
                assert!(act().is_err());
                drop(held);
                assert!(read_private(&archive.join(MAIN), 32).is_err());
                continue;
            }
            7 => {
                write_private_atomic(&rolling.join(WAL), b"older wal", true).unwrap();
                assert!(act().unwrap().is_none());
                assert!(read_private(&archive.join(MAIN), 32).is_err());
                continue;
            }
            8 => {
                assert!(
                    review_rotating_copies(root, Some(&target), |_, _, _| {
                        write(&archive, "extra", b"never approved");
                        true
                    })
                    .is_err()
                );
            }
            _ => fs::remove_file(root.join(".pending_restore/databases/orchestration.db")).unwrap(),
        }
        assert!(act().is_err());
        assert!(read_private(&archive.join(MAIN), 32).is_err());
        assert!(read_private(&saved.join("0"), 32).is_err());
    }
}
