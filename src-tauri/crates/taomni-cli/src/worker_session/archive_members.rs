//! One bounded inventory projection. Never accept an archive path, choice
//! ordinal, destination, extraction command, digest or file content.
use super::{Value, differences::id, size};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const ACTION: &str = "archive.list_public";

pub(super) fn permitted(text: &str) -> bool {
    ![
        "passcode",
        "credential",
        "accesskey",
        "private",
        "token",
        "secret",
        "bearer",
        "password",
        "passwd",
        "passphrase",
        "auth",
        "cookie",
        "vault",
        "apikey",
        "api_key",
        "api-key",
        "ssh",
        "otp",
        "session",
        "wallet",
        "recovery",
        "kubeconfig",
        "netrc",
        "shadow",
        "id_rsa",
        "id_ecdsa",
        "id_ed25519",
    ]
    .iter()
    .any(|blocked| text.contains(blocked))
        && !text
            .as_bytes()
            .windows(8)
            .any(|s| s.iter().all(u8::is_ascii_digit))
}

fn stem(name: &str) -> bool {
    if !(1..=20).contains(&name.len())
        || !name.starts_with(|c: char| c.is_ascii_alphanumeric())
        || !name.ends_with(|c: char| c.is_ascii_alphanumeric())
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
    {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    permitted(&lower)
        && !matches!(lower.as_str(), "con" | "prn" | "aux" | "nul")
        && !(lower.len() == 4
            && matches!(&lower[..3], "com" | "lpt")
            && matches!(lower.as_bytes()[3], b'1'..=b'9'))
        && !lower.split(['_', '-']).any(|token| {
            matches!(
                token,
                "env" | "pin" | "pw" | "pwd" | "key" | "keys" | "seed" | "mfa" | "jwt"
            )
        })
}

fn entries(items: &[Value]) -> Option<()> {
    let mut last = "";
    let mut seen = BTreeSet::new();
    let mut directories = BTreeMap::new();
    let mut joined = String::new();
    let mut total = 0u64;
    if !(1..=16).contains(&items.len()) {
        return None;
    }
    for item in items {
        let path = item["path"].as_str()?;
        let bytes = item["bytes"].as_u64()?;
        let (base, ext) = path.rsplit_once('.')?;
        total = total.checked_add(bytes)?;
        if !size(item, 2)
            || !(1..=2 * 1024 * 1024).contains(&bytes)
            || total > 8 * 1024 * 1024
            || !(1..=96).contains(&path.len())
            || last >= path
            || !seen.insert(path.to_ascii_lowercase())
            || base.len() > 23
            || base.split('/').count() > 4
            || !base.split('/').all(stem)
            || !matches!(
                ext,
                "txt" | "md" | "csv" | "json" | "toml" | "xml" | "yaml" | "yml"
            )
        {
            return None;
        }
        for (end, _) in path.match_indices('/') {
            let prefix = &path[..end];
            if *directories
                .entry(prefix.to_ascii_lowercase())
                .or_insert(prefix)
                != prefix
            {
                return None;
            }
        }
        joined.extend(
            base.chars()
                .filter(char::is_ascii_alphanumeric)
                .map(|c| c.to_ascii_lowercase()),
        );
        last = path;
    }
    permitted(&joined).then_some(())
}

pub(super) fn valid(request: &Value, result: &Value) -> bool {
    size(request, 2)
        && size(result, 3)
        && request["action"] == ACTION
        && result["action"] == ACTION
        && request["operationId"].as_str().is_some_and(id)
        && request["operationId"] == result["operationId"]
        && result["entries"]
            .as_array()
            .and_then(|rows| entries(rows))
            .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_session::{expected, supports, valid as verify};
    use serde_json::json;
    const ID: &str = "aac0087c-c3dd-4d9b-863b-d084732117a1";
    const COMMAND: &str = "archive-members";

    fn args(flags: &str) -> Option<Value> {
        let items = format!("orchestration {COMMAND} {flags}")
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (kind, request) = crate::parse_subcommand(COMMAND, &items).ok()?;
        assert_eq!(kind, "domain.execute");
        Some(request)
    }
    fn claim() -> Value {
        json!({"action":ACTION,"operationId":ID})
    }
    fn sample() -> Value {
        json!({"action":ACTION,"operationId":ID,"entries":[
            {"path":"README.md","bytes":97},{"path":"docs/status.json","bytes":46}]})
    }
    fn wire(result: Value) -> Value {
        json!({"requestId":"current","ok":true,"seq":"1","result":result})
    }

    #[test]
    fn r1166_cli_archive_members_accepts_only_one_opaque_lease_bound_operation() {
        let flags = format!("--operation-id {ID} --lease-stdin --json");
        assert!(supports(COMMAND));
        assert_eq!(args(&flags), Some(claim()));
        assert_eq!(expected(&claim()), Some(claim()));
        for extra in [
            "--path data.zip",
            "--file data.zip",
            "--entry docs/a.txt",
            "--member 1",
            "--extract",
            "--destination folder",
            "--view public",
            "--retry-request old",
            "--operation-id none",
            "--json",
            "--lease-stdin",
            "--archive data.zip",
        ] {
            assert!(args(&format!("{flags} {extra}")).is_none(), "{extra}");
        }
        for omit in ["--json", "--lease-stdin", ID] {
            assert!(args(&flags.replace(omit, "")).is_none());
        }
        assert!(args(&flags.replace(ID, &ID.to_uppercase())).is_none());
        assert!(args(&flags.replace("-4d9b-", "-1d9b-")).is_none());
        assert!(args(&flags.replace("-863b-", "-f63b-")).is_none());
    }

    #[test]
    fn r1166_cli_archive_members_rejects_foreign_results_private_metadata_and_live_status() {
        assert!(verify(&claim(), &wire(sample()), "current"));
        assert!(!verify(&claim(), &wire(sample()), "previous"));
        let state = json!({"action":ACTION,"operationId":ID,"state":"ready","expiresAtMs":19});
        let get = json!({"action":"session.get","operationId":ID});
        let list = json!({"action":"session.list"});
        assert!(verify(&get, &wire(state.clone()), "current"));
        assert!(verify(&list, &wire(json!({"items":[state]})), "current"));
        assert!(!verify(&get, &wire(sample()), "current"));
        assert!(!verify(&claim(), &wire(state), "current"));
        for field in [
            "archivePath",
            "digest",
            "memberNumbers",
            "source",
            "review",
            "context",
            "subscriptionId",
            "view",
            "crc",
        ] {
            let mut body = sample();
            body[field] = json!("private");
            assert!(!verify(&claim(), &wire(body), "current"));
        }
        for action in [
            "archive.list",
            "archive.extract",
            "viewer.read_public_docx_table",
            "viewer.read_public_xlsx",
        ] {
            let mut body = sample();
            body["action"] = json!(action);
            assert!(!valid(&claim(), &body));
            assert!(!valid(
                &json!({"action":action,"operationId":ID}),
                &sample()
            ));
        }
        let mut body = sample();
        body["operationId"] = json!("8d126053-214a-4f84-af93-3c17bd58ce21");
        assert!(!valid(&claim(), &body));
    }

    #[test]
    fn r1166_cli_archive_members_rejects_aliases_hidden_material_and_out_of_bounds_entries() {
        let check = |rows: Value| {
            let mut body = sample();
            body["entries"] = rows;
            valid(&claim(), &body)
        };
        let make = |path: &str| json!({"path":path,"bytes":1});
        for bad in [
            ".env",
            "../file.txt",
            "/file.txt",
            "a//x.txt",
            "env.txt",
            "config.pem",
            "secret.txt",
            "a.txt/",
            "a/b/c/d/e.md",
            "a/../file.json",
            "COM1.json",
            "DOCS/AUX.xml",
            "a\\b.md",
            "a:b.csv",
            "id_rsa.md",
            "a\u{202e}.txt",
            "a%2Fb.txt",
            "a\n.txt",
            "nested.zip",
            "a.tar.gz",
            "a.html",
            "a12345678.json",
        ] {
            assert!(!check(json!([make(bad)])), "{bad}");
        }
        for rows in [
            json!([]),
            json!([make("a.md"), make("a.md")]),
            json!([make("B.txt"), make("b.txt")]),
            json!([make("Docs/a.md"), make("docs/b.md")]),
            json!([make("x.md"), make("b.md")]),
            json!([make("api.md"), make("keys.md")]),
            json!([{"path":"a.txt","bytes":1,"content":"no"}]),
            json!([{"path":"a.txt","bytes":0}]),
            json!([{"path":"a.txt","bytes":2_097_153}]),
        ] {
            assert!(!check(rows));
        }
        let rows = |n: usize, size: u64| {
            Value::Array(
                (0..n)
                    .map(|i| json!({"path":format!("file{i:02}.md"),"bytes":size}))
                    .collect(),
            )
        };
        assert!(check(rows(16, 524_288)));
        assert!(!check(rows(17, 1)));
        assert!(!check(rows(5, 2_097_152)));
    }
}
