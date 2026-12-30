//! A single operation, never an endpoint, login, table, row or qualifier.
use super::{Value, foreign_key::id, identifier, json, size};
use std::collections::HashSet;

pub(super) const ACTION: &str = "hbase.get_flags";

pub(super) fn request(operation: &str, flags: &HashSet<&str>) -> Option<Value> {
    (id(operation)
        && flags.contains("--lease-stdin")
        && flags.contains("--json")
        && !flags.contains("--retry-request"))
    .then(|| json!({"operationId":operation,"action":ACTION}))
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    let mut seen = HashSet::new();
    size(expected, 2)
        && expected["action"] == ACTION
        && size(body, 3)
        && body["action"] == ACTION
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(id)
        && body["flags"].as_array().is_some_and(|flags| {
            (2..=8).contains(&flags.len())
                && flags.iter().all(|row| {
                    size(row, 2)
                        && row["value"].is_boolean()
                        && identifier(&row["name"])
                        && row["name"].as_str().is_some_and(|label| {
                            label.len() <= 32
                                && label.strip_prefix("status_").is_some_and(|v| {
                                    v.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                                })
                                && seen.insert(label)
                        })
                })
        })
}

#[cfg(test)]
mod tests {
    use super::{ACTION, Value, json};
    use crate::worker_session::{expected, supports, valid};
    const ID: &str = "416a337e-4cd6-4002-9bda-ac1b1720e2bd";
    const COMMAND: &str = "hbase-flags";
    fn parse(command: &str, tail: &str) -> Option<Value> {
        let args = format!("orchestration {command} {tail}")
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (kind, params) = crate::parse_subcommand(command, &args).ok()?;
        assert_eq!(kind, "domain.execute");
        Some(params)
    }
    fn request() -> Value {
        json!({"action":ACTION,"operationId":ID})
    }

    fn answer() -> Value {
        json!({"ok":true,"requestId":"pick","seq":"12","result":{
            "action":ACTION,"operationId":ID,"flags":[
                {"name":"status_build","value":true},
                {"name":"status_tests","value":false}]
        }})
    }

    #[test]
    fn r1146_cli_hbase_flags_uses_only_the_original_lease_and_operation() {
        let args = format!("--json --operation-id {ID} --lease-stdin");
        assert!(supports(COMMAND));
        assert_eq!(parse(COMMAND, &args), Some(request()));
        assert_eq!(expected(&request()), Some(request()));
        for extra in [
            "--json",
            "--lease-stdin",
            "--retry-request 123",
            "--sql anything",
            "--table x",
            "--hbase-flag",
            "--row a",
            "--rows a,b",
            "--endpoint x",
            "--port 9443",
            "--host x",
            "--token x",
            "--operation-id ignored",
            "--scan",
            "--family pub",
            "--qualifier enabled",
        ] {
            assert!(
                parse(COMMAND, &format!("{args} {extra}")).is_none(),
                "{extra}"
            );
        }
        for missing in [ID, "--operation-id", "--json", "--lease-stdin"] {
            assert!(parse(COMMAND, &args.replace(missing, "")).is_none());
        }
        for invalid in [
            ID.to_uppercase(),
            ID.replace("-4002", "-1002"),
            ID.replace("-9bda", "-1bda"),
        ] {
            assert!(parse(COMMAND, &args.replace(ID, &invalid)).is_none());
        }
        for other in ["hbase-flag", "oracle-describe", "postgres-describe"] {
            assert!(!valid(&parse(other, &args).unwrap(), &answer(), "pick"));
        }
    }
    #[test]
    fn r1146_cli_hbase_flags_never_forwards_selectors_raw_bytes_or_partial_values() {
        assert!(valid(&request(), &answer(), "pick"));
        let old = json!({"ok":true,"requestId":"pick","seq":"12","result":{"action":"hbase.get","operationId":ID,"value":true}});
        assert!(!valid(&request(), &old, "pick"));
        let flag = |n: usize| json!({"name":format!("status_n{n}"),"value":true});
        for count in 0..=9 {
            let mut a = answer();
            a["result"]["flags"] = json!((0..count).map(flag).collect::<Vec<_>>());
            assert_eq!(valid(&request(), &a, "pick"), (2..=8).contains(&count));
        }
        for invalid in [
            flag(0),
            json!({"name":"flag_beta","value":false}),
            json!({"name":"status_2","value":true}),
            json!({"name":"status_ok","value":1}),
            json!({"name":"status_ok","value":"false"}),
            json!({"name":"status_ok","value":false,"row":"x"}),
            json!({"name":"status_A","value":true}),
            json!({"name":format!("status_{}","a".repeat(26)),"value":true}),
        ] {
            let mut a = answer();
            a["result"]["flags"] = json!([flag(0), invalid]);
            assert!(!valid(&request(), &a, "pick"));
        }
    }
    #[test]
    fn r1146_cli_hbase_flags_requires_a_closed_correlated_envelope() {
        for (k, v) in [
            ("operationId", json!(ID.replace("416a", "516a"))),
            ("action", json!("hbase.get")),
            ("token", json!("secret")),
            ("targetRef", json!("opaque")),
            ("serviceId", json!("id")),
            ("table", json!("table")),
            ("clusterId", json!("cluster")),
            ("flags", Value::Null),
        ] {
            let mut a = answer();
            a["result"][k] = v;
            assert!(!valid(&request(), &a, "pick"));
        }
        assert!(!valid(&request(), &answer(), "other"));
        let mut m = request();
        m["row"] = json!("bad");
        assert!(!valid(&m, &answer(), "pick"));
    }
}
