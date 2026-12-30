//! Duplex buffers exercise RESP2 framing only. Hosted QA requires real
//! TLS, exclusive credentials, WATCH races and the bound CLI.
use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const KEY: &str = "public_set:shipping";
const OK: &str = "+OK\r\n+set\r\n+OK\r\n+QUEUED\r\n*1\r\n*3\r\n:1\r\n:0\r\n:1\r\n";
fn names() -> Vec<String> {
    ["standard", "express", "pickup"]
        .map(str::to_owned)
        .to_vec()
}

async fn run(
    key: &str,
    names: &[String],
    response: &[u8],
    stop: u32,
) -> (Result<Zeroizing<Vec<u8>>>, String) {
    let (mut client, mut server) = tokio::io::duplex(8192);
    server.write_all(response).await.unwrap();
    server.shutdown().await.unwrap();
    let count = std::cell::Cell::new(0u32);
    let result = protocol::read(&mut client, key, names, || {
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
async fn r886_only_a_frozen_ordered_public_set_and_bounded_non_sensitive_enum_can_reach_the_wire() {
    let all = names();
    assert!(selection(KEY, &all));
    for key in [
        "public_set:",
        "public_set:shipping:child",
        "public_flags:shipping",
        "public_set:admin",
        "public_set:roles",
        "public_set:*",
        "public_set:User",
        "public_set:customer_id",
        "public_set:é",
    ] {
        let (result, sent) = run(key, &all, OK.as_bytes(), 0).await;
        assert!(result.is_err() && sent.is_empty(), "{key}");
    }
    for name in [
        "",
        "*",
        "id",
        "x2",
        "OPS",
        "two words",
        "line\nbreak",
        "s:entry",
        "foo__bar",
        "my_mail",
        "private",
        "admin",
        "profile",
        "production",
        "role",
        "login",
        "member",
        "tenant",
        "group",
        "auth",
        "api_token",
        "otp",
        "a_b_c_d_e",
    ] {
        let (result, sent) = run(KEY, &[name.into()], OK.as_bytes(), 0).await;
        assert!(result.is_err() && sent.is_empty(), "{name}");
    }
    for list in [
        vec![],
        vec!["a".repeat(33)],
        vec!["ok".into(), "ok".into()],
        "abcdefghi".chars().map(|v| v.to_string()).collect(),
    ] {
        let (result, sent) = run(KEY, &list, OK.as_bytes(), 0).await;
        assert!(result.is_err() && sent.is_empty());
    }
}

#[test]
fn r886_dryrun_requires_minimal_commands_and_denies_scans_writes_broader_reads_and_siblings() {
    let names = names();
    let checks = rules(KEY, &names, "outside", "child");
    let required = checks
        .iter()
        .filter(|(allow, _)| *allow)
        .map(|(_, items)| items.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        required,
        [
            vec!["WATCH", KEY],
            vec!["TYPE", KEY],
            vec!["MULTI"],
            vec!["EXEC"],
            vec!["SMISMEMBER", KEY, "standard"],
            vec!["SMISMEMBER", KEY, "express"],
            vec!["SMISMEMBER", KEY, "pickup"]
        ]
    );
    for command in [
        "SADD",
        "SPOP",
        "SMOVE",
        "SREM",
        "SSCAN",
        "SMEMBERS",
        "SCARD",
        "SRANDMEMBER",
        "SISMEMBER",
        "UNLINK",
        "EXISTS",
        "HGET",
        "HGETALL",
        "GET",
        "SET",
        "DUMP",
        "SORT_RO",
        "EVAL",
        "FCALL",
        "KEYS",
        "SELECT",
        "SCAN",
        "DEL",
        "ACL",
        "RENAME",
        "FLUSHDB",
    ] {
        assert!(
            checks
                .iter()
                .any(|(allow, values)| !*allow && values[0] == command),
            "{command}"
        );
    }
    for other in ["outside", "child"] {
        for cmd in ["WATCH", "TYPE", "SMISMEMBER"] {
            assert!(
                checks
                    .iter()
                    .any(|(allow, values)| !*allow && values[0] == cmd && values[1] == other)
            );
        }
    }
    for (_, mut command) in checks {
        command.splice(0..0, ["ACL", "DRYRUN", "delivery_reader"]);
        assert!(super::super::wire::encode(&command).is_ok());
    }
}

#[tokio::test]
async fn r886_fixed_membership_uses_one_typed_watch_and_a_single_atomic_ordered_read() {
    let (result, sent) = run(KEY, &names(), OK.as_bytes(), 0).await;
    assert_eq!(result.unwrap().as_slice(), &[1, 0, 1]);
    let mut exact = String::new();
    for words in [
        vec!["WATCH", KEY],
        vec!["TYPE", KEY],
        vec!["MULTI"],
        vec!["SMISMEMBER", KEY, "standard", "express", "pickup"],
        vec!["EXEC"],
    ] {
        exact.push_str(&format!("*{}\r\n", words.len()));
        for word in words {
            exact.push('$');
            exact.push_str(&format!("{}\r\n{word}\r\n", word.len()));
        }
    }
    assert_eq!(sent, exact);
    for count in [1usize, 8] {
        let members = "abcdefgh"
            .chars()
            .take(count)
            .map(|v| v.to_string())
            .collect::<Vec<_>>();
        let packet = format!(
            "+OK\r\n+set\r\n+OK\r\n+QUEUED\r\n*1\r\n*{count}\r\n{}",
            ":0\r\n".repeat(count)
        );
        let (result, sent) = run(KEY, &members, packet.as_bytes(), 0).await;
        assert_eq!(result.unwrap().as_slice(), vec![0u8; count].as_slice());
        assert_eq!(sent.matches("SMISMEMBER").count(), 1);
    }
}

#[tokio::test]
async fn r886_missing_expired_or_non_set_keys_never_become_an_all_false_projection() {
    for kind in [
        "none", "zset", "hash", "list", "string", "stream", "SET", "setx", "set\n", "set\0",
    ] {
        let reply = OK.replacen("+set", &format!("+{kind}"), 1);
        let (result, sent) = run(KEY, &names(), reply.as_bytes(), 0).await;
        assert!(result.is_err(), "{kind}");
        assert!(sent.contains("WATCH") && sent.contains("TYPE"));
        assert!(!sent.contains("MULTI") && !sent.contains("SMISMEMBER") && !sent.contains("EXEC"));
    }
}

#[tokio::test]
async fn r886_exec_rejects_aborts_unexpected_nesting_noncanonical_bits_and_every_truncation() {
    for (from, to) in [
        ("+OK", "-MOVED"),
        ("+QUEUED", "+OK"),
        ("+QUEUED", "-NOPERM"),
        ("*1", "*-1"),
        ("*1", "*2"),
        ("*1", "*01"),
        ("*1", "*0"),
        ("*3", "*-1"),
        ("*3", "*03"),
        ("*3", "*2"),
        ("*3", "*4"),
        ("*3", "$3"),
        ("*3", "-WRONGTYPE"),
        (":1", ":01"),
        (":1", ":2"),
        (":1", ":-1"),
        (":1", "$1\r\n1"),
        (":0", "+OK"),
        (":0", "#f"),
        (":0", ":0 "),
        (":0", ":0\n"),
        (":0", "*1\r\n:0"),
        (":0", "-ASK"),
        (":0", "$-1"),
    ] {
        let packet = OK.replacen(from, to, 1);
        let (result, sent) = run(KEY, &names(), packet.as_bytes(), 0).await;
        assert!(result.is_err(), "{from} -> {to}");
        assert!(sent.matches("EXEC").count() <= 1);
        assert_eq!(sent.matches("WATCH").count(), 1);
        for forbidden in [
            "HGET",
            "SCAN",
            "SMEMBERS",
            "SISMEMBER",
            "SADD",
            "EVAL",
            "GET",
            "DEL",
        ] {
            assert!(!sent.contains(forbidden));
        }
    }
    for n in 0..OK.len() {
        assert!(
            run(KEY, &names(), &OK.as_bytes()[..n], 0).await.0.is_err(),
            "{n}"
        );
    }
}

#[tokio::test]
async fn r886_authority_is_checked_before_every_redis_command_bit_and_release() {
    for stage in 1..=9 {
        let (result, sent) = run(KEY, &names(), OK.as_bytes(), stage).await;
        assert!(matches!(result, Err(Revoked)), "{stage}");
        for (i, cmd) in ["WATCH", "TYPE", "MULTI", "SMISMEMBER", "EXEC"]
            .iter()
            .enumerate()
        {
            assert_eq!(sent.contains(*cmd), stage > i as u32 + 1, "{stage} {cmd}");
        }
    }
}

#[tokio::test]
async fn r886_watch_abort_does_not_block_on_the_still_open_connection_or_consume_an_extra_frame() {
    let (mut client, mut peer) = tokio::io::duplex(8192);
    peer.write_all(b"+OK\r\n+set\r\n+OK\r\n+QUEUED\r\n*-1\r\n")
        .await
        .unwrap();
    // Do not close the peer. A failed prefix must finish immediately.
    let names = names();
    let read = protocol::read(&mut client, KEY, &names, || Ok(()));
    assert!(matches!(
        tokio::time::timeout(std::time::Duration::from_secs(1), read).await,
        Ok(Err(Failed))
    ));
    drop(client);
    let mut sent = String::new();
    peer.read_to_string(&mut sent).await.unwrap();
    assert_eq!(sent.matches("EXEC").count(), 1);
}
