use super::*;

const ROOT: &str = r"C:\primary profile";
const ID: &str = "20000000-0000-4000-b000-000000000001";
const MAIN: &str = "orchestration.db";
const WAL: &str = "orchestration.db-wal";

fn command(state: &str, numbers: [&str; 4]) -> Vec<String> {
    let [rolling, numbered, changed, deleted] = numbers;
    [
        APPLY,
        "--original-state",
        state,
        ID,
        "--rolling-files",
        rolling,
        "--numbered-files",
        numbered,
        "--replaced-primaries",
        changed,
        "--removed-sidecars",
        deleted,
        "--verified-original-intent",
        "--family",
        "rolling",
        "--agent-file",
        WAL,
        "--bytes",
        "9",
        VERIFY,
        "--verified-all-members",
        "--verified-original-journal",
        "--verified-read-only-history",
        "--profile-dir",
        ROOT,
        "--confirm-review",
        &"a".repeat(64),
        "--json",
    ]
    .map(str::to_owned)
    .to_vec()
}

#[test]
fn r1461_inspection_never_infers_an_original_phase_or_accepts_change_authority() {
    for (name, phase) in [
        ("committed", Phase::Committed),
        ("replacing", Phase::Replacing),
        ("unchanged", Phase::Unchanged),
    ] {
        let args = [
            INSPECT,
            "--original-state",
            name,
            "--profile-dir",
            ROOT,
            "--json",
        ]
        .map(str::to_owned);
        assert_eq!(
            option(&args),
            Some(Action {
                phase,
                profile: ROOT,
                approval: None
            })
        );
        for i in 0..args.len() {
            let mut bad = args.to_vec();
            bad.remove(i);
            assert!(option(&bad).is_none());
        }
        let mut bad = args.to_vec();
        bad.splice(5..5, ["--confirm-review".to_string(), "a".repeat(64)]);
        assert!(option(&bad).is_none());
        let mut edit = command(name, ["2", "3", "0", "0"]);
        if phase == Phase::Replacing {
            edit[9] = "1".into();
            edit[11] = "1".into();
        }
        let parsed = option(&edit).unwrap();
        assert_eq!(parsed.phase, phase);
        assert_eq!(parsed.profile, ROOT);
        assert_eq!(parsed.approval.unwrap().selected.name, WAL);
        for i in 0..edit.len() {
            let mut bad = edit.clone();
            bad.remove(i);
            assert!(option(&bad).is_none(), "removed {i}");
        }
        for (slot, text) in [
            (0, INSPECT),
            (1, "--state"),
            (2, "any"),
            (3, "../saved"),
            (5, "02"),
            (7, "13"),
            (9, "-1"),
            (11, "00"),
            (14, "previous"),
            (16, "notes.db"),
            (18, "+9"),
            (19, "--verified-both-families"),
            (24, "relative"),
            (26, "not-a-ticket"),
        ] {
            let mut bad = edit.clone();
            bad[slot] = text.into();
            assert!(option(&bad).is_none(), "accepted {slot}");
        }
    }
}

#[test]
fn r1461_original_count_limits_require_a_compatible_prefix_and_rolling_primary() {
    for state in ["committed", "unchanged"] {
        for counts in [
            ["1", "1", "0", "0"],
            ["5", "1", "0", "0"],
            ["2", "0", "0", "0"],
            ["4", "12", "1", "0"],
            ["2", "2", "0", "1"],
        ] {
            assert!(option(&command(state, counts)).is_none());
        }
        let mut primary = command(state, ["1", "1", "0", "0"]);
        primary[16] = MAIN.into();
        assert!(option(&primary).is_some());
        primary[18] = "0".into();
        assert!(option(&primary).is_none());
    }
    for counts in [
        ["4", "12", "3", "9"],
        ["2", "1", "1", "0"],
        ["3", "5", "2", "2"],
    ] {
        assert!(option(&command("replacing", counts)).is_some());
    }
    for counts in [
        ["2", "12", "2", "7"],
        ["4", "11", "3", "9"],
        ["2", "12", "0", "0"],
        ["2", "12", "4", "0"],
        ["2", "2", "2", "1"],
    ] {
        assert!(option(&command("replacing", counts)).is_none());
    }
}

#[test]
fn r1461_original_ticket_binds_one_phase_full_inventory_and_one_selected_member() {
    let n = Counts {
        rolling: 2,
        numbered: 3,
        replaced: 1,
        removed: 1,
    };
    let make = |phase, counts| ticket(ROOT, phase, ID, counts, WAL, 9, b"owner-and-controls");
    let good = make(Phase::Replacing, n);
    assert_eq!(good.len(), 64);
    assert_ne!(good, make(Phase::Committed, n));
    assert_ne!(good, make(Phase::Unchanged, n));
    for other in [
        Counts { rolling: 3, ..n },
        Counts { numbered: 4, ..n },
        Counts { replaced: 2, ..n },
        Counts { removed: 0, ..n },
    ] {
        assert_ne!(good, make(Phase::Replacing, other));
    }
    for (root, id, name, bytes, proof) in [
        (r"C:\other", ID, WAL, 9, "owner-and-controls"),
        (
            ROOT,
            "20000000-0000-4000-b000-000000000002",
            WAL,
            9,
            "owner-and-controls",
        ),
        (ROOT, ID, MAIN, 9, "owner-and-controls"),
        (ROOT, ID, WAL, 8, "owner-and-controls"),
        (ROOT, ID, WAL, 9, "new-inode"),
    ] {
        assert_ne!(
            good,
            ticket(root, Phase::Replacing, id, n, name, bytes, proof.as_bytes())
        );
    }
}
