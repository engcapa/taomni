//! A public flag selection has no worker-provided key, field list,
//! command, address, credential, route, retry or transaction options.
use super::{HASH_FLAGS, Uuid, Value, size};
use std::collections::BTreeSet;

pub(super) fn id(s: &str) -> bool {
    Uuid::parse_str(s).is_ok_and(|u| {
        u.get_version_num() == 4 && u.get_variant() == uuid::Variant::RFC4122 && u.to_string() == s
    })
}
pub(super) fn label(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name.split('_').count() <= 4
        && name.split('_').all(|part| {
            !part.is_empty()
                && part.bytes().all(|b| b.is_ascii_lowercase())
                && !matches!(
                    part,
                    "id" | "key"
                        | "otp"
                        | "pin"
                        | "card"
                        | "user"
                        | "auth"
                        | "mfa"
                        | "mail"
                        | "pat"
                        | "ghp"
                )
        })
        && ![
            "password",
            "secret",
            "token",
            "credential",
            "account",
            "private",
            "address",
            "session",
            "payment",
            "customer",
            "email",
            "phone",
            "login",
            "bearer",
            "github",
        ]
        .iter()
        .any(|s| name.contains(*s))
}
pub(super) fn valid(request: &Value, body: &Value) -> bool {
    let mut names = BTreeSet::new();
    size(request, 2)
        && request["action"] == HASH_FLAGS
        && size(body, 4)
        && body["operationId"] == request["operationId"]
        && body["action"] == HASH_FLAGS
        && body["operationId"].as_str().is_some_and(id)
        && body["key"]
            .as_str()
            .and_then(|v| v.strip_prefix("public_flags:"))
            .is_some_and(label)
        && body["flags"].as_array().is_some_and(|rows| {
            (1..=8).contains(&rows.len())
                && rows.iter().all(|item| {
                    size(item, 2)
                        && item["value"].is_boolean()
                        && item["field"]
                            .as_str()
                            .is_some_and(|s| label(s) && names.insert(s.to_owned()))
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_session::{COUNTERS, FLAG, KEYS, expected, supports, valid as checked};
    use serde_json::json;
    const ID: &str = "fea7b809-a1fe-48d3-a09c-6c2d1da1274c";
    const NAME: &str = "redis-hash-flags";

    fn parse(flags: &str) -> Option<Value> {
        let args = format!("orchestration {NAME} {flags}")
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (name, payload) = crate::parse_subcommand(NAME, &args).ok()?;
        assert_eq!(name, "domain.execute");
        Some(payload)
    }
    fn reply() -> Value {
        json!({"ok":true,"seq":"2","requestId":"current","result":{"action":HASH_FLAGS,"operationId":ID,
            "key":"public_flags:checkout","flags":[{"field":"preview","value":true},{"field":"new_cart","value":false}]}})
    }
    #[test]
    fn r796_cli_hash_claim_requires_one_scoped_opaque_id_json_and_the_original_lease() {
        assert!(supports(NAME));
        let flags = format!("--operation-id {ID} --json --lease-stdin");
        let request = parse(&flags).unwrap();
        assert_eq!(request, json!({"action":HASH_FLAGS,"operationId":ID}));
        assert_eq!(expected(&request), Some(request.clone()));
        for extra in [
            "--key checkout",
            "--fields preview",
            "--field preview",
            "--tx",
            "--command HGETALL",
            "--script pass",
            "--host redis",
            "--password secret",
            "--cursor 0",
            "--retry-request unsafe",
            "--json",
            "--lease-stdin",
        ] {
            assert!(parse(&format!("{flags} {extra}")).is_none(), "{extra}");
        }
        for wrong in [
            "--operation-id invalid --json --lease-stdin",
            "--lease-stdin --json",
            "--operation-id 00000000-0000-0000-0000-000000000000 --json --lease-stdin",
        ] {
            assert!(parse(wrong).is_none());
        }
        for deleted in ["--json", "--lease-stdin"] {
            assert!(parse(&flags.replace(deleted, "")).is_none());
        }
        assert!(parse(&flags.replace(ID, &ID.to_uppercase())).is_none());
        assert!(parse(&flags.replace("-48d3-", "-18d3-")).is_none());
    }

    #[test]
    fn r796_cli_hash_result_never_accepts_arbitrary_strings_extra_fields_or_duplicate_names() {
        let request = json!({"action":HASH_FLAGS,"operationId":ID});
        assert!(checked(&request, &reply(), "current"));
        assert!(!checked(&request, &reply(), "other"));
        for other in [KEYS, FLAG, COUNTERS] {
            assert!(!checked(
                &json!({"action":other,"operationId":ID}),
                &reply(),
                "current"
            ));
        }
        let mut status = reply();
        status["result"] =
            json!({"operationId":ID,"action":HASH_FLAGS,"state":"ready","expiresAtMs":123});
        assert!(checked(
            &json!({"action":"session.get","operationId":ID}),
            &status,
            "current"
        ));
        for change in 0..16 {
            let mut reply = reply();
            let result = &mut reply["result"];
            match change {
                0 => result["key"] = json!("qa:checkout"),
                1 => result["key"] = json!("public_flags:*"),
                2 => result["key"] = json!("public_flags:session"),
                3 => result["flags"] = json!([]),
                4 => result["flags"][0]["value"] = json!(1),
                5 => result["flags"][1]["value"] = json!("false"),
                6 => result["flags"][0]["field"] = json!("new_cart"),
                7 => result["flags"][0]["field"] = json!("api_token"),
                8 => result["flags"][0]["field"] = json!("A"),
                9 => result["flags"][1]["host"] = json!("private"),
                10 => result["action"] = json!(COUNTERS),
                11 => result["principal"] = json!("private"),
                12 => result["operationId"] = json!(Uuid::new_v4().to_string()),
                13 => {
                    result["flags"] = json!(
                        "abcdefghi"
                            .chars()
                            .map(|c| json!({"field":c.to_string(),"value":true}))
                            .collect::<Vec<_>>()
                    )
                }
                14 => result["flags"][0]["field"] = json!("a".repeat(33)),
                _ => result["flags"][0]["value"] = Value::Null,
            }
            assert!(!checked(&request, &reply, "current"), "{change}");
        }
    }
}
