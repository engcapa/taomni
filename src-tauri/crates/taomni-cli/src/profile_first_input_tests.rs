use super::*;

fn command_for_first(source: &str, name: &str) -> Vec<String> {
    let mut args = command(source, name);
    args[0] = FIRST_APPLY.into();
    args[9] = "0".into();
    args.insert(17, "--verified-no-prior-agent-copy".into());
    args
}

#[test]
fn r1521_inspection_never_accepts_a_choice_or_a_carried_over_consent() {
    for state in ["unchanged", "replacing", "committed", "empty", "auto", ""] {
        let mut args = [
            FIRST_INSPECT,
            "--input-state",
            state,
            "--profile-dir",
            ROOT,
            "--json",
        ]
        .map(str::to_owned)
        .to_vec();
        let result = option(&args);
        assert_eq!(result.is_some(), matches!(state, "unchanged" | "replacing"));
        assert!(
            result.is_none_or(|a| a.approval.is_none() && a.state == state && a.profile == ROOT)
        );
        args.insert(3, "--verified-no-prior-agent-copy".into());
        assert!(option(&args).is_none());
        args.remove(3);
        args.insert(5, "--confirm-review".into());
        args.insert(6, "f".repeat(64));
        assert!(option(&args).is_none());
    }
}

#[test]
fn r1521_no_rolling_copy_needs_its_own_command_attestation_and_literal_zero() {
    let mut args = command_for_first("active", AGENT[1]);
    assert_eq!(option(&args).unwrap().approval.unwrap().counts.rolling, 0);
    for changed in ["1", "2", "4", "-1", " 0", "00", "+0", ""] {
        args[9] = changed.into();
        assert!(option(&args).is_none());
    }
    args[9] = "0".into();
    args[0] = APPLY.into();
    assert!(option(&args).is_none());
    args.remove(17);
    assert!(option(&args).is_none());
    args[9] = "1".into();
    assert!(option(&args).is_some());
    args[0] = FIRST_APPLY.into();
    assert!(option(&args).is_none());
    args[9] = "0".into();
    assert!(option(&args).is_none());
}

#[test]
fn r1521_every_first_input_count_and_independent_assertion_is_mandatory_and_ordered() {
    let args = command_for_first("staged", AGENT[0]);
    assert!(option(&args).is_some());
    for n in 0..args.len() {
        let mut changed = args.clone();
        changed.remove(n);
        assert!(option(&changed).is_none(), "omitted {n}");
        let mut changed = args.clone();
        changed.insert(n, args[n].clone());
        assert!(option(&changed).is_none(), "duplicate {n}");
    }
    for pair in [(16, 17), (17, 18), (17, 24), (25, 26)] {
        let mut changed = args.clone();
        changed.swap(pair.0, pair.1);
        assert!(option(&changed).is_none());
    }
}

#[test]
fn r1521_first_mode_cannot_target_rolling_numbered_or_non_agent_files() {
    for source in ["active", "staged", "rolling", "numbered", "prior", ""] {
        for name in AGENT
            .into_iter()
            .chain(["taomni.db", "notes.db", "0", "../orchestration.db"])
        {
            let args = command_for_first(source, name);
            assert_eq!(
                option(&args).is_some(),
                source == "active" && AGENT.contains(&name)
                    || source == "staged" && name == AGENT[0]
            );
        }
    }
}

#[test]
fn r1521_original_and_empty_previews_never_share_an_approval_even_with_identical_inputs() {
    let args = command_for_first("active", AGENT[0]);
    let action = option(&args).unwrap();
    let approval = action.approval.as_ref().unwrap();
    let bytes = b"inventory";
    let token = ticket(&action, ID, approval.counts, approval.selected, bytes);
    let mut old = approval.counts;
    old.rolling = 1;
    assert_ne!(ticket(&action, ID, old, approval.selected, bytes), token);
    assert_ne!(
        ticket(&action, ID, approval.counts, approval.selected, b"changed"),
        token
    );
    let mut staged = approval.selected;
    staged.source = "staged";
    assert_ne!(ticket(&action, ID, approval.counts, staged, bytes), token);
}

#[test]
fn r1521_first_mode_rejects_illegal_replacement_prefixes_and_incomplete_companions() {
    let valid = command_for_first("active", AGENT[0]);
    for (index, value) in [
        (2, "unchanged"),
        (7, "3"),
        (11, "2"),
        (13, "3"),
        (15, "4"),
        (15, "1"),
    ] {
        let mut changed = valid.clone();
        changed[index] = value.into();
        assert!(option(&changed).is_none(), "{index}: {value}");
    }
    let mut untouched = valid.clone();
    untouched[2] = "unchanged".into();
    untouched[13] = "0".into();
    assert!(option(&untouched).is_some());
}
