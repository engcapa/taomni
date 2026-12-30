use super::*;

const ID: &str = "20000000-0000-4000-b000-000000000001";
const ROOT: &str = r"C:\private owner\profile";

fn command(write: bool, count: usize) -> Vec<String> {
    let mut args: Vec<String> = vec![
        if write { PROTECT_FINISHED } else { FINISHED }.into(),
        ID.into(),
        "--staged-files".into(),
        count.to_string(),
        "--commit-sha256".into(),
        "1".repeat(64),
        "--stage-sha256".into(),
        "2".repeat(64),
        "--cleanup-sha256".into(),
        "3".repeat(64),
        "--verified-independent-record".into(),
    ];
    if write {
        args.extend(
            [
                "--verified-cleanup-complete",
                "--family",
                "previous",
                "--agent-file",
                AGENT[0],
                "--bytes",
                "77",
                "--verified-both-families",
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
fn r1141_closed_copy_preview_and_each_change_need_three_distinct_original_records() {
    for n in 0..=4 {
        for write in [false, true] {
            let args = command(write, n);
            if !(1..=3).contains(&n) {
                assert!(option(&args).is_none());
                continue;
            }
            let parsed = option(&args).unwrap();
            assert_eq!(parsed.records.original, n);
            assert_eq!(parsed.records.cleared, n);
            assert_eq!(parsed.records.tail, None);
            assert_eq!(parsed.cleanup, Some([0x33; 32]));
            assert_eq!(parsed.selected.is_some(), write);
            for at in 0..args.len() {
                let mut short = args.clone();
                short.remove(at);
                assert!(option(&short).is_none(), "missing {at}");
                let mut repeated = args.clone();
                repeated.insert(at, args[at].clone());
                assert!(option(&repeated).is_none(), "duplicate {at}");
            }
        }
    }
}

#[test]
fn r1141_neither_prefix_nor_offline_numbered_permissions_can_be_reused_for_completed_copies() {
    let args = command(true, 3);
    for (at, bad) in [
        (0, APPLY),
        (0, INSPECT),
        (0, "--agent-closed-member"),
        (0, FINISHED),
        (1, "../backup"),
        (2, "--cleared"),
        (3, "03"),
        (8, "--tail-sha256"),
        (11, "--verified-stage-absent"),
        (13, "active"),
        (15, "notes.db"),
        (15, "../orchestration.db"),
        (17, "0"),
        (17, "077"),
        (23, "./profile"),
    ] {
        let mut changed = args.clone();
        changed[at] = bad.into();
        assert!(option(&changed).is_none(), "{at} {bad}");
    }
    for at in [5, 7, 9] {
        for invalid in [
            "0".repeat(64),
            "A".repeat(64),
            "1".repeat(63),
            args[if at == 5 { 7 } else { 5 }].clone(),
        ] {
            let mut bad = args.clone();
            bad[at] = invalid;
            assert!(option(&bad).is_none());
        }
    }
}

#[test]
fn r1141_closed_copy_approval_binds_the_role_cleanup_and_entire_surviving_snapshot() {
    let read = command(false, 2);
    let inspect = option(&read).unwrap();
    let write = command(true, 2);
    let action = option(&write).unwrap();
    let row = action.selected.as_ref().unwrap();
    let proof = b"reviewed with both families and original files";
    let actual = ticket(&inspect, "previous", AGENT[0], 77, proof);
    assert_eq!(
        actual,
        ticket(&action, row.family, row.name, row.size, proof)
    );
    for (family, file, size) in [
        ("rolling", AGENT[0], 77),
        ("previous", AGENT[1], 77),
        ("previous", AGENT[0], 76),
    ] {
        assert_ne!(actual, ticket(&action, family, file, size, proof));
    }
    assert_ne!(
        actual,
        ticket(&inspect, "previous", AGENT[0], 77, b"changed")
    );
    for index in [3, 5, 7, 9, 12] {
        let mut changed = read.clone();
        changed[index] = match index {
            3 => "3".into(),
            12 => r"C:\another".into(),
            _ => "5".repeat(64),
        };
        assert_ne!(
            actual,
            ticket(&option(&changed).unwrap(), "previous", AGENT[0], 77, proof)
        );
    }
    let mut partial = read.clone();
    partial[0] = INSPECT.into();
    partial[8] = "--tail-sha256".into();
    partial.splice(4..4, ["--cleared".into(), "1".into()]);
    assert_ne!(
        actual,
        ticket(&option(&partial).unwrap(), "previous", AGENT[0], 77, proof)
    );
}
