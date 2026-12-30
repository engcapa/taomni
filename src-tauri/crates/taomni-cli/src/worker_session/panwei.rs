//! A single operation, never an endpoint, login, SQL string or column selector.
use super::{Value, foreign_key::id, identifier, json, size};
use std::collections::HashSet;

pub(super) const ACTION: &str = "db.panweidb.describe";

pub(super) fn request(operation: &str, flags: &HashSet<&str>) -> Option<Value> {
    (id(operation)
        && flags.contains("--lease-stdin")
        && flags.contains("--json")
        && !flags.contains("--retry-request"))
    .then(|| json!({"operationId":operation,"action":ACTION}))
}

fn relation(value: &Value) -> bool {
    identifier(value)
        && value
            .as_str()
            .is_some_and(|name| !name.starts_with("pg_") && !name.starts_with("gs_"))
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    let mut seen = HashSet::new();
    size(expected, 2)
        && expected["action"] == ACTION
        && size(body, 5)
        && body["action"] == ACTION
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(id)
        && relation(&body["schema"])
        && relation(&body["table"])
        && !matches!(
            body["schema"].as_str(),
            Some(
                "public"
                    | "information_schema"
                    | "dbe_perf"
                    | "db4ai"
                    | "dbe_pldeveloper"
                    | "snapshot"
                    | "sys"
                    | "pkg_service"
            )
        )
        && body["columns"].as_array().is_some_and(|columns| {
            (1..=32).contains(&columns.len())
                && columns.iter().all(|c| {
                    size(c, 3)
                        && identifier(&c["name"])
                        && seen.insert(c["name"].as_str())
                        && c["nullable"].is_boolean()
                        && matches!(
                            c["category"].as_str(),
                            Some(
                                "boolean"
                                    | "integer"
                                    | "number"
                                    | "text"
                                    | "temporal"
                                    | "binary"
                                    | "uuid"
                            )
                        )
                })
        })
}

#[cfg(test)]
mod tests {
    use super::{ACTION, Value, json};
    use crate::worker_session::{expected, supports, valid};
    const ID: &str = "416a337e-4cd6-4002-9bda-ac1b1720e2bd";
    const COMMAND: &str = "panweidb-describe";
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
            "action":ACTION,"operationId":ID,"schema":"approved","table":"shapes","columns":[
                {"name":"shape_id","category":"integer","nullable":false},
                {"name":"name","category":"text","nullable":true}]
        }})
    }

    #[test]
    fn r1076_cli_panwei_one_lease_only_no_retry_no_selectors_or_engine_substitution() {
        let args = format!("--json --operation-id {ID} --lease-stdin");
        assert!(supports(COMMAND));
        assert_eq!(parse(COMMAND, &args), Some(request()));
        assert_eq!(expected(&request()), Some(request()));
        for extra in [
            "--json",
            "--lease-stdin",
            "--retry-request 123",
            "--sql anything",
            "--table t",
            "--column a",
            "--host host",
            "--password test",
            "--user test",
            "--version-function version",
            "--operation-id ignored",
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
        for other in [
            "postgres-describe",
            "mysql-describe",
            "mariadb-describe",
            "postgres-stats",
        ] {
            assert!(!valid(&parse(other, &args).unwrap(), &answer(), "pick"));
        }
    }

    #[test]
    fn r1076_cli_panwei_only_bounded_ordered_catalog_columns_no_product_or_raw_types() {
        assert!(valid(&request(), &answer(), "pick"));
        let row =
            |n: usize| json!({"name":format!("column_{n}"),"category":"uuid","nullable":true});
        let mut full = answer();
        full["result"]["columns"] = json!((0..32).map(row).collect::<Vec<_>>());
        assert!(valid(&request(), &full, "pick"));
        full["result"]["columns"]
            .as_array_mut()
            .unwrap()
            .push(row(32));
        assert!(!valid(&request(), &full, "pick"));
        for (key, bad) in [
            ("schema", json!("public")),
            ("schema", json!("gs_test")),
            ("schema", json!("dbe_perf")),
            ("table", json!("db.t")),
            ("table", json!("pg_roles")),
            ("version", json!("hidden")),
            ("columns", json!([])),
            ("columns", json!([row(0), row(0)])),
            ("rows", json!([])),
            ("action", json!("db.postgres.describe")),
            ("operationId", json!("not-a-uuid")),
        ] {
            let mut a = answer();
            a["result"][key] = bad;
            assert!(!valid(&request(), &a, "pick"), "{key}");
        }
        for (key, bad) in [
            ("nullable", json!(null)),
            ("category", json!("int4")),
            ("category", json!("json")),
            ("name", json!("Upper")),
            ("typeOid", json!(23)),
            ("value", json!("hidden")),
            ("attnum", json!(2)),
        ] {
            let mut a = answer();
            a["result"]["columns"][0][key] = bad;
            assert!(!valid(&request(), &a, "pick"), "{key}");
        }
    }

    #[test]
    fn r1076_cli_panwei_opaque_live_status_cannot_replace_the_original_pickup() {
        let get = json!({"action":"session.get","operationId":ID});
        let mut live = answer();
        live["result"] =
            json!({"action":ACTION,"operationId":ID,"state":"ready","expiresAtMs":100});
        assert!(valid(&get, &live, "pick"));
        assert!(!valid(&request(), &live, "pick"));
        assert!(!valid(&get, &answer(), "pick"));
        assert!(!valid(&request(), &answer(), "old"));
        live["result"]["panwei"] = json!({});
        assert!(!valid(&get, &live, "pick"));
    }
}
