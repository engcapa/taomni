//! Collect only the approved typed summary. Malformed, extra or private
//! fields invalidate the entire envelope before anything can be printed.
use super::{RELEASE, Value, operation, size};

fn version(v: &str) -> bool {
    let mut count = 0;
    for part in v.split('.') {
        if !(1..=4).contains(&part.len())
            || part.len() > 1 && part.starts_with('0')
            || !part.bytes().all(|b| b.is_ascii_digit())
        {
            return false;
        }
        count += 1;
        if count > 3 {
            return false;
        }
    }
    count == 3
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    size(expected, 2)
        && expected["action"] == RELEASE
        && size(body, 5)
        && body["action"] == RELEASE
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(operation)
        && body["version"].as_str().is_some_and(version)
        && matches!(
            body["channel"].as_str(),
            Some("stable" | "beta" | "preview")
        )
        && matches!(
            body["status"].as_str(),
            Some("ready" | "paused" | "retired")
        )
}

#[cfg(test)]
mod tests {
    use super::super::*;
    const ID: &str = "4821feb3-9b31-4fc6-be89-afa9199a7603";

    fn parameters(flags: &str) -> Option<Value> {
        let args: Vec<_> = format!("orchestration sftp-read-release {flags}")
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let (action, params) = crate::parse_subcommand(&args[1], &args).ok()?;
        assert_eq!(action, "domain.execute");
        Some(params)
    }

    #[test]
    fn r641_release_requires_json_and_a_single_opaque_operation_with_a_private_lease() {
        assert!(supports("sftp-read-release"));
        let flags = format!("--operation-id {ID} --lease-stdin --json");
        let p = parameters(&flags).unwrap();
        assert_eq!(p, json!({"action":RELEASE,"operationId":ID}));
        assert_eq!(expected(&p), Some(p));
        for key in [
            "--file release.txt",
            "--host remote",
            "--path /",
            "--password example",
            "--digest abc",
            "--channel beta",
            "--lease-stdin",
            "--json",
            "--retry-request bad",
            "--target-ref any",
        ] {
            assert!(parameters(&format!("{flags} {key}")).is_none(), "{key}");
        }
        for missing in ["--json", "--lease-stdin", "--operation-id"] {
            assert!(parameters(&flags.replace(missing, "")).is_none());
        }
    }

    #[test]
    fn r641_only_the_exact_one_shot_version_channel_and_state_can_be_printed() {
        let p = json!({"action":RELEASE,"operationId":ID});
        let result = json!({"ok":true,"requestId":"one","seq":"27",
            "result":{"action":RELEASE,"operationId":ID,"version":"2.14.7","channel":"stable","status":"ready"}});
        assert!(valid(&p, &result, "one"));
        assert!(!valid(&p, &result, "stale"));
        let original = json!({"action":VERIFY,"operationId":ID});
        assert!(!valid(&original, &result, "one"));
        for (k, v) in [
            ("status", "private"),
            ("channel", "nightly"),
            ("version", "01.2.3"),
            ("version", "2.4"),
            ("version", "2.4.0\n"),
            ("version", "1.2.3.4"),
            ("version", "1.2.33333"),
            ("version", "2.4.1+extra"),
            ("operationId", "bad"),
            ("action", VERIFY),
            ("path", "unexpected"),
            ("fileSha256", "unexpected"),
            ("host", "unexpected"),
        ] {
            let mut altered = result.clone();
            altered["result"][k] = json!(v);
            assert!(!valid(&p, &altered, "one"), "{k}");
        }
        let status = json!({"action":RELEASE,"operationId":ID,"state":"ready","expiresAtMs":4000});
        let mut answer = result;
        answer["result"] = json!({"items":[status]});
        assert!(valid(&json!({"action":"session.list"}), &answer, "one"));
        answer["result"] = status;
        let get = json!({"action":"session.get","operationId":ID});
        assert!(valid(&get, &answer, "one"));
        answer["result"]["version"] = json!("2.14.7");
        assert!(!valid(&get, &answer, "one"));
    }
}
