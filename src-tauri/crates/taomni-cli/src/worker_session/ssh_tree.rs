use super::{SSH_TREE, Value, operation, size};

pub(super) fn valid_result(expected: &Value, body: &Value) -> bool {
    size(expected, 2)
        && size(body, 4)
        && body["action"] == SSH_TREE
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(operation)
        && body["treeMatches"].is_boolean()
        && body["exitCode"].as_u64() == Some(0)
}

#[cfg(test)]
mod tests {
    use super::super::*;

    #[test]
    fn r1541_tree_cli_consumes_only_the_fixed_projection_for_this_operation() {
        let id = "9e641041-6e2b-4bf8-9209-ec5c43f3f835";
        let parse = |suffix: &str| {
            let args: Vec<_> =
                format!("orchestration ssh-tree --operation-id {id} --lease-stdin --json {suffix}")
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect();
            crate::parse_subcommand(&args[1], &args)
        };
        for extra in [
            "--path example",
            "--host example",
            "--command status",
            "--expected-tree abc",
            "--password example",
        ] {
            assert!(parse(extra).is_err());
        }
        let params = parse("").unwrap().1;
        assert_eq!(params, json!({"action": SSH_TREE, "operationId":id}));
        assert_eq!(expected(&params), Some(params.clone()));
        for value in [true, false] {
            let reply = json!({"ok":true,"requestId":"req","seq":"4",
                "result":{"operationId":id,"action":SSH_TREE,"treeMatches":value,"exitCode":0}});
            assert!(valid(&params, &reply, "req"));
            for (field, wrong) in [
                ("action", json!(REVISION)),
                ("operationId", json!(Uuid::new_v4().to_string())),
                ("exitCode", json!(1)),
                ("treeMatches", json!("true")),
                ("matches", json!(true)),
                ("oid", json!("a".repeat(40))),
                ("stdout", json!("private")),
            ] {
                let mut bad = reply.clone();
                bad["result"][field] = wrong;
                assert!(!valid(&params, &bad, "req"));
            }
        }
    }
}
