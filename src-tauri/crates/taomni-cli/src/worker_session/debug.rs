//! A debug result is an existing terminal observation. The worker
//! never chooses a program, breakpoint, expression, frame or variable.
use super::{Uuid, Value, identifier, size};

pub(super) const ACTION: &str = "dap.start";

pub(super) fn id(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|v| {
        v.get_version_num() == 4
            && v.get_variant() == uuid::Variant::RFC4122
            && v.to_string() == value
    })
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    let Some(line) = body["line"].as_u64().filter(|n| (3..=126).contains(n)) else {
        return false;
    };
    size(expected, 2)
        && size(body, 7)
        && expected["action"] == ACTION
        && body["action"] == ACTION
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(id)
        && body["nextLine"] == line + 1
        && identifier(&body["variable"])
        && body["variable"].as_str().is_some_and(|s| s.len() <= 31)
        && ["before", "after"].iter().all(|&field| {
            body[field]
                .as_i64()
                .is_some_and(|v| i32::try_from(v).is_ok())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const ID: &str = "d25ae574-7f46-4077-9ad5-c7d20da31f4f";
    fn parse(text: &str) -> Result<(&'static str, Value), (&'static str, String)> {
        let args = format!("orchestration debug-step-result {text}")
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        super::super::parse("debug-step-result", &args)
    }

    #[test]
    fn r921_debug_claims_never_authorize_a_second_request_or_any_user_supplied_debug_arguments() {
        assert!(super::super::supports("debug-step-result"));
        let args = format!("--operation-id {ID} --lease-stdin --json");
        let (method, params) = parse(&args).unwrap();
        assert_eq!(method, "domain.execute");
        assert_eq!(params, json!({"action":ACTION,"operationId":ID}));
        assert_eq!(super::super::expected(&params), Some(params));
        for flag in [
            "--line 3",
            "--frame 0",
            "--expression x",
            "--listen localhost",
            "--pid 1",
            "--program local",
            "--command next",
            "--variable x",
            "--retry-request previous",
            "--operation-id other",
        ] {
            assert!(parse(&format!("{args} {flag}")).is_err());
        }
        for bad in [
            args.replace("--json", ""),
            args.replace("--lease-stdin", ""),
            args.replace(ID, &ID.to_uppercase()),
            args.replace("-4077-", "-5077-"),
            args.replace("-9ad5-", "-0ad5-"),
        ] {
            assert!(parse(&bad).is_err());
        }
    }

    #[test]
    fn r921_debug_receipt_only_contains_adjacent_lines_one_variable_and_signed_int_values() {
        let expected = json!({"operationId":ID,"action":ACTION});
        let good = json!({"ok":true,"requestId":"id","seq":"7","result":{"operationId":ID,"action":ACTION,
            "variable":"total","line":3,"nextLine":4,"before":i32::MIN,"after":i32::MAX}});
        assert!(super::super::valid(&expected, &good, "id"));
        assert!(!super::super::valid(&expected, &good, "wrong"));
        for (key, bad) in [
            ("operationId", json!(Uuid::new_v4().to_string())),
            ("action", json!("dap.evaluate")),
            ("variable", json!("$pc")),
            ("variable", json!("n+1")),
            ("variable", json!("a".repeat(32))),
            ("before", json!("12")),
            ("after", json!(1.5)),
            ("after", json!(2147483648_i64)),
            ("line", json!(2)),
            ("nextLine", json!(7)),
            ("stack", json!([])),
            ("output", json!("private")),
            ("source", json!("path")),
        ] {
            let mut response = good.clone();
            response["result"][key] = bad;
            assert!(!super::super::valid(&expected, &response, "id"), "{key}");
        }
        let mut query = expected.clone();
        query["expression"] = json!("total");
        assert!(!super::super::valid(&query, &good, "id"));
    }
}
