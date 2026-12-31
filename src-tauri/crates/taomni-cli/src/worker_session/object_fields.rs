//! Validate one opaque operation and only the fields the renderer promises.
//! The user and the host alone choose the target, field set and credential.
use super::{OBJECT_FIELDS, Value, operation, size};

pub(super) fn allowed(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name.as_bytes()[0].is_ascii_lowercase()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !name.ends_with('_')
        && !name.contains("__")
        && ![
            "secret",
            "token",
            "password",
            "passwd",
            "passcode",
            "credential",
            "cookie",
            "auth",
            "private",
            "otp",
            "session",
            "apikey",
            "api_key",
            "signature",
            "seed",
            "recovery",
            "constructor",
            "prototype",
        ]
        .iter()
        .any(|value| name.contains(value))
        && !name.split('_').any(|piece| {
            matches!(
                piece,
                "pin" | "key" | "code" | "pw" | "pwd" | "sms" | "mfa" | "jwt"
            )
        })
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    let Some(rows) = body["fields"].as_array() else {
        return false;
    };
    size(body, 3)
        && body["action"] == OBJECT_FIELDS
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(operation)
        && (1..=16).contains(&rows.len())
        && rows.iter().all(|row| {
            size(row, 2)
                && row["name"].as_str().is_some_and(allowed)
                && (row["value"].is_boolean()
                    || row["value"]
                        .as_i64()
                        .is_some_and(|n| n.unsigned_abs() <= 9_007_199_254_740_991))
        })
        && rows
            .windows(2)
            .all(|w| w[0]["name"].as_str() < w[1]["name"].as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_session::{expected, valid as response};
    use serde_json::json;

    const ID: &str = "b79ad6bf-fd74-47d9-b1b0-bb7eeab62ade";

    fn parse(extra: &str) -> Option<(&'static str, Value)> {
        let args =
            format!("orchestration object-fields --lease-stdin --json --operation-id {ID} {extra}")
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>();
        crate::parse_subcommand(&args[1], &args).ok()
    }
    fn status() -> Value {
        json!({"operationId":ID,"state":"ready","action":OBJECT_FIELDS,"expiresAtMs":20000})
    }
    fn answer(result: Value) -> Value {
        json!({"ok":true,"requestId":"status-fields","seq":"17","result":result})
    }

    #[test]
    fn r591_object_fields_accepts_an_opaque_operation_only_and_reports_no_object_selector() {
        let (op, key) = parse("").unwrap();
        assert_eq!(op, "domain.execute");
        assert_eq!(key, json!({"action":OBJECT_FIELDS,"operationId":ID}));
        assert_eq!(expected(&key), Some(key));
        assert!(super::super::supports("object-fields"));
        for extra in [
            "--fields a",
            "--key other.json",
            "--operation-id another",
            "--url service",
            "--bucket reports",
            "--secret hidden",
            "--path file",
            "--digest tag",
            "--lease-stdin",
        ] {
            assert!(parse(extra).is_none(), "{extra}");
        }
        let descriptor = json!({"action":"session.get","operationId":ID});
        assert!(response(&descriptor, &answer(status()), "status-fields"));
        let mut with_field = status();
        with_field["fields"] = json!([]);
        assert!(!response(&descriptor, &answer(with_field), "status-fields"));
        assert!(response(
            &json!({"action":"session.list"}),
            &answer(json!({"items":[status()]})),
            "status-fields"
        ));
    }

    #[test]
    fn r591_rejects_unsorted_duplicate_sensitive_unbounded_or_non_scalar_object_fields() {
        let (_, key) = parse("").unwrap();
        let allowed =
            json!([{"name":"delta","value":-9007199254740991i64},{"name":"ready","value":true}]);
        let good = json!({"operationId":ID,"action":OBJECT_FIELDS,"fields":allowed});
        let check = |raw| response(&key, &answer(raw), "status-fields");
        assert!(check(good.clone()));
        assert!(!response(&key, &answer(good.clone()), "other-request"));
        for patch in [
            json!({"action":"storage.verify_object"}),
            json!({"key":"unused"}),
            json!({"operationId":"21b49627-b21c-4c11-9d62-e81710fb2bf0"}),
            json!({"fields":[]}),
            json!({"fields":[allowed[0],allowed[0]]}),
            json!({"fields":[allowed[1],allowed[0]]}),
            json!({"fields":[{"name":"delta","value":1,"raw":"hidden"}]}),
            json!({"fields":(0..17).map(|i|json!({"name":format!("a{i:02}"),"value":i})).collect::<Vec<_>>()}),
        ] {
            let mut row = good.clone();
            row.as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            assert!(!check(row));
        }
        for v in [
            json!(null),
            json!(1.25),
            json!(-9007199254740992i64),
            json!(9007199254740992u64),
            json!("true"),
            json!([true]),
            json!({"a":1}),
        ] {
            let mut row = good.clone();
            row["fields"][0]["value"] = v;
            assert!(!check(row));
        }
        for name in [
            "",
            "1x",
            "account_pin",
            "api_key",
            "access_token",
            "a/b",
            "a__b",
            "a.json",
            "Delta",
            "authorization",
            "password",
            "a012345678901234567890123456789012",
        ] {
            let mut row = good.clone();
            row["fields"][0]["name"] = json!(name);
            assert!(!check(row));
        }
    }
}
