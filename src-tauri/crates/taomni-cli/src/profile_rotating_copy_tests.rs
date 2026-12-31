use super::*;

const ROOT: &str = r"C:\primary profile";
const ID: &str = "20000000-0000-4000-b000-000000000001";
const MAIN: &str = "orchestration.db";
const WAL: &str = "orchestration.db-wal";

fn command(counts: [&str; 4], family: &str, name: &str) -> Vec<String> {
    let [moved, remaining, published, pending] = counts;
    [
        APPLY,
        ID,
        "--moved-files",
        moved,
        "--remaining-old",
        remaining,
        "--published-files",
        published,
        "--pending-files",
        pending,
        "--verified-original-intent",
        "--family",
        family,
        "--agent-file",
        name,
        "--bytes",
        "9",
        "--verified-both-families",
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
fn r1401_rotation_inspection_and_approval_have_disjoint_complete_grammars() {
    let preview = [INSPECT, "--profile-dir", ROOT, "--json"].map(str::to_owned);
    assert_eq!(
        option(&preview),
        Some(Action {
            profile: ROOT,
            approval: None
        })
    );
    let input = command(["1", "1", "0", "2"], "rolling", WAL);
    let parsed = option(&input).unwrap().approval.unwrap();
    assert_eq!(parsed.counts.remaining, 1);
    assert_eq!(parsed.selected.name, WAL);
    assert_eq!(parsed.selected.size, 9);
    for args in [&preview[..], input.as_slice()] {
        for n in 0..args.len() {
            let mut fewer = args.to_vec();
            fewer.remove(n);
            assert!(option(&fewer).is_none(), "removed {n}");
            let mut extra = args.to_vec();
            extra.insert(n, args[n].clone());
            assert!(option(&extra).is_none());
        }
    }
    for (n, other) in [
        (0, INSPECT),
        (0, super::super::published::APPLY),
        (1, "wrong"),
        (3, "01"),
        (4, "--completed-steps"),
        (5, "+1"),
        (7, "-0"),
        (9, " 2"),
        (10, "--verified-independent-record"),
        (12, "staged"),
        (14, "notes.db"),
        (14, "../orchestration.db-wal"),
        (16, "09"),
        (16, "8589934593"),
        (20, "--verified-original-journal"),
        (22, "relative"),
        (24, "b"),
    ] {
        let mut changed = input.clone();
        changed[n] = other.into();
        assert!(option(&changed).is_none(), "{n}");
    }
}

#[test]
fn r1401_pending_primary_and_family_limits_distinguish_move_and_publish_prefixes() {
    let valid = |numbers, family, name| option(&command(numbers, family, name)).is_some();
    for counts in [
        ["1", "3", "0", "4"],
        ["1", "0", "0", "1"],
        ["4", "0", "3", "1"],
    ] {
        assert!(valid(counts, "previous", MAIN));
        assert!(!valid(counts, "rolling", MAIN));
    }
    for counts in [
        ["1", "1", "0", "2"],
        ["0", "0", "1", "2"],
        ["2", "0", "3", "1"],
    ] {
        assert!(valid(counts, "rolling", WAL));
    }
    for counts in [
        ["0", "2", "0", "1"],
        ["3", "2", "0", "2"],
        ["2", "1", "1", "1"],
        ["2", "0", "2", "0"],
        ["2", "0", "2", "3"],
        ["0", "0", "0", "1"],
    ] {
        for (family, name) in [("previous", MAIN), ("rolling", WAL)] {
            assert!(!valid(counts, family, name));
        }
    }
    assert!(!valid(["0", "0", "1", "1"], "previous", MAIN));
    assert!(!valid(["1", "0", "0", "1"], "rolling", WAL));
    assert!(!valid(["1", "1", "0", "1"], "previous", WAL));
    let mut empty = command(["1", "0", "0", "2"], "previous", MAIN);
    empty[16] = "0".into();
    assert!(option(&empty).is_none());
}

#[test]
fn r1401_rotation_tokens_bind_profile_position_each_count_and_one_copy_only() {
    let n = Counts {
        moved: 2,
        remaining: 0,
        published: 1,
        pending: 1,
    };
    let token = ticket(ROOT, ID, n, "rolling", WAL, 7, b"record");
    for other in [
        Counts { moved: 3, ..n },
        Counts { remaining: 1, ..n },
        Counts { published: 0, ..n },
        Counts { pending: 2, ..n },
    ] {
        assert_ne!(token, ticket(ROOT, ID, other, "rolling", WAL, 7, b"record"));
    }
    for other in [
        ticket("other", ID, n, "rolling", WAL, 7, b"record"),
        ticket(ROOT, "old", n, "rolling", WAL, 7, b"record"),
        ticket(ROOT, ID, n, "previous", WAL, 7, b"record"),
        ticket(ROOT, ID, n, "rolling", MAIN, 7, b"record"),
        ticket(ROOT, ID, n, "rolling", WAL, 8, b"record"),
        ticket(ROOT, ID, n, "rolling", WAL, 7, b"changed"),
    ] {
        assert_ne!(token, other);
    }
}
