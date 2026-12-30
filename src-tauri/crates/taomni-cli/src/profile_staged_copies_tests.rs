use super::*;

const ID: &str = "20000000-0000-4000-b000-000000000001";
const ROOT: &str = r"C:\private owner\profile";

fn command(family: Option<&str>, original: usize, cleared: usize) -> Vec<String> {
    let mut args = vec![
        if family.is_some() { APPLY } else { INSPECT }.into(),
        ID.into(),
        "--staged-files".into(),
        original.to_string(),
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
    if let Some(label) = family {
        args.extend(
            [
                "--family",
                label,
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
    if family.is_some() {
        args.extend(["--confirm-review".into(), "4".repeat(64)]);
    }
    args.push("--json".into());
    args
}

#[test]
fn r1051_copies_need_both_families_and_every_record_for_the_exact_cleanup_position() {
    for original in 1..=3 {
        for cleared in 0..original {
            for family in [None, Some("previous"), Some("rolling")] {
                let args = command(family, original, cleared);
                let current = option(&args).unwrap();
                assert_eq!(current.records.id, ID);
                assert_eq!(current.records.original, original);
                assert_eq!(current.records.cleared, cleared);
                assert_eq!(current.records.tail.is_some(), cleared != 0);
                assert_eq!(current.selected.as_ref().map(|v| v.family), family);
                for i in 0..args.len() {
                    let mut short = args.clone();
                    short.remove(i);
                    assert!(option(&short).is_none(), "missing {i}");
                    let mut long = args.clone();
                    long.insert(i, args[i].clone());
                    assert!(option(&long).is_none(), "repeated {i}");
                }
            }
        }
    }
    for (n, k) in [(0, 0), (4, 1), (1, 1), (2, 2), (3, 3)] {
        assert!(option(&command(None, n, k)).is_none());
    }
}

#[test]
fn r1051_staging_ordinals_untrusted_paths_and_other_database_roles_cannot_select_a_copy() {
    for family in [
        "",
        "0",
        "Previous",
        "rolling ",
        "previous-agent",
        "backups",
        "../../rolling",
    ] {
        assert!(option(&command(Some(family), 2, 1)).is_none());
    }
    let args = command(Some("previous"), 3, 2);
    let replace = |flag: &str, value: &str| {
        let mut bad = args.clone();
        let index = bad.iter().position(|s| s == flag).unwrap();
        bad[index + 1] = value.into();
        option(&bad).is_some()
    };
    for name in [
        "taomni.db",
        "notes.db",
        "ORCHESTRATION.DB",
        "orchestration.db:other",
        "..\\orchestration.db",
        "0",
        "",
    ] {
        assert!(!replace("--agent-file", name), "{name}");
    }
    for text in [
        "",
        "0",
        "-1",
        "00077",
        "+1",
        "8589934593",
        "18446744073709551616",
    ] {
        assert!(!replace("--bytes", text));
    }
    for field in ["--tail-sha256", "--stage-sha256", "--confirm-review"] {
        assert!(!replace(field, &"0".repeat(64)));
    }
    assert!(!replace("--stage-sha256", &"1".repeat(64)));
    assert!(!replace("--tail-sha256", &"2".repeat(64)));
    for name in AGENT {
        assert!(replace("--agent-file", name));
    }
    for mode in [
        "--protect-staged-ordinal",
        "--agent-journal-member",
        "--staged-group",
        INSPECT,
    ] {
        let mut bad = args.clone();
        bad[0] = mode.into();
        assert!(option(&bad).is_none());
    }
}

#[test]
fn r1051_the_ticket_cannot_follow_another_generation_or_a_changed_snapshot() {
    let preview = command(None, 3, 1);
    let action = option(&preview).unwrap();
    let proof = b"opaque original receipt";
    let actual = ticket(&action, "previous", AGENT[0], 77, proof);
    let apply = command(Some("previous"), 3, 1);
    let request = option(&apply).unwrap();
    let choice = request.selected.as_ref().unwrap();
    assert_eq!(
        ticket(&request, choice.family, choice.name, choice.size, proof),
        actual
    );
    assert_ne!(ticket(&action, "rolling", AGENT[0], 77, proof), actual);
    assert_ne!(ticket(&action, "previous", AGENT[1], 77, proof), actual);
    assert_ne!(ticket(&action, "previous", AGENT[0], 78, proof), actual);
    assert_ne!(ticket(&action, "previous", AGENT[0], 77, b"other"), actual);
    for changed in [
        command(None, 3, 0),
        command(None, 3, 2),
        command(None, 2, 1),
    ] {
        assert_ne!(
            ticket(&option(&changed).unwrap(), "previous", AGENT[0], 77, proof),
            actual
        );
    }
    for (index, value) in [
        (1, "10000000-0000-4000-b000-000000000001".into()),
        (7, "5".repeat(64)),
        (9, "6".repeat(64)),
        (11, "7".repeat(64)),
        (14, r"C:\private owner\other".into()),
    ] {
        let mut other = preview.clone();
        other[index] = value;
        assert_ne!(
            ticket(&option(&other).unwrap(), "previous", AGENT[0], 77, proof),
            actual
        );
    }
}
