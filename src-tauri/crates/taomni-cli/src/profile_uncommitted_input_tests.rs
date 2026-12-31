use super::*;
#[path = "profile_first_input_tests.rs"]
mod first;

const ROOT: &str = r"C:\primary profile";
const ID: &str = "64460fad-92d8-4873-84d8-374c60719b8d";

fn command(source: &str, name: &str) -> Vec<String> {
    [
        APPLY,
        "--input-state",
        "replacing",
        ID,
        "--active-agent-files",
        "2",
        "--staged-files",
        "2",
        "--rolling-files",
        "1",
        "--numbered-files",
        "3",
        "--replaced-primaries",
        "1",
        "--removed-sidecars",
        "0",
        "--verified-original-intent",
        "--source",
        source,
        "--agent-file",
        name,
        "--bytes",
        "6",
        "--verified-uncommitted-inputs",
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
fn r1511_inspect_requires_an_exact_uncommitted_state_without_consent() {
    for state in [
        "unchanged",
        "replacing",
        "committed",
        "remaining",
        "auto",
        "",
    ] {
        let mut args = [
            INSPECT,
            "--input-state",
            state,
            "--profile-dir",
            ROOT,
            "--json",
        ]
        .map(str::to_owned)
        .to_vec();
        let action = option(&args);
        assert_eq!(action.is_some(), matches!(state, "unchanged" | "replacing"));
        assert!(
            action.is_none_or(|a| a.approval.is_none() && a.profile == ROOT && a.state == state)
        );
        args.insert(5, "--confirm-review".into());
        args.insert(6, "f".repeat(64));
        assert!(option(&args).is_none());
    }
    let mut apply = command("active", AGENT[0]);
    apply[0] = INSPECT.into();
    assert!(option(&apply).is_none());
}

#[test]
fn r1511_every_explicit_attestation_is_indispensable_and_ordered() {
    let args = command("active", AGENT[3]);
    assert!(option(&args).is_some());
    for n in 0..args.len() {
        let mut omitted = args.clone();
        omitted.remove(n);
        assert!(option(&omitted).is_none(), "missing {n}");
        let mut duplicated = args.clone();
        duplicated.insert(n, args[n].clone());
        assert!(option(&duplicated).is_none(), "duplicate {n}");
    }
    for (n, value) in [
        (0, "--agent-protect-original-copy"),
        (1, "--original-state"),
        (2, "committed"),
        (3, "restore-1"),
        (16, "--verified-independent-record"),
        (17, "--family"),
        (23, "--verified-unrotated-family"),
        (24, "--verified-all-copies"),
        (26, "--yes"),
    ] {
        let mut altered = args.clone();
        altered[n] = value.to_owned();
        assert!(option(&altered).is_none());
    }
}

#[test]
fn r1511_only_active_agent_family_and_one_staged_primary_can_be_selected() {
    for source in ["active", "staged", "rolling", "previous", "Active", ""] {
        for name in AGENT.into_iter().chain([
            "taomni.db",
            "notes.db",
            "orchestration.writer.lock",
            "Orchestration.db",
            "../orchestration.db",
            "orchestration.db:main",
            "0",
        ]) {
            let allowed = source == "active" && AGENT.contains(&name)
                || source == "staged" && name == AGENT[0];
            let action = command(source, name);
            assert_eq!(option(&action).is_some(), allowed, "{source} {name}");
        }
    }
    let mut single = command("active", AGENT[3]);
    single[5] = "1".into();
    assert!(option(&single).is_none());
}

#[test]
fn r1511_total_inventory_includes_every_saved_guard_and_removed_sidecar() {
    let cases = [
        (["1", "1", "1", "1", "0", "0"], true),
        (["4", "3", "4", "12", "3", "0"], true),
        (["1", "3", "4", "12", "3", "9"], true),
        (["2", "1", "1", "4", "1", "2"], true),
        (["0", "1", "1", "1", "0", "0"], false),
        (["1", "1", "0", "1", "0", "0"], false),
        (["1", "4", "1", "1", "0", "0"], false),
        (["1", "2", "1", "1", "0", "0"], false),
        (["1", "2", "1", "6", "0", "0"], false),
        (["1", "1", "1", "2", "0", "1"], false),
        (["1", "1", "1", "4", "2", "3"], false),
        (["1", "2", "4", "8", "1", "4"], false),
        (["1", "3", "4", "12", "3", "10"], false),
        (["2", "1", "1", "1", "1", "0"], false),
    ];
    for (counts, valid) in cases {
        let mut args = command("staged", AGENT[0]);
        for (pos, value) in [5, 7, 9, 11, 13, 15].into_iter().zip(counts) {
            args[pos] = value.into();
        }
        if counts[4] == "0" {
            args[2] = "unchanged".into();
        }
        assert_eq!(option(&args).is_some(), valid, "{counts:?}");
        args[2] = if args[2] == "unchanged" {
            "replacing".into()
        } else {
            "unchanged".into()
        };
        assert!(option(&args).is_none());
    }
}

#[test]
fn r1511_noncanonical_numbers_paths_and_review_tokens_never_reach_the_file_api() {
    for i in [5, 7, 9, 11, 13, 15, 22] {
        for bad in ["-1", "+1", "01", " 1", "1 ", "1.0", "85601009664", ""] {
            let mut args = command("staged", AGENT[0]);
            args[i] = bad.into();
            assert!(option(&args).is_none());
        }
    }
    for bad in [
        "relative",
        r"\\server\profile",
        r"C:\..\private",
        r"C:\foo:stream",
        r"C:\foo.",
        "C:/foo/",
    ] {
        let mut args = command("active", AGENT[0]);
        args[28] = bad.into();
        assert!(option(&args).is_none());
    }
    for bad in ["0".repeat(64), "F".repeat(64), "f".repeat(63), "ff".into()] {
        let mut args = command("active", AGENT[0]);
        args[30] = bad;
        assert!(option(&args).is_none());
    }
    let mut args = command("active", AGENT[0]);
    args[22] = "0".into();
    assert!(option(&args).is_none());
    args[20] = AGENT[3].into();
    assert!(option(&args).is_some());
}

#[test]
fn r1511_review_binds_the_source_even_for_identical_bytes_and_names_across_locations() {
    let args = command("active", AGENT[0]);
    let action = option(&args).unwrap();
    let a = action.approval.as_ref().unwrap();
    let base = a.counts;
    let row = a.selected;
    let evidence = b"owner+epoch+objects";
    let initial = ticket(&action, a.id, base, row, evidence);
    assert_eq!(initial.len(), 64);
    for different in [
        Selection {
            source: "staged",
            ..row
        },
        Selection {
            name: AGENT[3],
            ..row
        },
        Selection { bytes: 9, ..row },
    ] {
        assert_ne!(ticket(&action, a.id, base, different, evidence), initial);
    }
    for counters in [
        Counts { active: 1, ..base },
        Counts { staged: 3, ..base },
        Counts { rolling: 2, ..base },
        Counts {
            numbered: 4,
            ..base
        },
        Counts {
            replaced: 2,
            ..base
        },
        Counts { removed: 1, ..base },
    ] {
        assert_ne!(ticket(&action, a.id, counters, row, evidence), initial);
    }
    assert_ne!(ticket(&action, a.id, base, row, b"other-logon"), initial);
    assert_ne!(ticket(&action, "other", base, row, evidence), initial);
    for (profile, state) in [(ROOT, "unchanged"), (r"D:\owner", "replacing")] {
        let changed = Action {
            profile,
            state,
            approval: None,
        };
        assert_ne!(ticket(&changed, a.id, base, row, evidence), initial);
    }
}
