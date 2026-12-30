//! One pre-authorized planner projection. The Worker can supply neither
//! connection settings nor an object name, a size unit or a query.
use super::{Value, foreign_key::id, identifier, json, size};
use std::collections::HashSet;

pub(super) const ACTION: &str = "db.postgres.relation_stats";

pub(super) fn request(operation: &str, flags: &HashSet<&str>) -> Option<Value> {
    (flags.contains("--json") && !flags.contains("--retry-request") && id(operation))
        .then(|| json!({"action":ACTION,"operationId":operation}))
}

fn band(value: &Value, width: u64, limit: u64) -> bool {
    size(value, 2)
        && value["from"].as_u64().is_some_and(|start| {
            start < limit && start % width == 0 && value["below"].as_u64() == Some(start + width)
        })
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    size(expected, 2)
        && expected["action"] == ACTION
        && size(body, 7)
        && body["action"] == ACTION
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(id)
        && identifier(&body["schema"])
        && body["schema"]
            .as_str()
            .is_some_and(|s| s != "information_schema" && !s.starts_with("pg_"))
        && identifier(&body["table"])
        && body["source"] == "pgClassPlanner"
        && match (body.get("estimatedRows"), body.get("estimatedHeapMiB")) {
            (Some(Value::Null), Some(Value::Null)) => true,
            (Some(rows), Some(mib)) => {
                band(rows, 1000, 1_000_000_000_000) && band(mib, 1, 1_048_576)
            }
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::{ACTION, Value, json};
    use crate::worker_session::{expected, supports, valid};

    const ID: &str = "be9cc7d3-d465-45d8-bdf8-36e592023b1c";
    const COMMAND: &str = "postgres-stats";

    fn parse(flags: &str) -> Option<Value> {
        let args = format!("orchestration {COMMAND} {flags}")
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (kind, params) = crate::parse_subcommand(COMMAND, &args).ok()?;
        assert_eq!(kind, "domain.execute");
        Some(params)
    }

    fn claim() -> Value {
        json!({"action":ACTION,"operationId":ID})
    }

    fn answer() -> Value {
        json!({"ok":true,"requestId":"current","seq":"11","result":{
            "action":ACTION, "operationId":ID, "schema":"public", "table":"shapes",
            "source":"pgClassPlanner", "estimatedRows":{"from":2000,"below":3000},
            "estimatedHeapMiB":{"from":0,"below":1}
        }})
    }

    #[test]
    fn r1056_cli_pg_stats_only_accepts_an_original_lease_and_one_uuid() {
        let flags = format!("--operation-id {ID} --lease-stdin --json");
        assert!(supports(COMMAND));
        assert_eq!(parse(&flags), Some(claim()));
        assert_eq!(expected(&claim()), Some(claim()));
        for bad in [
            "--sql select",
            "--table shapes",
            "--column value",
            "--principal role",
            "--host localhost",
            "--database local",
            "--credential text",
            "--schema public",
            "--exact",
            "--analyze",
            "--json",
            "--operation-id bad",
            "--retry-request old",
        ] {
            assert!(parse(&format!("{flags} {bad}")).is_none(), "{bad}");
        }
        for removed in ["--json", "--lease-stdin", "--operation-id", ID] {
            assert!(parse(&flags.replace(removed, "")).is_none());
        }
        for other in [
            "be9cc7d3-d465-15d8-bdf8-36e592023b1c",
            "be9cc7d3-d465-45d8-1df8-36e592023b1c",
            "BE9CC7D3-D465-45D8-BDF8-36E592023B1C",
        ] {
            assert!(parse(&flags.replace(ID, other)).is_none());
        }
    }

    #[test]
    fn r1056_cli_pg_stats_requires_a_consistent_pair_of_bounded_half_open_bands() {
        assert!(valid(&claim(), &answer(), "current"));
        let mut max = answer();
        max["result"]["estimatedRows"] = json!({"from":999999999000_u64,"below":1000000000000_u64});
        max["result"]["estimatedHeapMiB"] = json!({"from":1048575,"below":1048576});
        assert!(valid(&claim(), &max, "current"));
        for key in ["estimatedRows", "estimatedHeapMiB"] {
            for invalid in [
                Value::Null,
                json!(true),
                json!({"from":-1,"below":0}),
                json!({"from":2}),
                json!({"from":1.0,"below":2}),
                json!({"from":"0","below":1}),
                json!({"from":0,"below":2}),
                json!({"from":0,"below":1,"bytes":0}),
                json!({"from":u64::MAX,"below":0}),
                json!({"from":1048576,"below":1048577}),
                json!({"from":1000000000000_u64,"below":1000000001000_u64}),
            ] {
                let mut bad = answer();
                bad["result"][key] = invalid;
                assert!(!valid(&claim(), &bad, "current"));
            }
        }
        let mut unknown = answer();
        unknown["result"]["estimatedRows"] = Value::Null;
        unknown["result"]["estimatedHeapMiB"] = Value::Null;
        assert!(valid(&claim(), &unknown, "current"));
        let fields = unknown["result"].as_object_mut().unwrap();
        fields.remove("estimatedRows");
        fields.insert("rows".into(), Value::Null);
        assert!(!valid(&claim(), &unknown, "current"));
    }

    #[test]
    fn r1056_cli_pg_stats_refuses_legacy_crossed_requests_and_result_side_channels() {
        let answer = answer();
        assert!(!valid(&claim(), &answer, "other"));
        for (key, value) in [
            ("action", json!("db.postgres.foreign_key")),
            ("action", json!("db.postgres.indexes")),
            ("action", json!("db.postgres.describe")),
            ("source", json!("liveCount")),
            ("table", json!("first;second")),
            ("schema", json!("information_schema")),
            ("schema", json!("pg_temp_3")),
            ("relationOid", json!(24511)),
            ("rowCount", json!(2260)),
            ("operationId", json!("a01ff92d-9fe4-4f40-a08b-5f30e98e6753")),
        ] {
            let mut bad = answer.clone();
            bad["result"][key] = value;
            assert!(!valid(&claim(), &bad, "current"), "{key}");
        }
        let mut expected = claim();
        expected["table"] = json!("shapes");
        assert!(!valid(&expected, &answer, "current"));
        let status = json!({"action":ACTION,"operationId":ID,"expiresAtMs":42,"state":"ready"});
        let mut response = answer.clone();
        response["result"] = status;
        let read = json!({"action":"session.get","operationId":ID});
        assert!(valid(&read, &response, "current"));
        assert!(!valid(&read, &answer, "current"));
        assert!(!valid(&claim(), &response, "current"));
        response["result"]["estimatedRows"] = Value::Null;
        assert!(!valid(&read, &response, "current"));
    }
}
