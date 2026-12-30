use super::*;

const ID: &str = "20000000-0000-4000-b000-000000000001";
const ROOT: &str = r"C:\private owner\profile";

fn command(write: bool, total: usize, cleared: usize) -> Vec<String> {
    let mut args = vec![
        if write { APPLY } else { INSPECT }.into(),
        ID.into(),
        "--staged-files".into(),
        total.to_string(),
        "--cleared".into(),
        cleared.to_string(),
        "--commit-sha256".into(),
        "1".repeat(64),
        "--stage-sha256".into(),
        "2".repeat(64),
    ];
    if cleared > 0 {
        args.extend(["--tail-sha256".into(), "3".repeat(64)]);
    }
    args.push("--verified-independent-record".into());
    if write {
        args.extend(
            [
                "--ordinal",
                if total == 3 { "7" } else { "3" },
                "--agent-file",
                "orchestration.db-wal",
                "--bytes",
                "239",
                "--verified-all-members",
                "--verified-original-journal",
                "--verified-read-only-history",
            ]
            .map(str::to_owned),
        );
    }
    args.extend(["--profile-dir".into(), ROOT.into()]);
    if write {
        args.extend(["--confirm-review".into(), "4".repeat(64)]);
    }
    args.push("--json".into());
    args
}

#[test]
fn r961_staging_and_numeric_copy_reviews_are_separate_and_every_argument_is_mandatory() {
    for total in 1..=3 {
        for cleared in 0..total {
            for write in [false, true] {
                let mut args = command(write, total, cleared);
                let action = option(&args).unwrap();
                assert_eq!(
                    (action.id, action.profile, action.original, action.cleared),
                    (ID, ROOT, total, cleared)
                );
                assert_eq!(action.tail.is_some(), cleared > 0);
                if write {
                    assert_eq!(
                        action.selected,
                        Some(Selection {
                            ordinal: if total == 3 { 7 } else { 3 },
                            name: AGENT[3],
                            size: 239,
                            token: &"4".repeat(64)
                        })
                    );
                } else {
                    assert!(action.selected.is_none());
                }
                for n in 0..args.len() {
                    let mut bad = args.clone();
                    bad.remove(n);
                    assert!(option(&bad).is_none(), "omission {n}");
                }
                for other in [
                    "--staged-group",
                    "--agent-closed-member",
                    "--protect-staged-tail",
                    "--agent-journal-member",
                ] {
                    args[0] = other.into();
                    assert!(option(&args).is_none());
                }
            }
        }
    }
    for (total, cleared) in [(0, 0), (3, 3), (4, 1), (2, 2), (1, 1)] {
        assert!(option(&command(false, total, cleared)).is_none());
    }
}

#[test]
fn r961_staged_ordinal_refuses_foreign_or_ambiguous_names_lengths_custody_and_prefixes() {
    let args = command(true, 2, 1);
    let replace = |flag: &str, value: &str| {
        let mut bad = args.clone();
        let at = bad.iter().position(|v| v == flag).unwrap();
        bad[at + 1] = value.into();
        assert!(option(&bad).is_none(), "{flag} {value}");
    };
    for name in [
        "taomni.db",
        "notes.db",
        "orchestration.DB",
        "3",
        "orchestration.db:stream",
        "..\\orchestration.db",
        "",
    ] {
        replace("--agent-file", name);
    }
    for n in ["0", "1", "2", "4", "7", "8", "03", "-1", "+1", " 2", "2.0"] {
        replace("--ordinal", n);
    }
    for n in ["-1", "02", "+1", "8589934593", "18446744073709551616"] {
        replace("--bytes", n);
    }
    for flag in [
        "--stage-sha256",
        "--tail-sha256",
        "--commit-sha256",
        "--confirm-review",
    ] {
        for value in [
            "0".repeat(64),
            "F".repeat(64),
            "e".repeat(63),
            "a".repeat(65),
        ] {
            replace(flag, &value);
        }
    }
    replace("--commit-sha256", &"2".repeat(64));
    replace("--tail-sha256", &"2".repeat(64));
    replace("--tail-sha256", &"1".repeat(64));
    replace("--cleared", "0");
    replace("--profile-dir", "relative");
    let mut primary = args.clone();
    let n = primary.iter().position(|value| value == "--bytes").unwrap();
    primary[n - 3] = "0".into();
    primary[n - 1] = AGENT[0].into();
    assert!(option(&primary).is_some());
    primary[n + 1] = "0".into();
    assert!(option(&primary).is_none());
    for original in [1, 2, 3] {
        for (n, expected) in [
            "orchestration.db",
            "orchestration.db-journal",
            "orchestration.db-shm",
            "orchestration.db-wal",
        ]
        .into_iter()
        .enumerate()
        {
            let mut act = command(true, original, 0);
            let i = act.iter().position(|v| v == "--ordinal").unwrap();
            act[i + 3] = expected.into();
            for slot in 0..12 {
                act[i + 1] = slot.to_string();
                assert_eq!(
                    option(&act).is_some(),
                    slot == n + if original == 3 { 4 } else { 0 }
                );
            }
        }
    }
}

#[test]
fn r961_only_a_fresh_ordinal_ticket_binds_the_entire_stage_and_named_copy() {
    let args = command(false, 3, 1);
    let mut action = option(&args).unwrap();
    let make = |a: &Action<'_>| ticket(a, 4, AGENT[0], 15, b"both inventories");
    let expected = make(&action);
    assert!(digest(&expected).is_some());
    assert_ne!(
        expected,
        super::super::journal_member::digest(ROOT, ID, 4, AGENT[0], b"both inventories")
    );
    assert_ne!(
        expected,
        ticket(&action, 5, AGENT[0], 15, b"both inventories")
    );
    assert_ne!(
        expected,
        ticket(&action, 4, AGENT[1], 15, b"both inventories")
    );
    assert_ne!(
        expected,
        ticket(&action, 4, AGENT[0], 16, b"both inventories")
    );
    assert_ne!(
        expected,
        ticket(&action, 4, AGENT[0], 15, b"other contents")
    );
    for n in 0..7 {
        let mut changed = option(&args).unwrap();
        match n {
            0 => changed.commit = [7; 32],
            1 => changed.stage = [7; 32],
            2 => changed.tail = Some([7; 32]),
            3 => changed.profile = r"C:\other",
            4 => changed.id = "20000000-0000-4000-b000-000000000002",
            5 => changed.original = 2,
            _ => changed.cleared = 0,
        }
        assert_ne!(expected, make(&changed));
    }
    action.tail = None;
    assert_ne!(expected, make(&action));
}
