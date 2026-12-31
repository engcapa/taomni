//! An operation id is the only selection a worker may supply. Keep the
//! same v4 identifier, lease, JSON and no-retry rules for prior Redis reads.
use super::{HASH_FLAGS, SET_MEMBERS, Value, hash_flags, json, set_members, size};
use std::collections::{BTreeSet, HashSet};

pub(super) const ACTION: &str = "redis.read_public_scores";

pub(super) fn reviewed_request(name: &str, id: &str, flags: &HashSet<&str>) -> Option<Value> {
    let action = match name {
        "redis-public-scores" => ACTION,
        "redis-set-members" => SET_MEMBERS,
        "redis-hash-flags" => HASH_FLAGS,
        _ => return None,
    };
    (hash_flags::id(id)
        && flags.contains("--json")
        && flags.contains("--lease-stdin")
        && !flags.contains("--retry-request"))
    .then(|| json!({"action":action,"operationId":id}))
}

fn label(value: &str) -> bool {
    set_members::label(value)
        && !value.split('_').any(|part| {
            matches!(
                part,
                "person"
                    | "salary"
                    | "finance"
                    | "balance"
                    | "credit"
                    | "billing"
                    | "pay"
                    | "wallet"
                    | "location"
                    | "address"
                    | "ip"
                    | "device"
                    | "access"
            )
        })
}

pub(super) fn valid(request: &Value, body: &Value) -> bool {
    let mut unique = BTreeSet::new();
    size(request, 2)
        && request["action"] == ACTION
        && size(body, 3)
        && body["action"] == ACTION
        && body["operationId"] == request["operationId"]
        && body["operationId"].as_str().is_some_and(hash_flags::id)
        && body["scores"].as_array().is_some_and(|rows| {
            (1..=8).contains(&rows.len())
                && rows.iter().all(|row| {
                    size(row, 2)
                        && row["score"]
                            .as_i64()
                            .is_some_and(|score| i32::try_from(score).is_ok())
                        && row["alias"]
                            .as_str()
                            .is_some_and(|alias| label(alias) && unique.insert(alias.to_owned()))
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_session::{COUNTERS, FLAG, KEYS, expected, supports, valid as checked};
    const CMD: &str = "redis-public-scores";
    const ID: &str = "48c3b9dc-b2af-4c2d-9cda-01241d3797a4";

    fn parse(name: &str, flags: &str) -> Option<Value> {
        let args = format!("orchestration {name} {flags}")
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (route, params) = crate::parse_subcommand(name, &args).ok()?;
        assert_eq!(route, "domain.execute");
        Some(params)
    }

    fn request() -> Value {
        json!({"operationId":ID,"action":ACTION})
    }
    fn answer() -> Value {
        json!({"ok":true,"requestId":"current","seq":"11","result":{
           "action":ACTION,"operationId":ID,"scores":[{"alias":"cedar","score":i32::MIN},
           {"alias":"alder","score":0},{"alias":"elm","score":i32::MAX}]
        }})
    }

    #[test]
    fn r1386_cli_score_requests_require_an_original_lease_and_one_operation_without_member_or_route_input()
     {
        let flags = format!("--operation-id {ID} --json --lease-stdin");
        for (name, action) in [
            (CMD, ACTION),
            ("redis-set-members", SET_MEMBERS),
            ("redis-hash-flags", HASH_FLAGS),
        ] {
            assert!(supports(name));
            let parsed = parse(name, &flags).unwrap();
            assert_eq!(parsed, json!({"operationId":ID,"action":action}));
            assert_eq!(expected(&parsed), Some(parsed));
            for extra in [
                "--json",
                "--lease-stdin",
                "--key public_scores:builds",
                "--alias red",
                "--member alpha",
                "--from 5",
                "--route direct",
                "--score 5",
                "--command zrange",
                "--host redis",
                "--retry-request old",
                "--view all",
                "--password hidden",
            ] {
                assert!(
                    parse(name, &format!("{flags} {extra}")).is_none(),
                    "{name} {extra}"
                );
            }
            for missing in ["--json", "--lease-stdin"] {
                assert!(parse(name, &flags.replace(missing, "")).is_none());
            }
            for fake in [
                ID.to_uppercase(),
                ID.replace("-4c2d-", "-1c2d-"),
                ID.replace("-9cda-", "-0cda-"),
                String::new(),
            ] {
                assert!(parse(name, &flags.replace(ID, &fake)).is_none());
            }
        }
    }

    #[test]
    fn r1386_cli_score_answers_are_closed_canonical_integer_aliases_tied_to_one_action() {
        assert!(checked(&request(), &answer(), "current"));
        assert!(!checked(&request(), &answer(), "other"));
        for action in [
            COUNTERS,
            HASH_FLAGS,
            SET_MEMBERS,
            KEYS,
            FLAG,
            "session.list",
            "session.get",
        ] {
            assert!(!checked(
                &json!({"operationId":ID,"action":action}),
                &answer(),
                "current"
            ));
        }
        assert!(!checked(
            &json!({"operationId":ID,"action":ACTION,"member":"raw"}),
            &answer(),
            "current"
        ));
        for score in [
            Value::Null,
            json!("1"),
            json!(1.5),
            json!(1.0f64),
            json!(2147483648i64),
            json!(-2147483649i64),
            json!(true),
            json!({"amount":1}),
        ] {
            let mut forged = answer();
            forged["result"]["scores"][1]["score"] = score;
            assert!(!checked(&request(), &forged, "current"));
        }
        for alias in [
            "",
            "cedar",
            "Admin",
            "admin",
            "customer",
            "user_id",
            "pay_rate",
            "a2",
            "bad key",
            "raw:alpha",
            "secret",
            "x\n",
        ] {
            let mut forged = answer();
            forged["result"]["scores"][1]["alias"] = json!(alias);
            assert!(!checked(&request(), &forged, "current"), "{alias}");
        }
        for n in 0..8 {
            let mut forged = answer();
            let result = &mut forged["result"];
            match n {
                0 => result["key"] = json!("public_scores:builds"),
                1 => result["scores"][0]["member"] = json!("alpha"),
                2 => result["scores"] = json!([]),
                3 => result["scores"][0] = Value::Null,
                4 => result["scores"] = json!(["x", "y"]),
                5 => result["operationId"] = json!(ID.to_uppercase()),
                6 => result["action"] = json!(SET_MEMBERS),
                _ => {
                    result["scores"] = json!(
                        ["a", "b", "c", "d", "e", "f", "g", "h", "i"]
                            .map(|a| json!({"alias":a,"score":0}))
                    )
                }
            }
            assert!(!checked(&request(), &forged, "current"), "{n}");
        }
    }

    #[test]
    fn r1386_cli_session_metadata_never_includes_scores_or_keys() {
        let body = json!({"operationId":ID,"action":ACTION,"state":"ready","expiresAtMs":1234});
        assert!(super::super::status(&body));
        let mut changed = body.clone();
        changed["operationId"] = json!(ID.replace("-4c2d-", "-1c2d-"));
        assert!(!super::super::status(&changed));
        for field in ["scores", "key", "members", "alias", "view"] {
            let mut forged = body.clone();
            forged[field] = json!("raw");
            assert!(!super::super::status(&forged));
        }
        assert!(!super::valid(&request(), &body));
    }
}
