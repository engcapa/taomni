//! A grouped release is not a sequence of single-name reads. Validate
//! the complete explicit view before emitting any one public display name.
use super::{Value, public_name, size};
use std::collections::BTreeSet;
pub(super) const ACTION: &str = "session.read_public_profiles";

pub(super) fn id(raw: &str) -> bool {
    public_name::id(raw)
        && uuid::Uuid::parse_str(raw).is_ok_and(|v| v.get_variant() == uuid::Variant::RFC4122)
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    let mut names = BTreeSet::new();
    size(expected, 3)
        && expected["action"] == "session.get"
        && expected["view"] == "publicDevelopmentNames"
        && size(body, 3)
        && body["action"] == ACTION
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(id)
        && body["profiles"].as_array().is_some_and(|rows| {
            (2..=8).contains(&rows.len())
                && rows.iter().all(|row| {
                    size(row, 4)
                        && row["protocol"] == "Browser"
                        && row["developmentOnly"] == true
                        && row["hasCredentials"] == false
                        && row["name"].as_str().is_some_and(|name| {
                            public_name::name(name) && names.insert(name.to_ascii_lowercase())
                        })
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_session::{expected, supports, valid as checked};
    use serde_json::json;

    const ID: &str = "b23bbb41-7860-48e0-925e-f0739923ca58";
    const COMMAND: &str = "session-public-names";

    fn parse(flags: &str) -> Option<Value> {
        let args = format!("orchestration {COMMAND} {flags}")
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (kind, request) = crate::parse_subcommand(COMMAND, &args).ok()?;
        assert_eq!(kind, "domain.execute");
        Some(request)
    }
    fn claim() -> Value {
        json!({"action":"session.get","operationId":ID,"view":"publicDevelopmentNames"})
    }
    fn row(name: &str) -> Value {
        json!({"name":name,"protocol":"Browser","developmentOnly":true,"hasCredentials":false})
    }
    fn response() -> Value {
        json!({"ok":true,"requestId":"current","seq":"11","result":{
            "action":ACTION,"operationId":ID,"profiles":[row("Dev · Cart"),row("Dev · 结算页面")]
        }})
    }

    #[test]
    fn r896_cli_public_names_requires_one_operation_v4_and_never_accepts_worker_selected_sources() {
        assert!(supports(COMMAND));
        let flags = format!("--operation-id {ID} --lease-stdin --json");
        let request = parse(&flags).unwrap();
        assert_eq!(request, claim());
        assert_eq!(expected(&request), Some(claim()));
        for extra in [
            "--name sample",
            "--session-id abc",
            "--ids a,b",
            "--address localhost",
            "--port 5173",
            "--cursor 1",
            "--all",
            "--fields name",
            "--count 2",
            "--retry-request stale",
            "--json",
            "--lease-stdin",
        ] {
            assert!(parse(&format!("{flags} {extra}")).is_none(), "{extra}");
        }
        assert!(parse("--json --lease-stdin").is_none());
        for flag in ["--json", "--lease-stdin"] {
            assert!(parse(&flags.replace(flag, "")).is_none());
        }
        assert!(parse(&flags.replace(ID, &ID.to_uppercase())).is_none());
        assert!(parse(&flags.replace("-48e0-", "-18e0-")).is_none());
        assert!(parse(&flags.replace("-925e-", "-f25e-")).is_none());
    }

    #[test]
    fn r896_cli_profile_group_has_a_closed_projection_and_no_partial_output_on_a_malformed_tail() {
        let request = claim();
        assert!(checked(&request, &response(), "current"));
        let mut max = response();
        max["result"]["profiles"] = json!(
            (1..=8)
                .map(|i| row(&format!("Dev · Example {i}")))
                .collect::<Vec<_>>()
        );
        assert!(checked(&request, &max, "current"));
        for issue in 0..19 {
            let mut output = max.clone();
            let result = &mut output["result"];
            match issue {
                0 => result["profiles"] = json!([row("Dev · Cart")]),
                1 => result["profiles"] = json!([]),
                2 => result["profiles"]
                    .as_array_mut()
                    .unwrap()
                    .push(row("Dev · More")),
                3 => result["profiles"][7]["name"] = json!("Dev · EXAMPLE 1"),
                4 => result["profiles"][7]["name"] = json!("Dev · http://127.0.0.1/"),
                5 => result["profiles"][7]["protocol"] = json!("SSH"),
                6 => result["profiles"][7]["hasCredentials"] = json!(true),
                7 => result["profiles"][7]["developmentOnly"] = json!(false),
                8 => result["profiles"][7]["profileOperationId"] = json!(ID),
                9 => result["profiles"][7]["port"] = json!(5173),
                10 => result["profiles"][7]["name"] = json!("Dev · secret\nlabel"),
                11 => result["profiles"][7]["name"] = json!("Dev · ghp_abc"),
                12 => result["profiles"][7]["name"] = json!("Dev ·  repeated"),
                13 => result["profiles"][7]["name"] = json!("Dev · ".to_owned() + &"x".repeat(41)),
                14 => result["profiles"][7] = Value::Null,
                15 => result["action"] = json!(public_name::ACTION),
                16 => result["operationId"] = json!(uuid::Uuid::new_v4().to_string()),
                17 => result["extra"] = json!("secret"),
                _ => result["profiles"][7]["name"] = json!("Dev · 资料".repeat(21)),
            }
            assert!(!checked(&request, &output, "current"), "{issue}");
        }
    }

    #[test]
    fn r896_cli_public_names_refuses_single_profile_results_and_keeps_listing_status_only() {
        let one = json!({"action":"session.get","operationId":ID,"view":"publicDevelopment"});
        let status = json!({"action":"session.get","operationId":ID});
        let list = json!({"action":"session.list"});
        let mut reply = response();
        for expected in [&one, &status, &list] {
            assert!(!checked(expected, &reply, "current"));
        }
        assert!(!checked(&claim(), &reply, "another"));
        reply["result"] =
            json!({"operationId":ID,"action":public_name::ACTION,"profile":row("Dev · One")});
        assert!(checked(&one, &reply, "current"));
        assert!(!checked(&claim(), &reply, "current"));
        reply["result"] = json!({"operationId":ID,"action":ACTION,"state":"ready","expiresAtMs":1});
        assert!(checked(&status, &reply, "current"));
        assert!(!checked(&claim(), &reply, "current"));
        let item = reply["result"].clone();
        reply["result"] = json!({"items":[item]});
        assert!(checked(&list, &reply, "current"));
        reply["result"]["items"][0]["profiles"] = response()["result"]["profiles"].clone();
        assert!(!checked(&list, &reply, "current"));
    }
}
