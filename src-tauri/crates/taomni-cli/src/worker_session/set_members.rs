//! Only the approved set label and ordered public membership decisions
//! may be printed by this command. Worker input is one operation UUID.
use super::{SET_MEMBERS, Value, hash_flags, size};
use std::collections::BTreeSet;

pub(super) fn label(name: &str) -> bool {
    hash_flags::label(name)
        && !name.split('_').any(|s| {
            matches!(
                s,
                "admin"
                    | "administrator"
                    | "role"
                    | "roles"
                    | "personal"
                    | "tenant"
                    | "member"
                    | "people"
                    | "customer"
                    | "group"
                    | "prod"
                    | "production"
                    | "profile"
            )
        })
}

pub(super) fn valid(request: &Value, body: &Value) -> bool {
    let mut names = BTreeSet::new();
    size(request, 2)
        && request["action"] == SET_MEMBERS
        && size(body, 4)
        && body["action"] == SET_MEMBERS
        && body["operationId"] == request["operationId"]
        && body["operationId"].as_str().is_some_and(hash_flags::id)
        && body["key"]
            .as_str()
            .and_then(|v| v.strip_prefix("public_set:"))
            .is_some_and(label)
        && body["members"].as_array().is_some_and(|rows| {
            (1..=8).contains(&rows.len())
                && rows.iter().all(|r| {
                    size(r, 2)
                        && r["present"].is_boolean()
                        && r["member"]
                            .as_str()
                            .is_some_and(|v| label(v) && names.insert(v.to_owned()))
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_session::{
        COUNTERS, FLAG, HASH_FLAGS, KEYS, expected, supports, valid as checked,
    };
    use serde_json::json;
    const NAME: &str = "redis-set-members";
    const ID: &str = "07fa67a4-6a6d-4c59-b591-74ddac40d1d7";
    fn parse(flags: &str) -> Option<Value> {
        let args = format!("orchestration {NAME} {flags}")
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (command, request) = crate::parse_subcommand(NAME, &args).ok()?;
        assert_eq!(command, "domain.execute");
        Some(request)
    }
    fn reply() -> Value {
        json!({"ok":true,"requestId":"current","seq":"9","result":{
            "action":SET_MEMBERS,"operationId":ID,"key":"public_set:shipping",
            "members":[{"member":"standard","present":true},{"member":"express","present":false}]}})
    }

    #[test]
    fn r886_cli_set_members_requires_a_single_v4_operation_json_and_original_worker_lease() {
        assert!(supports(NAME));
        let full = format!("--operation-id {ID} --json --lease-stdin");
        let request = parse(&full).unwrap();
        assert_eq!(request, json!({"action":SET_MEMBERS,"operationId":ID}));
        assert_eq!(expected(&request), Some(request.clone()));
        for extra in [
            "--host redis",
            "--key public_set:shipping",
            "--member pickup",
            "--members express",
            "--command SMEMBERS",
            "--cursor 0",
            "--all",
            "--retry-request current",
            "--json",
            "--lease-stdin",
            "--password secret",
            "--route direct",
        ] {
            assert!(parse(&format!("{full} {extra}")).is_none(), "{extra}");
        }
        assert!(parse("--json --lease-stdin").is_none());
        for flag in ["--json", "--lease-stdin"] {
            assert!(parse(&full.replace(flag, "")).is_none());
        }
        for replacement in ["invalid", "00000000-0000-0000-0000-000000000000"] {
            assert!(parse(&full.replace(ID, replacement)).is_none());
        }
        assert!(parse(&full.replace(ID, &ID.to_uppercase())).is_none());
        assert!(parse(&full.replace("-4c59-", "-1c59-")).is_none());
        assert!(parse(&full.replace("-b591-", "-f591-")).is_none());
    }

    #[test]
    fn r886_cli_set_members_checks_names_bits_receipt_identity_and_rejects_extra_outputs() {
        let request = json!({"action":SET_MEMBERS,"operationId":ID});
        assert!(checked(&request, &reply(), "current"));
        assert!(!checked(&request, &reply(), "other"));
        assert!(!checked(
            &json!({"action":SET_MEMBERS,"operationId":ID,"view":"all"}),
            &reply(),
            "current"
        ));
        for action in [
            COUNTERS,
            HASH_FLAGS,
            KEYS,
            FLAG,
            "session.get",
            "session.list",
        ] {
            assert!(!checked(
                &json!({"action":action,"operationId":ID}),
                &reply(),
                "current"
            ));
        }
        for issue in 0..20 {
            let mut value = reply();
            let result = &mut value["result"];
            match issue {
                0 => result["members"][0]["member"] = json!("express"),
                1 => result["key"] = json!("public_flags:shipping"),
                2 => result["key"] = json!("public_set:*"),
                3 => result["members"][0]["member"] = json!("api_token"),
                4 => result["members"][0]["member"] = json!("production"),
                5 => result["members"][0]["member"] = json!("x".repeat(33)),
                6 => result["members"][0]["member"] = json!("a_b_c_d_e"),
                7 => result["members"][0]["member"] = json!("A"),
                8 => result["members"][0]["present"] = json!(1),
                9 => result["members"][0]["present"] = json!("true"),
                10 => result["members"][0]["present"] = Value::Null,
                11 => result["members"][0]["score"] = json!(3),
                12 => result["members"] = json!([]),
                13 => {
                    result["members"] = json!(
                        "abcdefghi"
                            .chars()
                            .map(|c| json!({"member":c.to_string(),"present":true}))
                            .collect::<Vec<_>>()
                    )
                }
                14 => result["raw"] = json!("unknown"),
                15 => result["action"] = json!(HASH_FLAGS),
                16 => result["operationId"] = json!(uuid::Uuid::new_v4().to_string()),
                17 => result["key"] = json!("public_set:tenant"),
                18 => result["members"][0]["member"] = json!("a\nb"),
                _ => result["members"][0]["member"] = json!("x__y"),
            }
            assert!(!checked(&request, &value, "current"), "{issue}");
        }
    }

    #[test]
    fn r886_cli_status_discloses_only_availability_for_the_new_set_operation() {
        let mut response = reply();
        response["result"] =
            json!({"operationId":ID,"action":SET_MEMBERS,"state":"ready","expiresAtMs":1000});
        let get = json!({"action":"session.get","operationId":ID});
        let list = json!({"action":"session.list"});
        assert!(checked(&get, &response, "current"));
        assert!(!checked(
            &json!({"action":SET_MEMBERS,"operationId":ID}),
            &response,
            "current"
        ));
        let item = response["result"].clone();
        response["result"] = json!({"items":[item]});
        assert!(checked(&list, &response, "current"));
        response["result"]["items"][0]["members"] = reply()["result"]["members"].clone();
        assert!(!checked(&list, &response, "current"));
        response["result"]["items"][0] = reply()["result"].clone();
        assert!(!checked(&list, &response, "current"));
    }
}
