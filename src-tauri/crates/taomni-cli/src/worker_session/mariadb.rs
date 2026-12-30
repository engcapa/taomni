//! The companion can name an operation. The server and the approved
//! projection stay bound to the original dispatch and are never CLI flags.
use super::{Value, foreign_key::id, identifier, json, size};
use std::collections::HashSet;

pub(super) const ACTION: &str = "db.mariadb.describe";

pub(super) fn request(operation: &str, flags: &HashSet<&str>) -> Option<Value> {
    (flags.contains("--json") && !flags.contains("--retry-request") && id(operation))
        .then(|| json!({"action":ACTION,"operationId":operation}))
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    let mut names = HashSet::new();
    size(expected, 2)
        && expected["action"] == ACTION
        && size(body, 5)
        && body["action"] == ACTION
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(id)
        && identifier(&body["schema"])
        && body["schema"].as_str().is_some_and(|schema| {
            !schema.starts_with("pg_")
                && !matches!(
                    schema,
                    "mysql" | "information_schema" | "performance_schema" | "sys"
                )
        })
        && identifier(&body["table"])
        && body["columns"].as_array().is_some_and(|columns| {
            (1..=32).contains(&columns.len())
                && columns.iter().all(|c| {
                    size(c, 3)
                        && identifier(&c["name"])
                        && names.insert(c["name"].as_str())
                        && c["nullable"].is_boolean()
                        && matches!(
                            c["category"].as_str(),
                            Some("integer" | "text" | "binary" | "number" | "temporal")
                        )
                })
        })
}

#[cfg(test)]
mod tests {
    use super::{ACTION, Value, json};
    use crate::worker_session::{expected, supports, valid};
    const ID: &str = "416a337e-4cd6-4002-9bda-ac1b1720e2bd";
    const COMMAND: &str = "mariadb-describe";

    fn parse(command: &str, suffix: &str) -> Option<Value> {
        let args = format!("orchestration {command} {suffix}")
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (kind, params) = crate::parse_subcommand(command, &args).ok()?;
        assert_eq!(kind, "domain.execute");
        Some(params)
    }
    fn claim() -> Value {
        json!({"operationId":ID,"action":ACTION})
    }
    fn answer() -> Value {
        json!({"ok":true,"requestId":"now","seq":"17","result":{
            "action":ACTION,"operationId":ID,"schema":"geometry","table":"shapes",
            "columns":[{"name":"name","category":"text","nullable":true},
                {"name":"shape_id","category":"integer","nullable":false}]
        }})
    }
    #[test]
    fn r1066_cli_mariadb_requires_one_opaque_operation_and_its_own_action() {
        let flags = format!("--lease-stdin --operation-id {ID} --json");
        assert!(supports(COMMAND));
        assert_eq!(parse(COMMAND, &flags), Some(claim()));
        assert_eq!(expected(&claim()), Some(claim()));
        for other in [
            "mysql-describe",
            "mysql-indexes",
            "postgres-describe",
            "postgres-stats",
        ] {
            let request = parse(other, &flags).unwrap();
            assert_ne!(request, claim());
            assert!(!valid(&request, &answer(), "now"));
        }
        for extra in [
            "--column secret",
            "--database other",
            "--server-id 2",
            "--host localhost",
            "--operation-id count",
            "--json",
            "--lease-stdin",
            "--sql select",
            "--retry-request revoked",
            "--role maria",
            "--password private",
            "--query-id 12",
            "--schema db",
            "--table other",
        ] {
            assert!(
                parse(COMMAND, &format!("{flags} {extra}")).is_none(),
                "{extra}"
            );
        }
        for missing in ["--lease-stdin", "--operation-id", "--json", ID] {
            assert!(parse(COMMAND, &flags.replace(missing, "")).is_none());
        }
        for bad in [
            ID.to_uppercase(),
            ID.replace("-4002", "-1002"),
            ID.replace("-9bda", "-1bda"),
        ] {
            assert!(parse(COMMAND, &flags.replace(ID, &bad)).is_none());
        }
    }
    #[test]
    fn r1066_cli_mariadb_only_displays_bounded_nonempty_unique_column_metadata() {
        assert!(valid(&claim(), &answer(), "now"));
        let mut a = answer();
        let row =
            |i: usize| json!({"name":format!("field_{i}"),"category":"text","nullable":false});
        a["result"]["columns"] = json!((0..32).map(row).collect::<Vec<_>>());
        assert!(valid(&claim(), &a, "now"));
        a["result"]["columns"].as_array_mut().unwrap().push(row(32));
        assert!(!valid(&claim(), &a, "now"));
        for (field, value) in [
            ("schema", json!("mysql")),
            ("schema", json!("information_schema")),
            ("schema", json!("sys")),
            ("schema", json!("performance_schema")),
            ("table", json!("db.shapes")),
            ("columns", json!([])),
            ("columns", json!([row(0), row(0)])),
            ("action", json!("db.mysql.describe")),
            ("operationId", json!("wrong")),
            ("serverUid", json!("other")),
            ("rows", json!([])),
            ("token", json!("forbidden")),
        ] {
            let mut invalid = answer();
            invalid["result"][field] = value;
            assert!(!valid(&claim(), &invalid, "now"), "{field}");
        }
    }
    #[test]
    fn r1066_cli_mariadb_drops_unexpected_fields_and_separates_live_status_from_release() {
        for (field, value) in [
            ("nullable", json!(1)),
            ("name", json!("A")),
            ("category", json!("json")),
            ("category", json!("uuid")),
            ("value", json!(null)),
            ("comment", json!("hidden")),
        ] {
            let mut a = answer();
            a["result"]["columns"][0][field] = value;
            assert!(!valid(&claim(), &a, "now"));
        }
        let get = json!({"action":"session.get","operationId":ID});
        assert!(!valid(&get, &answer(), "now"));
        let mut status = answer();
        status["result"] =
            json!({"operationId":ID,"action":ACTION,"state":"ready","expiresAtMs":120});
        assert!(valid(&get, &status, "now"));
        assert!(!valid(&claim(), &status, "now"));
        assert!(!valid(&claim(), &answer(), "old"));
        status["result"]["columns"] = json!([]);
        assert!(!valid(&get, &status, "now"));
    }
}
