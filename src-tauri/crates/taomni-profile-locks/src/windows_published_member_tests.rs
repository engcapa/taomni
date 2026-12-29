//! Synthetic NTFS profiles only on the Windows hosted runner. Keep the
//! existing initial and partial fixtures and approvals independent.
use super::*;

fn deny(root: &Path) {
    assert!(
        review_published_agent_member(root, None, |_, _, _, _| panic!("unverified publication"))
            .is_err()
    );
}

fn preview(root: &Path) -> (JournalReview, RotationProgress, usize, Vec<u8>) {
    let mut seen = None;
    let result = review_published_agent_member(root, None, |plan, progress, count, proof| {
        seen = Some((plan.clone(), progress.clone(), count, proof.to_vec()));
        true
    })
    .unwrap();
    assert!(result.is_none());
    seen.unwrap()
}

fn protect(
    root: &Path,
    n: u32,
    moved: usize,
    published: usize,
    evidence: &[u8],
) -> Option<(JournalReview, RotationProgress, usize)> {
    review_published_agent_member(root, Some((ID, n, moved, published)), |_, _, _, proof| {
        proof == evidence
    })
    .unwrap()
}

fn publish(root: &Path) -> PathBuf {
    let saved = prepare(root);
    let previous = saved.join("previous-agent");
    let rolling = root.join(PRIOR);
    fs::rename(rolling.join(MAIN), previous.join(MAIN)).unwrap();
    write(&rolling, WAL, b"pending");
    write(&rolling, MAIN, b"primary");
    saved
}

#[test]
#[ignore = "Hosted Windows NTFS with the real private file policy and a complete Agent set"]
fn native_published_member_verifies_visible_compatibility_copies_and_pins_both_agent_families() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    let root = &temp.path().join("profile");
    let saved = prepare(root);
    let rolling = root.join(PRIOR);
    let previous = saved.join("previous-agent");
    let other = root.join("backups/restore-fcb95023-02d2-4675-b69b-87556649a020");
    create_sqlite_directory(&other).unwrap();
    write(&other, "0", b"unrelated");
    deny(root);
    let (_, old) = review(root);
    fs::rename(rolling.join(MAIN), previous.join(MAIN)).unwrap();
    deny(root);
    write(&rolling, WAL, b"pending");
    deny(root);
    let mut during = Vec::new();
    review_rotating_agent_member(root, None, |_, _, proof| {
        during = proof.to_vec();
        false
    })
    .unwrap();
    write(&rolling, MAIN, b"primary");
    refuse(root);
    assert!(review_rotating_agent_member(root, None, |_, _, _| panic!("terminal")).is_err());
    assert!(review_restore_parent_acl(root, ID, true, |_, _, _| panic!("journal")).is_err());
    let (plan, phase, n, before) = preview(root);
    assert_eq!(plan.remaining(), 2);
    assert_eq!(plan.guarded_files, 1);
    assert_eq!(phase.moved, [MAIN]);
    assert_eq!(phase.published, [WAL, MAIN]);
    assert!(phase.remaining_old.is_empty() && phase.pending_publish.is_empty());
    assert_eq!(n, 0);
    for token in [&old, &during] {
        assert!(protect(root, 0, 1, 2, token).is_none());
    }
    assert!(protect(root, 0, 0, 2, &before).is_none());
    assert!(protect(root, 0, 1, 1, &before).is_none());
    assert!(protect(root, 4, 1, 2, &before).is_none());
    assert!(
        review_published_agent_member(root, Some((EPOCH, 0, 1, 2)), |_, _, _, _| true)
            .unwrap()
            .is_none()
    );
    write(&rolling, OTHER, b"desktop");
    assert!(protect(root, 0, 1, 2, &before).is_none());
    let (_, complete, matched, evidence) = preview(root);
    assert_eq!(complete, phase);
    assert_eq!(matched, 1);
    let unchanged = || {
        [
            root.join(CONTROL),
            root.join(STATE),
            root.join(INTENT),
            root.join(MAIN),
            root.join(".pending_restore/databases/orchestration.db"),
            root.join(".pending_restore/databases/taomni.db"),
            root.join(OTHER),
            saved.join("0"),
            saved.join("3"),
            saved.join("4"),
            previous.join(MAIN),
            rolling.join(MAIN),
            rolling.join(WAL),
            rolling.join(OTHER),
            other.join("0"),
        ]
        .map(|path| fs::read(path).unwrap())
    };
    let original = unchanged();
    for file in [
        previous.join(MAIN),
        rolling.join(MAIN),
        rolling.join(WAL),
        rolling.join(OTHER),
        saved.join("4"),
        saved.join("3"),
        root.join(LOCK),
        root.join(CONTROL),
        root.join(INTENT),
    ] {
        let held = File::open(file).unwrap();
        deny(root);
        drop(held);
    }
    write_private_atomic(&rolling.join(MAIN), b"primary", true).unwrap();
    assert!(protect(root, 0, 1, 2, &evidence).is_none());
    let extra = previous.join("unexpected");
    assert!(
        review_published_agent_member(root, Some((ID, 0, 1, 2)), |_, _, _, _| {
            write_private_atomic(&extra, b"unexpected", false).unwrap();
            true
        })
        .is_err()
    );
    deny(root);
    fs::remove_file(extra).unwrap();
    let (_, _, _, review) = preview(root);
    assert!(read_private(&saved.join("0"), 32).is_err());
    let result = protect(root, 0, 1, 2, &review).unwrap();
    assert_eq!(result.0.remaining(), 1);
    assert_eq!(result.1, phase);
    assert_eq!(result.2, matched);
    assert!(protect(root, 3, 1, 2, &review).is_none());
    assert_eq!(read_private(&saved.join("0"), 32).unwrap(), b"primary");
    assert!(read_private(&saved.join("3"), 32).is_err());
    let (_, _, _, next) = preview(root);
    assert_eq!(protect(root, 3, 1, 2, &next).unwrap().0.remaining(), 0);
    assert!(protect(root, 3, 1, 2, &next).is_none());
    assert_eq!(preview(root).0.remaining(), 0);
    assert_eq!(read_private(&saved.join("3"), 32).unwrap(), b"pending");
    assert_eq!(unchanged(), original);
}

