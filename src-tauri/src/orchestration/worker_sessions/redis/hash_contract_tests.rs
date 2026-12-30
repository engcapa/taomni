//! In-memory byte buffers only. The hosted fixture verifies the real
//! dedicated account, transport and WATCH behavior on a disposable key.
use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const KEY: &str = "public_flags:checkout";
fn names() -> Vec<String> {
    vec!["preview".into(), "new_cart".into()]
}
const OK: &[u8] =
    b"+OK\r\n:4\r\n:5\r\n+OK\r\n+QUEUED\r\n+QUEUED\r\n*2\r\n$4\r\ntrue\r\n$5\r\nfalse\r\n";

async fn exchange(reply: &[u8], stop_at: u32) -> (Result<Zeroizing<Vec<u8>>>, String) {
    let (mut stream, mut server) = tokio::io::duplex(8192);
    server.write_all(reply).await.unwrap();
    server.shutdown().await.unwrap();
    let checks = std::cell::Cell::new(0);
    let flags = protocol::read(&mut stream, KEY, &names(), || {
        let n = checks.get() + 1;
        checks.set(n);
        if n == stop_at { Err(Revoked) } else { Ok(()) }
    })
    .await;
    drop(stream);
    let mut sent = String::new();
    server.read_to_string(&mut sent).await.unwrap();
    (flags, sent)
}

#[test]
fn r796_hash_fields_are_named_once_and_independently_classified_as_public() {
    assert!(selection(KEY, &names()));
    for key in [
        "qa:checkout",
        "public_flags",
        "public_flags:",
        "public_flags:cart:*",
        "public_flags:checkout:child",
        "public_flags:user",
        "public_flags:password",
        "public_flags:auth_token",
        "public_flags:x0",
    ] {
        assert!(!selection(key, &names()), "{key}");
    }
    for name in [
        "",
        "0",
        "UPPER",
        "Cart",
        "address",
        "k:id",
        "_field",
        "new__cart",
        "a_b_c_d_e",
        "two words",
        "a*",
        "auth",
        "otp",
        "customer",
        "my_password",
        "guest_user",
        "private_value",
        "secretvalue",
        "mail",
        "phone",
        "checkout_id",
        "foo\n",
    ] {
        assert!(!selection(KEY, &[name.to_owned()]), "{name}");
    }
    assert!(!selection(KEY, &["x".repeat(33)]));
    assert!(!selection(KEY, &["cart".into(), "cart".into()]));
    assert!(!selection(KEY, &[]));
    let mut eight = "abcdefgh"
        .chars()
        .map(|c| c.to_string())
        .collect::<Vec<_>>();
    assert!(selection(KEY, &eight));
    eight.push("more".into());
    assert!(!selection(KEY, &eight));
}

#[test]
fn r796_hash_acl_checks_distinguish_read_only_transaction_commands_from_dryrun_denials() {
    let fields = names();
    let checks = rules(KEY, &fields, "unrelated", "child");
    let allowed = checks
        .iter()
        .filter(|(ok, _)| *ok)
        .map(|(_, args)| args.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        allowed,
        [
            vec!["MULTI"],
            vec!["EXEC"],
            vec!["HSTRLEN", KEY, "preview"],
            vec!["HGET", KEY, "preview"],
            vec!["HSTRLEN", KEY, "new_cart"],
            vec!["HGET", KEY, "new_cart"]
        ]
    );
    for name in [
        "HGETALL",
        "HVALS",
        "HKEYS",
        "HSCAN",
        "HMGET",
        "HRANDFIELD",
        "HSET",
        "HDEL",
        "HINCRBY",
        "EXPIRE",
        "RENAME",
        "EVALSHA",
        "FCALL",
    ] {
        assert!(checks.iter().any(|(ok, c)| !*ok && c[0] == name));
    }
    for other in ["unrelated", "child"] {
        for name in ["WATCH", "HSTRLEN", "HGET"] {
            assert!(
                checks
                    .iter()
                    .any(|(ok, c)| !*ok && c[0] == name && c[1] == other)
            );
        }
    }
}

