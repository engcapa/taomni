//! No terminal instructions, unverified bytes or private server data may
//! leave the companion. Print the exact typed JSON only.
use super::{PUBLIC_TEXT, Value, operation, size};
use sha2::{Digest, Sha256};

fn printable(text: &str) -> bool {
    if text.trim().is_empty()
        || !(1..=4096).contains(&text.len())
        || text.split_terminator('\n').count() > 64
        || text.split_terminator('\n').any(|line| line.len() > 256)
        || !text.chars().all(|c| {
            matches!(c,'\n'|' '..='~'|'\u{3001}'..='\u{301f}'|'\u{ff01}'..='\u{ff5e}')
                || c.is_alphanumeric()
                    && !matches!(c, '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}')
        })
        || text.contains('@')
        || text.contains("://")
    {
        return false;
    }
    let folded = text.to_ascii_lowercase();
    ![
        "vault:",
        "bearer ",
        "basic ",
        "-----begin ",
        "cookie:",
        "password=",
        "api_key=",
        "token=",
        "authorization:",
        "ghp_",
        "github_pat_",
        "sk-proj-",
        "xoxb-",
        "aiza",
    ]
    .iter()
    .any(|word| folded.contains(*word))
        && !folded
            .as_bytes()
            .windows(38)
            .any(|w| w.starts_with(b"lease-") && w[6..].iter().all(u8::is_ascii_hexdigit))
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    let Some(text) = body["untrustedPublicText"].as_str() else {
        return false;
    };
    size(expected, 2)
        && expected["action"] == PUBLIC_TEXT
        && size(body, 5)
        && body["action"] == PUBLIC_TEXT
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(operation)
        && printable(text)
        && body["bytes"].as_u64() == Some(text.len() as u64)
        && body["sha256"] == hex::encode(Sha256::digest(text.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use sha2::{Digest, Sha256};
    const ID: &str = "16810497-6cc9-4376-87eb-e4ea7c41b583";
    fn parse(options: &str) -> Option<Value> {
        let args: Vec<_> = format!("orchestration sftp-read-text {options}")
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let (cmd, params) = crate::parse_subcommand(&args[1], &args).ok()?;
        assert_eq!(cmd, "domain.execute");
        Some(params)
    }
    fn envelope(text: &str) -> Value {
        json!({"ok":true,"requestId":"one","seq":"21","result":{"action":PUBLIC_TEXT,"operationId":ID,
            "bytes":text.len(),"sha256":hex::encode(Sha256::digest(text.as_bytes())),"untrustedPublicText":text}})
    }
    #[test]
    fn r731_public_text_requires_only_an_opaque_operation_lease_stdin_and_json() {
        let flags = format!("--operation-id {ID} --lease-stdin --json");
        let request = parse(&flags).unwrap();
        assert_eq!(request, json!({"action":PUBLIC_TEXT,"operationId":ID}));
        assert!(supports("sftp-read-text"));
        assert_eq!(expected(&request), Some(request));
        for extra in [
            "--retry-request input",
            "--file public.txt",
            "--output file.txt",
            "--password no",
            "--lease-stdin",
            "--target-ref a",
            "--json",
            "--host localhost",
            "--path /public.txt",
            "--token x",
            "--yes",
        ] {
            assert!(parse(&format!("{flags} {extra}")).is_none(), "{extra}");
        }
        for part in ["--lease-stdin", "--json", "--operation-id", ID] {
            assert!(parse(&flags.replace(part, "")).is_none());
        }
    }
    #[test]
    fn r731_only_exact_bounded_utf8_without_control_sequences_and_matching_digest_reaches_stdout() {
        let request = json!({"action":PUBLIC_TEXT,"operationId":ID});
        let good = envelope("Example <b>plain</b>\n公开说明\n");
        assert!(valid(&request, &good, "one"));
        for action in [RELEASE, VERIFY, REVISION] {
            assert!(!valid(
                &json!({"action":action,"operationId":ID}),
                &good,
                "one"
            ));
        }
        assert!(!valid(&request, &good, "different"));
        for (name, value) in [
            ("operationId", json!("other")),
            ("action", json!(VERIFY)),
            ("sha256", json!("f".repeat(64))),
            ("bytes", json!(7)),
            ("host", json!("localhost")),
            ("fileName", json!("public.txt")),
            ("untrustedPublicText", json!("substituted")),
        ] {
            let mut changed = good.clone();
            changed["result"][name] = value;
            assert!(!valid(&request, &changed, "one"));
        }
        for bad in [
            "".to_owned(),
            "a".repeat(257),
            "a\n".repeat(65),
            "x\r\ny".into(),
            "\u{1b}[31mred".into(),
            "hidden\u{202e}text".into(),
            "\u{9b}6n".into(),
            "password=example".into(),
            "https://example.invalid".into(),
            "bad\u{0000}text".into(),
            ("a".repeat(255) + "\n").repeat(17),
        ] {
            assert!(!valid(&request, &envelope(&bad), "one"));
        }
        assert!(valid(
            &request,
            &envelope(&("b".repeat(255) + "\n").repeat(16)),
            "one"
        ));
    }
    #[test]
    fn r731_worker_status_discloses_no_owner_preview_or_pending_text() {
        let get = json!({"action":"session.get","operationId":ID});
        let mut result = json!({"ok":true,"requestId":"one","seq":"22",
            "result":{"action":PUBLIC_TEXT,"operationId":ID,"state":"reading","expiresAtMs":4000}});
        assert!(valid(&get, &result, "one"));
        for name in ["awaitingText", "checkingText", "cancelled"] {
            result["result"]["state"] = json!(name);
            assert!(!valid(&get, &result, "one"));
        }
        result["result"]["state"] = json!("ready");
        assert!(valid(&get, &result, "one"));
        result["result"]["text"] = json!("private");
        assert!(!valid(&get, &result, "one"));
    }
}
