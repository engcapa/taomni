use super::*;

const ID: &str = "20000000-0000-4000-b000-000000000001";
const ROOT: &str = r"C:\private owner\profile";

fn command(apply: bool, files: usize, cleared: usize, name: &str) -> Vec<String> {
    let mut result = vec![
        if apply {
            APPLY.to_owned()
        } else {
            INSPECT.to_owned()
        },
        name.into(),
        ID.into(),
        "--staged-files".into(),
        files.to_string(),
        "--cleared".into(),
        cleared.to_string(),
    ];
    let three = files == 3 && cleared == 0;
    if apply {
        let shared = if three { ALL.join(",") } else { BOTH.join(",") };
        result.extend(
            [
                "--sizes",
                if three { "10,20,30" } else { "20,30" },
                "--read-shared",
                &shared,
                "--numbered-files",
                "4",
                "--previous-files",
                "0",
                "--verified-all-members",
                "--verified-original-journal",
                "--verified-read-only-history",
            ]
            .map(str::to_owned),
        );
    }
    result.extend([
        "--commit-sha256".into(),
        "1".repeat(64),
        "--stage-sha256".into(),
        "2".repeat(64),
    ]);
    if cleared != 0 {
        result.extend(["--tail-sha256".into(), "3".repeat(64)]);
    }
    result.extend(["--verified-independent-record", "--profile-dir", ROOT].map(str::to_owned));
    if apply {
        result.extend(["--confirm-review".into(), "4".repeat(64)]);
    }
    result.push("--json".to_owned());
    result
}

fn replace(args: &mut [String], key: &str, next: &str) {
    let n = args.iter().position(|s| s == key).unwrap();
    args[n + 1] = next.to_owned();
}

#[test]
fn r911_group_only_accepts_ordered_complete_and_original_first_cleanup_members() {
    for apply in [false, true] {
        for files in 1..=4 {
            for step in 0..=3 {
                for role in [
                    "orchestration.db",
                    "taomni.db",
                    "notes.db",
                    "taomni.db-shm",
                    "TAOMNI.DB",
                    "../notes.db",
                    "",
                ] {
                    let args = command(apply, files, step, role);
                    let allowed = match (files, step) {
                        (3, 0) => ALL.contains(&role),
                        (2, 0) | (3, 1) => BOTH.contains(&role),
                        _ => false,
                    };
                    assert_eq!(option(&args).is_some(), allowed, "{files} {step} {role}");
                    if let Some(parsed) = option(&args) {
                        assert_eq!(parsed.approval.is_some(), apply);
                        assert_eq!(parsed.tail.is_some(), step == 1);
                        assert_eq!(parsed.target, role);
                    }
                }
            }
        }
    }
}

#[test]
fn r911_every_member_count_and_sharing_position_is_exact_and_bounded() {
    let good = command(true, 3, 0, "orchestration.db");
    for (key, values) in [
        (
            "--sizes",
            vec![
                "1,2",
                "1,2,3,4",
                "0,2,3",
                "1,2,-1",
                "1,02,3",
                "1,2,3,",
                "1,2, 3",
                "67108863,1,1",
                "1,2,18446744073709551615",
            ],
        ),
        (
            "--read-shared",
            vec![
                "",
                "notes.db",
                "taomni.db",
                "taomni.db,orchestration.db",
                "orchestration.db,orchestration.db",
                "notes.db,orchestration.db,extra",
                "orchestration.db,",
                "orchestration.db, taomni.db",
                "orchestration.db-journal",
            ],
        ),
        ("--numbered-files", vec!["2", "13", "03", "-1"]),
        ("--previous-files", vec!["00", "5", "-1"]),
        (
            "--profile-dir",
            vec!["relative", "C:/x/../y", r"\\server\share", r"C:\foo."],
        ),
    ] {
        for value in values {
            let mut bad = good.clone();
            replace(&mut bad, key, value);
            assert!(option(&bad).is_none(), "{key} {value}");
        }
    }
    let mut mixed = good;
    replace(&mut mixed, "--sizes", "1,1,67108862");
    replace(&mut mixed, "--read-shared", "orchestration.db,taomni.db");
    let approval = option(&mixed).unwrap().approval.unwrap();
    assert_eq!(
        approval.rows.iter().map(|r| r.shared).collect::<Vec<_>>(),
        [false, true, true]
    );
    assert_eq!(approval.rows[2].bytes, 67108862);
}

#[test]
fn r911_the_group_needs_independent_proofs_and_cannot_use_single_or_ambiguous_flags() {
    for apply in [false, true] {
        let good = command(apply, 3, 1, "taomni.db");
        for index in 0..good.len() {
            let mut short = good.clone();
            short.remove(index);
            assert!(option(&short).is_none(), "{index}");
            let mut repeated = good.clone();
            repeated.insert(index, repeated[index].clone());
            assert!(option(&repeated).is_none(), "{index}");
        }
        for mode in [
            "--staged-tail",
            "--protect-staged-tail",
            "--companion-staged-remainder",
            "--agent-staged-remainder",
            if apply { INSPECT } else { APPLY },
        ] {
            let mut bad = good.clone();
            bad[0] = mode.into();
            assert!(option(&bad).is_none());
        }
        for (flag, id) in [
            ("--commit-sha256", "1"),
            ("--stage-sha256", "2"),
            ("--tail-sha256", "3"),
        ] {
            for other in ["0", "A", "1", "2", "3", "4"] {
                if other == id || (other == "4" && !apply) {
                    continue;
                }
                let mut bad = good.clone();
                replace(&mut bad, flag, &other.repeat(64));
                assert!(option(&bad).is_none(), "{flag} {other}");
            }
        }
    }
}

#[test]
fn r911_group_approval_includes_target_profile_all_lengths_permissions_and_protected_evidence() {
    let good = command(true, 3, 0, "taomni.db");
    let item = option(&good).unwrap();
    let original = item.approval.as_ref().unwrap();
    let hash = proposal(&item, &original.rows, 4, 0, b"sealed");
    assert_ne!(hash, proposal(&item, &original.rows, 5, 0, b"sealed"));
    assert_ne!(hash, proposal(&item, &original.rows, 4, 1, b"sealed"));
    assert_ne!(hash, proposal(&item, &original.rows, 4, 0, b"other"));
    for (key, value) in [
        ("--sizes", "20,10,30"),
        ("--read-shared", "orchestration.db,taomni.db"),
        ("--profile-dir", r"D:\private owner\profile"),
        (APPLY, "orchestration.db"),
    ] {
        let mut args = good.clone();
        replace(&mut args, key, value);
        let other = option(&args).unwrap();
        assert_ne!(
            hash,
            proposal(
                &other,
                &other.approval.as_ref().unwrap().rows,
                4,
                0,
                b"sealed"
            )
        );
    }
}
