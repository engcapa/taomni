use super::*;

const ID: &str = "20000000-0000-4000-b000-000000000001";
const ROOT: &str = r"C:\private owner\profile";
const MAIN: &str = "orchestration.db";
const PEER: &str = "taomni.db";

fn args(apply: bool, name: &str, total: &str, cleared: &str) -> Vec<String> {
    let mut args = vec![
        if apply { APPLY } else { INSPECT },
        name,
        ID,
        "--staged-files",
        total,
        "--cleared",
        cleared,
    ];
    if apply {
        args.extend([
            "--bytes",
            "256",
            "--numbered-files",
            "4",
            "--previous-files",
            "0",
            "--verified-original-journal",
            "--verified-read-only-history",
        ]);
    }
    let (first, second, third, decision) = (
        "01".repeat(32),
        "02".repeat(32),
        "03".repeat(32),
        "04".repeat(32),
    );
    args.extend([
        "--commit-sha256",
        &first,
        "--stage-sha256",
        &second,
        "--tail-sha256",
        &third,
        "--verified-independent-record",
        "--profile-dir",
        ROOT,
    ]);
    if apply {
        args.extend(["--confirm-review", &decision]);
    }
    args.push("--json");
    args.into_iter().map(str::to_owned).collect()
}

fn place(args: &mut [String], flag: &str, value: &str) {
    let index = args.iter().position(|s| s == flag).unwrap();
    args[index + 1] = value.to_owned();
}

#[test]
fn r816_tail_accepts_only_the_original_four_target_and_completed_prefix_combinations() {
    for apply in [false, true] {
        for total in ["1", "2", "3", "4", "02"] {
            for cleared in ["0", "1", "2", "3", "01", "-1"] {
                for name in [
                    MAIN,
                    PEER,
                    "notes.db",
                    "vault.db",
                    "orchestration.db-shm",
                    r"databases\taomni.db",
                    "Taomni.db",
                ] {
                    let expected = matches!(
                        (total, cleared, name),
                        ("2", "1", MAIN) | ("3", "1", MAIN | PEER) | ("3", "2", MAIN)
                    );
                    let argv = args(apply, name, total, cleared);
                    let parsed = option(&argv);
                    assert_eq!(parsed.is_some(), expected, "{total}/{cleared}/{name}");
                    if let Some(action) = parsed {
                        assert_eq!(action.role.name(), name);
                        assert_eq!(action.id, ID);
                        assert_eq!(action.selected.is_some(), apply);
                        if let Some(selection) = action.selected {
                            assert_eq!(selection.review, "04".repeat(32));
                            assert_eq!(
                                (selection.bytes, selection.numbered, selection.previous),
                                (256, 4, 0)
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn r816_tail_requires_all_three_distinct_records_and_each_explicit_choice_in_order() {
    for apply in [false, true] {
        let original = args(apply, PEER, "3", "1");
        for i in 0..original.len() {
            let mut missing = original.clone();
            missing.remove(i);
            assert!(option(&missing).is_none(), "missing {i}");
            let mut extra = original.clone();
            extra.insert(i, extra[i].clone());
            assert!(option(&extra).is_none(), "extra {i}");
        }
        for mode in [
            "--agent-staged-remainder",
            "--companion-staged-remainder",
            "--agent-protect-staged-remainder",
            "--companion-protect-staged-remainder",
            if apply { INSPECT } else { APPLY },
        ] {
            let mut swapped = original.clone();
            swapped[0] = mode.to_string();
            assert!(option(&swapped).is_none());
        }
        for key in [
            "--commit-sha256",
            "--stage-sha256",
            "--tail-sha256",
            "--confirm-review",
        ] {
            if !apply && key == "--confirm-review" {
                continue;
            }
            for bad in [
                "00".repeat(32),
                "AA".repeat(32),
                "ab".repeat(31),
                "gg".repeat(32),
            ] {
                let mut modified = original.clone();
                place(&mut modified, key, &bad);
                assert!(option(&modified).is_none());
            }
        }
        for (flag, dup) in [
            ("--commit-sha256", "02"),
            ("--stage-sha256", "01"),
            ("--tail-sha256", "02"),
            ("--tail-sha256", "01"),
            ("--confirm-review", "03"),
        ] {
            if !apply && flag == "--confirm-review" {
                continue;
            }
            let mut invalid = original.clone();
            place(&mut invalid, flag, &dup.repeat(32));
            assert!(option(&invalid).is_none());
        }
        let mut wrong = original;
        wrong[2] = ID.to_uppercase();
        assert!(option(&wrong).is_none());
    }
}

#[test]
fn r816_tail_rejects_noncanonical_counts_unc_aliases_and_out_of_scope_profiles() {
    for (key, value) in [
        ("--numbered-files", "2"),
        ("--numbered-files", "13"),
        ("--numbered-files", "03"),
        ("--previous-files", "5"),
        ("--previous-files", "+1"),
        ("--bytes", "0"),
        ("--bytes", "67108863"),
        ("--bytes", "001"),
        ("--profile-dir", r"\\server\home"),
        ("--profile-dir", "relative"),
        ("--profile-dir", "C:/"),
        ("--profile-dir", "C:/profile/../other"),
        ("--profile-dir", "C:/profile:stream"),
        ("--profile-dir", "C:/already/private."),
        ("--profile-dir", r"\\?\UNC\server\home"),
        ("--profile-dir", "C:/private//child"),
        ("--profile-dir", r"\\?\C:/private"),
        ("--profile-dir", "//?/C:/private"),
    ] {
        let mut argv = args(true, MAIN, "3", "2");
        place(&mut argv, key, value);
        assert!(option(&argv).is_none(), "{key} {value}");
    }
    let mut argv = args(true, MAIN, "3", "2");
    for (key, value) in [
        ("--numbered-files", "12"),
        ("--previous-files", "4"),
        ("--bytes", "67108862"),
        ("--profile-dir", r"\\?\C:\Local Profile"),
    ] {
        place(&mut argv, key, value);
    }
    assert!(option(&argv).is_some());
}

#[test]
fn r816_tail_decision_is_bound_to_source_position_site_counts_target_and_live_proof() {
    let argv = args(false, MAIN, "3", "1");
    let current = option(&argv).unwrap();
    let decision = proposal(&current, 256, 4, 1, b"original");
    assert_eq!(decision.len(), 64);
    assert_eq!(
        decision,
        "c2452690f08af9cecda4544151241d344f7cfa5926364b5f06cbcdf18e50c349"
    );
    for index in 0..12 {
        let mut other = option(&argv).unwrap();
        let (mut size, mut saved, mut previous, mut evidence) = (256, 4, 1, b"original".as_slice());
        match index {
            0 => other.commit = [9; 32],
            1 => other.stage = [9; 32],
            2 => other.tail = [9; 32],
            3 => other.profile = r"C:\other",
            4 => other.id = "20000000-0000-4000-b000-000000000002",
            5 => other.role = Role::Sessions,
            6 => other.staged = 2,
            7 => other.cleared = 2,
            8 => size += 1,
            9 => saved += 1,
            10 => previous += 1,
            _ => evidence = b"changed",
        }
        assert_ne!(proposal(&other, size, saved, previous, evidence), decision);
    }
}
