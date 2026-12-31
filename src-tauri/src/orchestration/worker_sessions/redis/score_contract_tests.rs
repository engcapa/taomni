//! In-memory duplex only. Real ACL evaluation, authentication, transport
//! cancellation and CLI handoff require the isolated hosted fixture.
use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const KEY: &str = "public_scores:builds";
const GOOD: &[u8] = b"*3\r\n$11\r\n-2147483648\r\n$1\r\n0\r\n$10\r\n2147483647\r\n";

fn members() -> Vec<Member> {
    [
        ("linux_fast", "cedar"),
        ("mac_stable", "alder"),
        ("win_preview", "elm"),
        ("seat", "oak"),
        ("desk", "birch"),
        ("chair", "ash"),
        ("board", "maple"),
        ("shelf", "pine"),
    ]
    .map(|(name, alias)| Member {
        name: name.into(),
        alias: alias.into(),
    })
    .to_vec()
}

async fn run(
    key: &str,
    names: &[Member],
    bytes: &[u8],
    stop: u8,
) -> (Result<Zeroizing<Vec<i32>>>, String) {
    let (mut client, mut server) = tokio::io::duplex(8192);
    server.write_all(bytes).await.unwrap();
    server.shutdown().await.unwrap();
    let count = std::cell::Cell::new(0u8);
    let result = wire::read(&mut client, key, names, || {
        count.set(count.get() + 1);
        if count.get() == stop {
            Err(Revoked)
        } else {
            Ok(())
        }
    })
    .await;
    drop(client);
    let mut sent = String::new();
    server.read_to_string(&mut sent).await.unwrap();
    (result, sent)
}

#[tokio::test]
async fn r1386_score_wire_is_one_exact_ordered_read_without_alias_or_range() {
    let all = members();
    let (result, sent) = run(KEY, &all[..3], GOOD, 0).await;
    assert_eq!(result.unwrap().as_slice(), &[i32::MIN, 0, i32::MAX]);
    assert_eq!(
        sent,
        "*5\r\n$7\r\nZMSCORE\r\n$20\r\npublic_scores:builds\r\n$10\r\nlinux_fast\r\n$10\r\nmac_stable\r\n$11\r\nwin_preview\r\n"
    );
    for n in 1..=8 {
        let bytes = format!("*{n}\r\n{}", "$2\r\n-7\r\n".repeat(n));
        let (result, sent) = run(KEY, &all[..n], bytes.as_bytes(), 0).await;
        assert_eq!(result.unwrap().as_slice(), vec![-7; n].as_slice());
        assert_eq!(sent.matches("ZMSCORE").count(), 1);
        for (i, entry) in all.iter().enumerate() {
            assert_eq!(sent.contains(&entry.name), i < n);
            assert!(!sent.contains(&entry.alias));
        }
    }
}

#[tokio::test]
async fn r1386_score_malformed_or_missing_member_never_turns_into_a_zero_or_partial_result() {
    let names = &members()[..3];
    for end in 0..GOOD.len() {
        assert!(run(KEY, names, &GOOD[..end], 0).await.0.is_err());
    }
    for header in [
        "*2",
        "*4",
        "*03",
        "*-1",
        "-MOVED 1 invalid",
        "+OK",
        "%3",
        "-WRONGTYPE",
    ] {
        let response = format!("{header}\r\n{}", "$1\r\n1\r\n".repeat(3));
        assert!(run(KEY, names, response.as_bytes(), 0).await.0.is_err());
    }
    for bad in [
        "$-1\r\n",
        "$0\r\n\r\n",
        "$1\r\n+\r\n",
        "$2\r\n-0\r\n",
        "$2\r\n01\r\n",
        "$2\r\n+1\r\n",
        "$2\r\n 1\r\n",
        "$3\r\n1.0\r\n",
        "$3\r\n2e0\r\n",
        "$3\r\ninf\r\n",
        "$3\r\nnan\r\n",
        "$2\r\n1\n\r\n",
        "$3\r\n0.5\r\n",
        "$01\r\n1\r\n",
        "$10\r\n2147483648\r\n",
        "$11\r\n-2147483649\r\n",
        "$12\r\n001234567890\r\n",
        ":1\r\n",
        "+1\r\n",
        ",1\r\n",
    ] {
        let response = format!("*3\r\n$1\r\n8\r\n{bad}$1\r\n0\r\n");
        assert!(
            run(KEY, names, response.as_bytes(), 0).await.0.is_err(),
            "{bad:?}"
        );
    }
}

#[tokio::test]
async fn r1386_score_revocation_at_every_boundary_discards_all_rows_and_never_retries() {
    let names = &members()[..3];
    for stop in 1..=6 {
        let (reply, sent) = run(KEY, names, GOOD, stop).await;
        assert!(matches!(reply, Err(Revoked)));
        assert_eq!(sent.matches("ZMSCORE").count(), usize::from(stop > 1));
    }
}

#[tokio::test]
async fn r1386_invalid_score_selection_emits_no_redis_traffic() {
    for key in [
        "",
        "public_scores:",
        "public_scores:builds:*",
        "public_scores:wallet",
        "public_set:builds",
        "public_scores:linux_fast",
        "public_scores:cedar",
    ] {
        let (result, sent) = run(key, &members()[..3], GOOD, 0).await;
        assert!(result.is_err() && sent.is_empty());
    }
    let mut nine = members();
    nine.push(Member {
        name: "ninth".into(),
        alias: "fir".into(),
    });
    let mut swapped = members();
    swapped[2].name = "cedar".into();
    let mut duplicate = members();
    duplicate[2].alias = "cedar".into();
    let mut salary = members();
    salary[2].alias = "private_salary".into();
    for invalid in [vec![], nine, swapped, duplicate, salary] {
        let (result, sent) = run(KEY, &invalid, GOOD, 0).await;
        assert!(result.is_err() && sent.is_empty());
    }
}

#[test]
fn r1386_score_dryruns_require_only_named_zmscore_and_reject_sibling_broad_reads_and_writes() {
    let names = members();
    let rules = wire::rules(
        KEY,
        &names,
        "outside",
        "public_scores:builds:child",
        "score_reader",
    );
    let yes = rules
        .iter()
        .filter(|(ok, _)| *ok)
        .map(|(_, args)| args.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        yes,
        names
            .iter()
            .map(|m| vec!["ZMSCORE", KEY, m.name.as_str()])
            .collect::<Vec<_>>()
    );
    assert!(rules.iter().all(|(_, args)| args.len() + 3 <= 12));
    for other in ["outside", "public_scores:builds:child"] {
        assert!(rules.contains(&(false, vec!["ZMSCORE", other, "linux_fast"])));
    }
    for denied in [
        "ZADD",
        "ZPOPMIN",
        "ZREM",
        "ZSCORE",
        "ZRANGE",
        "ZSCAN",
        "ZCARD",
        "WATCH",
        "TYPE",
        "MULTI",
        "SMISMEMBER",
        "HGET",
        "EVAL",
        "ACL",
        "DUMP",
        "KEYS",
        "GET",
        "DEL",
    ] {
        assert!(
            rules.iter().any(|(ok, args)| !*ok && args[0] == denied),
            "{denied}"
        );
    }
}