#[test]
#[ignore = "Hosted Windows negative NTFS fixtures for final publication and active journals"]
fn native_published_member_requires_original_private_controls_and_every_matching_immutable_copy() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp = tempfile::tempdir().unwrap();
    for i in 0..17 {
        let root = &temp.path().join(format!("unsafe-{i}"));
        let saved = publish(root);
        let rolling = root.join(PRIOR);
        let previous = saved.join("previous-agent");
        let primary = saved.join("0");
        let control = root.join(CONTROL);
        match i {
            0 => fs::remove_file(root.join(INTENT)).unwrap(),
            1 => fs::remove_file(&control).unwrap(),
            2 => fs::remove_file(rolling.join(WAL)).unwrap(),
            3 => fs::remove_file(previous.join(MAIN)).unwrap(),
            4 => write_private_atomic(&rolling.join(MAIN), b"incorrect", true).unwrap(),
            5 => write_private_atomic(&previous.join(MAIN), b"changed", true).unwrap(),
            6 => write(&rolling, OTHER, b"foreign generation"),
            7 => write(&rolling, "taomni.db-journal", b"sidecar"),
            8 => fs::hard_link(&primary, root.join("extra")).unwrap(),
            9 => write(&rolling, "orchestration.db-journal", b"extra"),
            10 => {
                fs::remove_file(&primary).unwrap();
                broad(&saved, "0", "(A;;GW;;;WD)", b"primary");
            }
            11 => broad(&rolling, OTHER, "(A;;GR;;;WD)", b"desktop"),
            12 => {
                fs::remove_file(rolling.join(MAIN)).unwrap();
                broad(&rolling, MAIN, "(A;;GR;;;WD)", b"primary");
            }
            13 => write_private_atomic(&saved.join("4"), b"changed", true).unwrap(),
            14 => write_private_atomic(
                &root.join(".pending_restore/databases/taomni.db"),
                b"change",
                true,
            )
            .unwrap(),
            15 => fs::remove_file(root.join(LOCK)).unwrap(),
            _ => {
                let mut json: serde_json::Value =
                    serde_json::from_slice(&fs::read(&control).unwrap()).unwrap();
                json["committed"] = json!(false);
                write_private_atomic(&control, json.to_string().as_bytes(), true).unwrap();
            }
        }
        let before = fs::read(&control).ok();
        deny(root);
        assert!(read_private(&primary, 32).is_err());
        assert_eq!(fs::read(&primary).unwrap(), b"primary");
        assert_eq!(fs::read(&control).ok(), before);
    }
}