#[tokio::test]
async fn r796_hash_wire_uses_one_watch_all_preflight_lengths_then_only_the_frozen_hgets() {
    let (result, sent) = exchange(OK, 0).await;
    assert_eq!(result.unwrap().as_slice(), &[1, 0]);
    let mut expected = String::new();
    for args in [
        vec!["WATCH", KEY],
        vec!["HSTRLEN", KEY, "preview"],
        vec!["HSTRLEN", KEY, "new_cart"],
        vec!["MULTI"],
        vec!["HGET", KEY, "preview"],
        vec!["HGET", KEY, "new_cart"],
        vec!["EXEC"],
    ] {
        expected.push_str(&format!("*{}\r\n", args.len()));
        for item in args {
            expected.push('$');
            expected.push_str(&format!("{}\r\n{item}\r\n", item.len()));
        }
    }
    assert_eq!(sent, expected);
}

#[tokio::test]
async fn r796_length_preflight_never_reads_a_single_field_after_a_missing_or_large_member() {
    for length in [
        ":0",
        ":-1",
        ":1",
        ":3",
        ":6",
        ":64",
        ":04",
        ":2147483647",
        "$4",
        "+OK",
        "-ERR",
        "*2",
    ] {
        let stream = format!("+OK\r\n:4\r\n{length}\r\n");
        let (status, sent) = exchange(stream.as_bytes(), 0).await;
        assert!(status.is_err(), "{length}");
        assert!(sent.contains("WATCH"));
        assert_eq!(sent.matches("HSTRLEN").count(), 2);
        assert!(!sent.contains("MULTI") && !sent.contains("HGET") && !sent.contains("EXEC"));
    }
}

#[tokio::test]
async fn r796_hash_wire_rejects_aborted_reordered_malformed_or_partial_transactions_without_retry()
{
    let valid = std::str::from_utf8(OK).unwrap();
    for (old, bad) in [
        ("*2", "*-1"),
        ("*2", "*1"),
        ("*2", "*3"),
        ("*2", "*02"),
        ("*2", "-EXECABORT"),
        ("+QUEUED", "+OK"),
        ("+QUEUED", "-NOPERM"),
        ("+OK", "-MOVED"),
        ("$5\r\nfalse", "$4\r\ntrue"),
        ("$4\r\ntrue", "$5\r\nfalse"),
        ("$4", "$4000"),
        ("$4", "$04"),
        ("$4", "$-1"),
        ("$4", "*1"),
        ("$4", ":1"),
        ("false", "false!"),
        ("true", "TRUE"),
        ("true", "true0"),
        ("false", "null\0"),
        ("false", "1.000"),
        ("false", "fals\n"),
    ] {
        let (result, sent) = exchange(valid.replacen(old, bad, 1).as_bytes(), 0).await;
        assert!(result.is_err(), "{bad}");
        assert_eq!(sent.matches("WATCH").count(), 1);
        assert!(sent.matches("EXEC").count() <= 1);
        assert!(!sent.contains("EVAL") && !sent.contains("SCAN") && !sent.contains("SET"));
    }
    for end in 0..OK.len() {
        let (result, _) = exchange(&OK[..end], 0).await;
        assert!(result.is_err(), "partial frame at {end}");
    }
}

#[tokio::test]
async fn r796_hash_wire_rechecks_the_original_authority_before_each_command_and_release() {
    for stage in 1..=10 {
        let (outcome, sent) = exchange(OK, stage).await;
        assert!(matches!(outcome, Err(Revoked)), "{stage}");
        if stage == 1 {
            assert!(sent.is_empty());
        }
        if stage <= 4 {
            assert!(!sent.contains("MULTI"));
        }
        if stage <= 5 {
            assert!(!sent.contains("HGET"));
        }
        if stage <= 7 {
            assert!(!sent.contains("EXEC"));
        }
        if stage >= 8 {
            assert_eq!(sent.matches("EXEC").count(), 1);
        }
    }
}
