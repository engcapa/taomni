use super::*;

const ROOT: &str = r"C:\primary profile";
const ID: &str = "20000000-0000-4000-b000-000000000001";

fn command(write: bool) -> Vec<String> {
    let mut a = if write {
        vec![
            APPLY,
            ID,
            "--moved-files",
            "1",
            "--published-files",
            "3",
            "--published-companions",
            "2",
            "--verified-original-intent",
            "--family",
            "previous",
            "--agent-file",
            "orchestration.db",
            "--bytes",
            "120",
            "--verified-both-families",
            "--verified-all-members",
            "--verified-original-journal",
            "--verified-read-only-history",
        ]
    } else {
        vec![INSPECT]
    };
    a.extend(["--profile-dir", ROOT]);
    let mut v = a.into_iter().map(str::to_owned).collect::<Vec<_>>();
    if write {
        v.extend(["--confirm-review".into(), "a".repeat(64)]);
    }
    v.push("--json".into());
    v
}

#[test]
fn r1321_original_intent_copy_mode_cannot_be_inferred_from_other_recovery_modes() {
    let preview = command(false);
    assert!(option(&preview).unwrap().approval.is_none());
    assert!(super::super::option(&preview).is_none());
    let args = command(true);
    let choice = option(&args).unwrap().approval.unwrap();
    assert_eq!(
        choice.counts,
        Counts {
            moved: 1,
            published: 3,
            companions: 2
        }
    );
    assert_eq!(choice.selected.family, "previous");
    assert_eq!(choice.selected.size, 120);
    assert!(super::super::option(&args).is_none());
    for i in 0..args.len() {
        let mut bad = args.clone();
        bad.remove(i);
        assert!(option(&bad).is_none(), "removed {i}");
        let mut duplicate = args.clone();
        duplicate.insert(i, args[i].clone());
        assert!(option(&duplicate).is_none(), "duplicated {i}");
    }
    for extra in [
        "--include-profile-root",
        "--verified-independent-record",
        "--staged-files",
        "--ordinal",
        "--verified-original-intent",
    ] {
        let mut bad = preview.clone();
        bad.insert(1, extra.into());
        assert!(option(&bad).is_none());
    }
}

#[test]
fn r1321_publication_requires_canonical_counts_named_family_exact_file_and_local_profile() {
    for (i, wrong) in [
        (0, "--protect-closed-copy"),
        (1, "invalid"),
        (3, "01"),
        (3, "5"),
        (3, "0"),
        (5, "0"),
        (5, "5"),
        (7, "9"),
        (7, "+1"),
        (10, "numbered"),
        (12, "orchestration.db/"),
        (12, "taomni.db"),
        (14, "0120"),
        (14, "0"),
        (14, "8589934593"),
        (20, "relative"),
        (22, "bad"),
    ] {
        let mut args = command(true);
        args[i] = wrong.into();
        assert!(option(&args).is_none(), "accepted {i} {wrong}");
    }
    let mut args = command(true);
    args[10] = "rolling".into();
    args[3] = "0".into();
    args[7] = "8".into();
    args[12] = "orchestration.db-wal".into();
    args[14] = "0".into();
    assert!(option(&args).is_some());
}

#[test]
fn r1321_original_intent_decision_binds_path_id_progress_family_size_and_entire_snapshot() {
    let n = Counts {
        moved: 1,
        published: 3,
        companions: 2,
    };
    let mut tickets = std::collections::BTreeSet::new();
    let mut add = |profile, id, n, family, name, bytes, proof| {
        assert!(tickets.insert(ticket(profile, id, n, family, name, bytes, proof)))
    };
    for counts in [
        n,
        Counts { moved: 3, ..n },
        Counts { published: 2, ..n },
        Counts { companions: 1, ..n },
    ] {
        add(
            ROOT,
            ID,
            counts,
            "rolling",
            "orchestration.db",
            120,
            b"snapshot",
        );
    }
    add(
        ROOT,
        ID,
        n,
        "previous",
        "orchestration.db",
        120,
        b"snapshot",
    );
    add(
        ROOT,
        ID,
        n,
        "rolling",
        "orchestration.db-wal",
        120,
        b"snapshot",
    );
    add(ROOT, ID, n, "rolling", "orchestration.db", 121, b"snapshot");
    add(
        ROOT,
        ID,
        n,
        "rolling",
        "orchestration.db",
        120,
        b"new proof",
    );
    add(
        ROOT,
        "20000000-0000-4000-b000-000000000002",
        n,
        "rolling",
        "orchestration.db",
        120,
        b"snapshot",
    );
    add(
        r"C:\other",
        ID,
        n,
        "rolling",
        "orchestration.db",
        120,
        b"snapshot",
    );
}
