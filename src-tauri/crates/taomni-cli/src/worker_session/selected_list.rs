//! The original lease may collect a complete, reviewed set exactly once.
//! Never accept a path, a cursor, a replacement ID or an unreviewed field.
use super::{Value, archive_members::permitted, differences::id, size};
pub(super) const ACTION: &str = "fs.list_selected";

fn public_name(name: &str) -> bool {
    name.len() <= 96
        && name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && !name.ends_with('.')
        && !name.contains("..")
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
        && {
            let lower = name.to_ascii_lowercase();
            ![
                "secret",
                "key",
                "token",
                "password",
                "passphrase",
                "passwd",
                "credential",
                "private",
                "accesscode",
                "auth",
                "vault",
                "cookie",
                "session",
                "apikey",
                "ssh",
                "wallet",
                "netrc",
                "kubeconfig",
                "shadow",
                "id_rsa",
                "id_ecdsa",
                "id_ed25519",
                "ghp_",
                "github_pat_",
                "sk-",
                "bearer",
                "xoxb",
                "aiza",
                ".p12",
                ".pfx",
                ".env",
                ".jks",
                ".kdbx",
                ".pem",
            ]
            .iter()
            .any(|part| lower.contains(*part))
        }
}

// Apply the existing ZIP disclosure exclusions to each name and both
// joined representations, without dropping any item from the reviewed set.
fn public_series<'a>(names: impl Iterator<Item = &'a str>) -> bool {
    let mut full = String::new();
    let mut stems = String::new();
    for name in names {
        let lower = name.to_ascii_lowercase();
        if !permitted(&lower) {
            return false;
        }
        let stem = lower.rsplit_once('.').map_or(lower.as_str(), |v| v.0);
        full.extend(lower.chars().filter(char::is_ascii_alphanumeric));
        stems.extend(stem.chars().filter(char::is_ascii_alphanumeric));
    }
    permitted(&full) && permitted(&stems)
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    if !size(expected, 2)
        || expected["action"] != ACTION
        || !expected["operationId"].as_str().is_some_and(id)
        || !size(body, 4)
        || body["action"] != ACTION
        || body["operationId"] != expected["operationId"]
        || !matches!(body["kind"].as_str(), Some("directory" | "regular-file"))
    {
        return false;
    }
    let Some(names) = body["names"].as_array() else {
        return false;
    };
    names.len() <= 32
        && names
            .iter()
            .all(|name| name.as_str().is_some_and(public_name))
        && public_series(names.iter().filter_map(Value::as_str))
        && names
            .windows(2)
            .all(|pair| pair[0].as_str() < pair[1].as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_session::{expected, supports, valid as verify};
    use serde_json::json;
    const ID: &str = "f77f3ae8-5638-4389-94c8-e198b06781cd";
    const NAME: &str = "directory-names";
    fn args(flags: &str) -> Option<Value> {
        let argv = format!("orchestration {NAME} {flags}")
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (kind, request) = crate::parse_subcommand(NAME, &argv).ok()?;
        assert_eq!(kind, "domain.execute");
        Some(request)
    }
    fn claim() -> Value {
        json!({"action":ACTION,"operationId":ID})
    }
    fn send(result: Value) -> Value {
        json!({"ok":true,"seq":"9","requestId":"query","result":result})
    }
    fn result() -> Value {
        json!({"action":ACTION,"operationId":ID,"kind":"regular-file","names":["A.txt","notes.md"]})
    }

    #[test]
    fn r1236_directory_names_requires_json_one_lease_and_no_path_or_retry() {
        let flags = format!("--operation-id {ID} --lease-stdin --json");
        assert!(supports(NAME));
        assert_eq!(args(&flags), Some(claim()));
        assert_eq!(expected(&claim()), Some(claim()));
        for extra in [
            "--lease-stdin",
            "--json",
            "--path .",
            "--folder docs",
            "--run-id run-a",
            "--dispatch-id d",
            "--review digest",
            "--offset 32",
            "--max 12",
            "--kind directory",
            "--retry-request old",
            "--lease x",
            "--type fs.list",
            "--entry a",
            "--view names",
            "--operation-id f77f3ae8-5638-4389-94c8-e198b06781cd",
        ] {
            assert!(args(&format!("{flags} {extra}")).is_none(), "{extra}");
        }
        for missing in [
            format!("--operation-id {ID} --json"),
            format!("--operation-id {ID} --lease-stdin"),
            "--lease-stdin --json".into(),
            flags.replace(ID, "f77f3ae8-5638-1389-94c8-e198b06781cd"),
            flags.replace(ID, &ID.to_uppercase()),
        ] {
            assert!(args(&missing).is_none(), "{missing}");
        }
    }

    #[test]
    fn r1236_directory_names_accepts_sorted_full_snapshots_including_empty() {
        for kind in ["directory", "regular-file"] {
            for count in [0, 1, 32] {
                let names = (0..count)
                    .map(|n| format!("sample-{n:02}"))
                    .collect::<Vec<_>>();
                let body = json!({"kind":kind,"operationId":ID,"action":ACTION,"names":names});
                assert!(verify(&claim(), &send(body), "query"));
            }
        }
        assert!(verify(&claim(), &send(result()), "query"));
    }

    #[test]
    fn r1236_directory_names_rejects_secret_lookalikes_aliases_traversal_and_bad_order() {
        let mut bad = vec![
            json!(["a", "a"]),
            json!(["pass.md", "word.md"]),
            json!(["Pass", "wo_rd"]),
            json!(["12-34.txt", "56-78.txt"]),
            json!(["recover", "y"]),
            json!(["pass", "phrase"]),
            json!(["z", "a"]),
            json!([{"name":"a"}]),
            json!([null]),
            json!(["A.txt", 0]),
            json!("abc"),
            json!(["x".repeat(97)]),
            json!((0..33).map(|n| format!("i{n:02}")).collect::<Vec<_>>()),
        ];
        for name in [
            "",
            " ",
            "a.",
            "a..b",
            "/tmp",
            "a/b",
            "\\foo",
            "../item",
            ".git",
            "-foo",
            "abc\n",
            "a\u{202e}",
            "API_KEY",
            "id_rsa",
            "public.pem",
            "Credentials.json",
            "token.TXT",
            "ssh_config",
            "foo.env",
            "sk-example",
            "gitHub_Pat_g",
            "aizaXYZ",
            "kubeconfig",
            "hello.txt ",
        ] {
            bad.push(json!([name]));
        }
        for names in bad {
            let mut body = result();
            body["names"] = names.clone();
            assert!(!verify(&claim(), &send(body), "query"), "{names}");
        }
    }

    #[test]
    fn r1236_directory_names_rejects_other_operation_action_and_hidden_receipt_fields() {
        for (field, value) in [
            ("operationId", json!("42f10b3f-0779-4129-88e2-0a5f556e23d1")),
            ("action", json!("fs.list")),
            ("kind", json!("file")),
            ("kind", json!("symlink")),
            ("names", Value::Null),
            ("target", json!("/hidden")),
            ("path", json!(".")),
            ("cursor", json!(1)),
            ("digest", json!("unknown")),
            ("body", json!("text")),
            ("entries", json!([])),
        ] {
            let mut body = result();
            body[field] = value;
            assert!(!verify(&claim(), &send(body), "query"), "{field}");
        }
        let mut with_path = claim();
        with_path["path"] = json!("folder");
        assert!(!verify(&with_path, &send(result()), "query"));
        assert!(!verify(&claim(), &send(result()), "other"));
        assert!(!verify(
            &json!({"action":"fs.list","path":"."}),
            &send(result()),
            "query"
        ));
    }

    #[test]
    fn r1236_directory_names_preserves_status_only_and_original_explicit_file_list() {
        let status = json!({"action":ACTION,"operationId":ID,"state":"ready","expiresAtMs":42});
        assert!(verify(
            &json!({"action":"session.list"}),
            &send(json!({"items":[status]})),
            "query"
        ));
        assert!(verify(
            &json!({"action":"session.get","operationId":ID}),
            &send(status.clone()),
            "query"
        ));
        assert!(!verify(&claim(), &send(status), "query"));
        assert!(!verify(
            &json!({"action":"session.get","operationId":ID}),
            &send(result()),
            "query"
        ));
        let argv = "orchestration file-list --path . --lease-stdin --json"
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (_, old) = crate::parse_subcommand("file-list", &argv).unwrap();
        assert_eq!(old, json!({"action":"fs.list","path":"."}));
    }
}
