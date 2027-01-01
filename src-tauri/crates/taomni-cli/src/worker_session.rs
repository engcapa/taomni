//! The worker can only name an opaque desktop operation. No connection
//! details, credentials or user-defined statements belong in these commands.
use serde_json::{Value, json};
use uuid::Uuid;

mod chat;
mod clickhouse;
mod counters;
mod debug;
mod debug_steps;
mod hash_flags;
mod presto;
mod routing;
mod scores;
mod set_members;
mod sqlserver;
mod ssh_tree;
mod starrocks;
mod trino;
pub(crate) mod web;
mod workspace;
use chat::CHAT;
use receipt_status::status;
pub(super) use routing::supports;
use web::{FOLLOW, SNAPSHOT};
pub(crate) mod directory;
mod foreign_key;
mod hbase_flags;
mod indexes;
mod language;
mod listing;
mod mariadb;
mod object_fields;
mod object_paths;
mod oracle;
mod panwei;
mod public_name;
mod public_names;
mod public_text;
mod receipt_status;
mod relation_stats;
mod release;
use language::{DEFINITION, REFERENCES, RENAME};
mod archive_members;
mod differences;
mod include_graph;
mod selected_list;
mod word_table;
mod workbook;
use workbook::CELLS;
mod notes;
use notes::{NOTE_READ, NOTE_SEARCH};

const OBJECT_LIST: &str = "storage.list_prefix";
const OBJECT_SIZE: &str = "storage.object_size";
const OBJECT_FIELDS: &str = "storage.read_fields";
const OBJECT_VERIFY: &str = "storage.verify_object";
const TUNNEL_HEALTH: &str = "tunnel.read_health";
const REVISION: &str = "terminal.run";
const SSH_TREE: &str = "ssh.verify_tree";
const VERIFY: &str = "sftp.verify_file";
const PUBLIC_TEXT: &str = "sftp.read_public_text";
const RELEASE: &str = "sftp.read_release";
const KEYS: &str = "redis.list_keys";
const BUILD: &str = "workspace.build";
const TEST: &str = "workspace.test";
const PROJECT_TEST: &str = "workspace.test_project";
const PROJECT_BUILD: &str = "workspace.build_project";
const FLAG: &str = "redis.get";
const HBASE: &str = "hbase.get";
const COUNTERS: &str = "redis.get_counters";
const HASH_FLAGS: &str = "redis.get_hash_flags";
const SET_MEMBERS: &str = "redis.check_set_members";
const MYSQL: &str = "db.mysql.describe";
const MYSQL_INDEXES: &str = "db.mysql.indexes";
const PG_INDEXES: &str = "db.postgres.indexes";
const DESCRIBE: &str = "db.postgres.describe";
fn operation(s: &str) -> bool {
    Uuid::parse_str(s).is_ok_and(|id| !id.is_nil() && id.to_string() == s)
}

pub(super) fn parse(
    name: &str,
    args: &[String],
) -> Result<(&'static str, Value), (&'static str, String)> {
    let invalid = || {
        (
            "cli.invalidSessionOperation",
            "invalid session operation or arguments".to_owned(),
        )
    };
    let [prefix, command, flags @ ..] = args else {
        return Err(invalid());
    };
    if prefix != "orchestration" || command != name {
        return Err(invalid());
    }
    if directory::supports(name) {
        return directory::parse(name, flags, args).ok_or_else(invalid);
    }
    let mut seen = std::collections::HashSet::new();
    let mut id = None;
    let mut it = flags.iter();
    while let Some(key) = it.next() {
        if !seen.insert(key.as_str()) {
            return Err(invalid());
        }
        match key.as_str() {
            "--json" | "--lease-stdin" => {}
            "--operation-id" => {
                id = Some(it.next().filter(|s| operation(s)).ok_or_else(invalid)?);
            }
            "--request-id" | "--retry-request" | "--profile-dir" => {
                it.next()
                    .filter(|s| !s.is_empty() && !s.starts_with("--"))
                    .ok_or_else(invalid)?;
            }
            _ => return Err(invalid()),
        }
    }
    if !seen.contains("--lease-stdin") || super::receipt::request_id(args).is_none() {
        return Err(invalid());
    }
    let params = match (name, id) {
        ("browser-follow", Some(id)) => json!({"action":FOLLOW,"operationId":id}),
        ("browser-snapshot", Some(id)) => json!({"action":SNAPSHOT,"operationId":id}),
        ("local-chat-result", Some(id)) => json!({"action":CHAT,"operationId":id}),
        ("session-list", None) => json!({"action":"session.list"}),
        ("session-get", Some(id)) => json!({"action":"session.get","operationId":id}),
        ("session-public-names", Some(id))
            if seen.contains("--json")
                && !seen.contains("--retry-request")
                && public_names::id(id) =>
        {
            json!({"action":"session.get","operationId":id,"view":"publicDevelopmentNames"})
        }
        ("session-public-name", Some(id))
            if seen.contains("--json")
                && !seen.contains("--retry-request")
                && public_name::id(id) =>
        {
            json!({"action":"session.get","operationId":id,"view":"publicDevelopment"})
        }
        ("project-build-result", Some(id)) => json!({"action":PROJECT_BUILD,"operationId":id}),
        ("project-test-result", Some(id)) => json!({"action":PROJECT_TEST,"operationId":id}),
        ("build-result", Some(id)) => json!({"action":BUILD,"operationId":id}),
        ("definition-with-headers-result" | "references-with-headers-result", Some(id))
            if seen.contains("--json")
                && !seen.contains("--retry-request")
                && Uuid::parse_str(id)
                    .is_ok_and(|x| x.get_version_num() == 4 && x.to_string() == id.as_str()) =>
        {
            let action = if name == "definition-with-headers-result" {
                DEFINITION
            } else {
                REFERENCES
            };
            json!({"action":action,"operationId":id,"view":"publicHeaders"})
        }
        ("definition-with-header-result" | "references-with-header-result", Some(id))
            if seen.contains("--json")
                && !seen.contains("--retry-request")
                && Uuid::parse_str(id).is_ok_and(|x| x.get_version_num() == 4) =>
        {
            let action = if name == "definition-with-header-result" {
                DEFINITION
            } else {
                REFERENCES
            };
            json!({"action":action,"operationId":id,"view":"publicHeader"})
        }
        ("debug-step-result", Some(id))
            if seen.contains("--json") && !seen.contains("--retry-request") && debug::id(id) =>
        {
            json!({"action":debug::ACTION,"operationId":id})
        }
        ("debug-steps-result", Some(id))
            if seen.contains("--json") && !seen.contains("--retry-request") && debug::id(id) =>
        {
            json!({"action":debug::ACTION,"operationId":id,"view":debug_steps::VIEW})
        }
        ("definition-result", Some(id)) => json!({"action":DEFINITION,"operationId":id}),
        ("references-result", Some(id)) => json!({"action":REFERENCES,"operationId":id}),
        ("rename-preview", Some(id)) => json!({"action":RENAME,"operationId":id}),
        ("rename-with-headers-preview", Some(id))
            if seen.contains("--json") && !seen.contains("--retry-request") && debug::id(id) =>
        {
            json!({"action":RENAME,"operationId":id,"view":"publicRename"})
        }
        ("test-result", Some(id)) => json!({"action":TEST,"operationId":id}),
        ("tunnel-health", Some(id))
            if seen.contains("--json") && !seen.contains("--retry-request") =>
        {
            json!({"action":TUNNEL_HEALTH,"operationId":id})
        }
        ("ssh-revision", Some(id)) => json!({"action":REVISION,"operationId":id}),
        ("ssh-tree", Some(id)) => json!({"action":SSH_TREE,"operationId":id}),
        ("ssh-subtree", Some(id))
            if seen.contains("--json") && !seen.contains("--retry-request") && debug::id(id) =>
        {
            json!({"action":SSH_TREE,"operationId":id,"view":ssh_tree::SUBTREE})
        }
        ("notes-search", Some(id)) => json!({"action":NOTE_SEARCH,"operationId":id}),
        (
            command
            @ ("directory-names" | "archive-members" | "word-table-cells" | "include-graph"),
            Some(id),
        ) if seen.contains("--json")
            && !seen.contains("--retry-request")
            && differences::id(id) =>
        {
            let action = match command {
                "directory-names" => selected_list::ACTION,
                "archive-members" => archive_members::ACTION,
                "word-table-cells" => word_table::ACTION,
                "include-graph" => include_graph::ACTION,
                _ => return Err(invalid()),
            };
            json!({"action":action,"operationId":id})
        }
        ("workbook-differences", Some(id))
            if seen.contains("--json")
                && !seen.contains("--retry-request")
                && differences::id(id) =>
        {
            json!({"action":differences::ACTION,"operationId":id})
        }
        ("workbook-cells", Some(id)) => json!({"action":CELLS,"operationId":id}),
        ("notes-read", Some(id)) => json!({"action":NOTE_READ,"operationId":id}),
        ("object-list", Some(id)) => json!({"action":OBJECT_LIST,"operationId":id}),
        ("object-size", Some(id)) => json!({"action":OBJECT_SIZE,"operationId":id}),
        ("object-fields", Some(id)) => json!({"action":OBJECT_FIELDS,"operationId":id}),
        ("object-paths", Some(id)) => object_paths::request(id, &seen).ok_or_else(invalid)?,
        ("object-verify", Some(id)) => json!({"action":OBJECT_VERIFY,"operationId":id}),
        ("sftp-read-text", Some(id))
            if seen.contains("--json") && !seen.contains("--retry-request") =>
        {
            json!({"action":PUBLIC_TEXT,"operationId":id})
        }
        ("sftp-read-release", Some(id))
            if seen.contains("--json") && !seen.contains("--retry-request") =>
        {
            json!({"action":RELEASE,"operationId":id})
        }
        ("sftp-verify", Some(id)) => json!({"action":VERIFY,"operationId":id}),
        ("redis-list-keys", Some(id)) => json!({"action":KEYS,"operationId":id}),
        (cmd @ ("redis-set-members" | "redis-hash-flags" | "redis-public-scores"), Some(id)) => {
            scores::reviewed_request(cmd, id, &seen).ok_or_else(invalid)?
        }
        ("redis-counters", Some(id)) => json!({"action":COUNTERS,"operationId":id}),
        ("hbase-flag", Some(id)) => json!({"action":HBASE,"operationId":id}),
        ("redis-flag", Some(id)) => json!({"action":FLAG,"operationId":id}),
        ("mysql-describe", Some(id)) => json!({"action":MYSQL,"operationId":id}),
        ("mariadb-describe", Some(id)) => mariadb::request(id, &seen).ok_or_else(invalid)?,
        ("panweidb-describe", Some(id)) => panwei::request(id, &seen).ok_or_else(invalid)?,
        ("clickhouse-describe", Some(id)) => clickhouse::request(id, &seen).ok_or_else(invalid)?,
        ("starrocks-describe", Some(id)) => starrocks::request(id, &seen).ok_or_else(invalid)?,
        ("trino-describe", Some(id)) => trino::request(id, &seen).ok_or_else(invalid)?,
        ("presto-describe", Some(id)) => presto::request(id, &seen).ok_or_else(invalid)?,
        ("sqlserver-describe", Some(id)) => sqlserver::request(id, &seen).ok_or_else(invalid)?,
        ("oracle-describe", Some(id)) => oracle::request(id, &seen).ok_or_else(invalid)?,
        ("hbase-flags", Some(id)) => hbase_flags::request(id, &seen).ok_or_else(invalid)?,
        ("mysql-indexes", Some(id)) => json!({"action":MYSQL_INDEXES,"operationId":id}),
        ("postgres-indexes", Some(id)) => json!({"action":PG_INDEXES,"operationId":id}),
        ("postgres-stats", Some(id)) => relation_stats::request(id, &seen).ok_or_else(invalid)?,
        ("postgres-foreign-key", Some(id))
            if seen.contains("--json")
                && !seen.contains("--retry-request")
                && foreign_key::id(id) =>
        {
            json!({"action":foreign_key::ACTION,"operationId":id})
        }
        ("postgres-describe", Some(id)) => json!({"action":DESCRIBE,"operationId":id}),
        _ => return Err(invalid()),
    };
    Ok(("domain.execute", params))
}

pub(super) fn expected(params: &Value) -> Option<Value> {
    matches!(
        params["action"].as_str(),
        Some(
            "session.list"
                | "session.get"
                | DESCRIBE
                | PG_INDEXES
                | foreign_key::ACTION
                | relation_stats::ACTION
                | MYSQL_INDEXES
                | mariadb::ACTION
                | panwei::ACTION
                | clickhouse::ACTION
                | starrocks::ACTION
                | trino::ACTION
                | presto::ACTION
                | sqlserver::ACTION
                | oracle::ACTION
                | hbase_flags::ACTION
                | MYSQL
                | KEYS
                | FLAG
                | COUNTERS
                | HASH_FLAGS
                | SET_MEMBERS
                | scores::ACTION
                | HBASE
                | BUILD
                | TEST
                | PROJECT_BUILD
                | PROJECT_TEST
                | debug::ACTION
                | DEFINITION
                | REFERENCES
                | RENAME
                | REVISION
                | SSH_TREE
                | TUNNEL_HEALTH
                | VERIFY
                | RELEASE
                | PUBLIC_TEXT
                | OBJECT_SIZE
                | OBJECT_VERIFY
                | OBJECT_FIELDS
                | object_paths::ACTION
                | CELLS
                | differences::ACTION
                | word_table::ACTION
                | archive_members::ACTION
                | selected_list::ACTION
                | include_graph::ACTION
                | NOTE_READ
                | NOTE_SEARCH
                | CHAT
                | FOLLOW
                | SNAPSHOT
                | OBJECT_LIST
        )
    )
    .then(|| params.clone())
}

fn identifier(value: &Value) -> bool {
    value.as_str().is_some_and(|s| {
        (1..=63).contains(&s.len())
            && s.as_bytes()[0].is_ascii_lowercase()
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    })
}
fn key(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| s.len() <= 128 && s.split(':').all(|piece| identifier(&json!(piece))))
}
fn size(value: &Value, n: usize) -> bool {
    value.as_object().is_some_and(|fields| fields.len() == n)
}
pub(super) fn valid(expected: &Value, response: &Value, request_id: &str) -> bool {
    if !size(response, 4)
        || response["ok"] != true
        || response["requestId"] != request_id
        || !response["seq"]
            .as_str()
            .is_some_and(|v| v.parse::<u64>().is_ok())
    {
        return false;
    }
    let body = &response["result"];
    if expected["view"] == directory::VIEW {
        return directory::valid(expected, body);
    }
    match expected["action"].as_str() {
        Some("session.list") if size(expected, 1) => {
            size(body, 1)
                && body["items"]
                    .as_array()
                    .is_some_and(|v| v.len() <= 1 && v.iter().all(status))
        }
        Some("session.get") if expected["view"] == "publicDevelopmentNames" => {
            public_names::valid(expected, body)
        }
        Some("session.get") if expected.get("view").is_some() => public_name::valid(expected, body),
        Some("session.get") => status(body) && expected["operationId"] == body["operationId"],
        Some(CHAT) => chat::valid(expected, body),
        Some(SNAPSHOT | FOLLOW) => web::valid(expected, body),
        Some(CELLS) => workbook::valid(expected, body),
        Some(differences::ACTION) => differences::valid(expected, body),
        Some(word_table::ACTION) => word_table::valid(expected, body),
        Some(archive_members::ACTION) => archive_members::valid(expected, body),
        Some(selected_list::ACTION) => selected_list::valid(expected, body),
        Some(include_graph::ACTION) => include_graph::valid(expected, body),
        Some(NOTE_READ | NOTE_SEARCH) => notes::valid(expected, body),
        Some(debug::ACTION) if expected.get("view").is_some() => debug_steps::valid(expected, body),
        Some(debug::ACTION) => debug::valid(expected, body),
        Some(DEFINITION | REFERENCES | RENAME) => language::valid(expected, body),
        Some(RELEASE) => release::valid(expected, body),
        Some(PUBLIC_TEXT) => public_text::valid(expected, body),
        Some(OBJECT_FIELDS) => object_fields::valid(expected, body),
        Some(object_paths::ACTION) => object_paths::valid(expected, body),
        Some(OBJECT_LIST) => listing::valid(expected, body),
        Some(OBJECT_SIZE) => {
            size(body, 3)
                && body["action"] == OBJECT_SIZE
                && body["operationId"] == expected["operationId"]
                && body["operationId"].as_str().is_some_and(operation)
                && body["bytes"]
                    .as_u64()
                    .is_some_and(|v| v <= 5 * 1024 * 1024 * 1024 * 1024u64)
        }
        Some(TUNNEL_HEALTH) => {
            size(expected, 2)
                && size(body, 3)
                && body["action"] == TUNNEL_HEALTH
                && body["operationId"] == expected["operationId"]
                && body["operationId"].as_str().is_some_and(operation)
                && body["ready"].is_boolean()
        }
        Some(SSH_TREE) => ssh_tree::valid_result(expected, body),
        Some(REVISION | VERIFY | OBJECT_VERIFY) => {
            let exec = expected["action"] == REVISION;
            size(body, if exec { 4 } else { 3 })
                && body["action"] == expected["action"]
                && body["operationId"] == expected["operationId"]
                && body["operationId"].as_str().is_some_and(operation)
                && body["matches"].is_boolean()
                && (!exec || body["exitCode"].as_u64() == Some(0))
        }
        Some(BUILD | TEST | PROJECT_BUILD | PROJECT_TEST) => workspace::valid(expected, body),
        Some(KEYS) => {
            let mut unique = std::collections::HashSet::new();
            size(body, 3)
                && body["action"] == KEYS
                && body["operationId"] == expected["operationId"]
                && body["keys"].as_array().is_some_and(|list| {
                    list.len() <= 16 && list.iter().all(|k| key(k) && unique.insert(k.as_str()))
                })
        }
        Some(COUNTERS) => counters::valid(expected, body),
        Some(HASH_FLAGS) => hash_flags::valid(expected, body),
        Some(SET_MEMBERS) => set_members::valid(expected, body),
        Some(scores::ACTION) => scores::valid(expected, body),
        Some(HBASE) => {
            size(body, 3)
                && body["action"] == HBASE
                && body["operationId"] == expected["operationId"]
                && body["operationId"].as_str().is_some_and(operation)
                && body["value"].is_boolean()
        }
        Some(FLAG) => {
            size(body, 4)
                && body["action"] == FLAG
                && body["operationId"] == expected["operationId"]
                && key(&body["key"])
                && body["value"].is_boolean()
        }
        Some(foreign_key::ACTION) => foreign_key::valid(expected, body),
        Some(relation_stats::ACTION) => relation_stats::valid(expected, body),
        Some(mariadb::ACTION) => mariadb::valid(expected, body),
        Some(panwei::ACTION) => panwei::valid(expected, body),
        Some(clickhouse::ACTION) => clickhouse::valid(expected, body),
        Some(starrocks::ACTION) => starrocks::valid(expected, body),
        Some(trino::ACTION) => trino::valid(expected, body),
        Some(presto::ACTION) => presto::valid(expected, body),
        Some(sqlserver::ACTION) => sqlserver::valid(expected, body),
        Some(oracle::ACTION) => oracle::valid(expected, body),
        Some(hbase_flags::ACTION) => hbase_flags::valid(expected, body),
        Some(PG_INDEXES | MYSQL_INDEXES) => indexes::valid(expected, body),
        Some(DESCRIBE | MYSQL) => {
            let mut names = std::collections::HashSet::new();
            size(body, 5)
                && body["action"] == expected["action"]
                && expected["operationId"] == body["operationId"]
                && identifier(&body["schema"])
                && identifier(&body["table"])
                && body["columns"].as_array().is_some_and(|columns| {
                    (1..=128).contains(&columns.len())
                        && columns.iter().all(|c| {
                            size(c, 3)
                                && identifier(&c["name"])
                                && names.insert(c["name"].as_str())
                                && c["nullable"].is_boolean()
                                && matches!(
                                    c["category"].as_str(),
                                    Some(
                                        "boolean"
                                            | "integer"
                                            | "number"
                                            | "text"
                                            | "temporal"
                                            | "uuid"
                                            | "json"
                                            | "binary"
                                    )
                                )
                        })
                })
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "9e641041-6e2b-4bf8-9209-ec5c43f3f835";
    fn command(s: &str) -> Result<(&'static str, Value), (&'static str, String)> {
        let args: Vec<String> = format!("orchestration {s}")
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        crate::parse_subcommand(&args[1], &args)
    }

    #[test]
    fn r130_cli_session_requires_only_opaque_id_and_private_lease() {
        assert_eq!(
            command("session-list --lease-stdin --json").unwrap(),
            ("domain.execute", json!({"action":"session.list"}))
        );
        for (name, key) in [
            ("session-get", "session.get"),
            ("ssh-revision", REVISION),
            ("ssh-tree", SSH_TREE),
            ("sftp-verify", VERIFY),
            ("object-list", OBJECT_LIST),
            ("object-size", OBJECT_SIZE),
            ("object-verify", OBJECT_VERIFY),
            ("postgres-describe", DESCRIBE),
            ("postgres-indexes", PG_INDEXES),
            ("mysql-indexes", MYSQL_INDEXES),
            ("mysql-describe", MYSQL),
            ("redis-flag", FLAG),
            ("hbase-flag", HBASE),
            ("redis-counters", COUNTERS),
            ("build-result", BUILD),
            ("project-build-result", PROJECT_BUILD),
            ("project-test-result", PROJECT_TEST),
            ("test-result", TEST),
            ("definition-result", DEFINITION),
            ("references-result", REFERENCES),
            ("rename-preview", RENAME),
            ("redis-list-keys", KEYS),
        ] {
            let cmd = format!("{name} --lease-stdin --operation-id {ID}");
            assert_eq!(
                command(&cmd).unwrap(),
                ("domain.execute", json!({"action":key,"operationId":ID}))
            );
            for flag in [
                "--host remote",
                "--database x",
                "--sql SELECT",
                "--operation-id",
                "--lease-stdin",
                "--lease-token test",
                "--retry-request x --request-id y",
            ] {
                assert!(command(&format!("{cmd} {flag}")).is_err(), "{flag}");
            }
        }
        for bad in [
            "session-get --operation-id invalid --lease-stdin",
            "session-list",
            "session-get --lease-stdin",
            "session-list --lease-stdin --operation-id id",
        ] {
            assert!(command(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn r198_object_commands_accept_only_an_approved_receipt_and_exact_projection() {
        for (name, action) in [
            ("object-size", OBJECT_SIZE),
            ("object-verify", OBJECT_VERIFY),
        ] {
            let args = format!("{name} --operation-id {ID} --lease-stdin --json");
            let params = command(&args).unwrap().1;
            assert_eq!(expected(&params), Some(params.clone()));
            for flag in [
                "--bucket pub",
                "--key name",
                "--endpoint https://localhost",
                "--profile default",
                "--sha256 00",
                "--url value",
                "--secret token",
            ] {
                assert!(command(&format!("{args} {flag}")).is_err());
            }
            let mut result = json!({"action":action,"operationId":ID});
            if action == OBJECT_SIZE {
                result["bytes"] = json!(0);
            } else {
                result["matches"] = json!(false);
            }
            let good = json!({"ok":true,"requestId":"req","seq":"4","result":result});
            assert!(valid(&params, &good, "req"));
            for (key, value) in [
                ("url", json!("https://localhost")),
                ("matches", json!("yes")),
                ("bytes", json!(9_000_000_000_000u64)),
                ("bytes", json!(-1)),
                ("operationId", json!("other")),
                ("action", json!(VERIFY)),
                ("key", json!("obj")),
            ] {
                let mut bad = good.clone();
                bad["result"][key] = value;
                assert!(!valid(&params, &bad, "req"));
            }
        }
    }

    #[test]
    fn r861_only_the_approved_tunnel_flag_can_be_claimed_once_without_any_network_arguments() {
        let args = format!("tunnel-health --operation-id {ID} --lease-stdin --json");
        let (method, params) = command(&args).unwrap();
        assert_eq!(method, "domain.execute");
        assert_eq!(params, json!({"operationId":ID,"action":TUNNEL_HEALTH}));
        assert_eq!(expected(&params), Some(params.clone()));
        for extra in [
            "--host localhost",
            "--port 48117",
            "--bind 0.0.0.0",
            "--path /other",
            "--retry-request previous",
            "--operation-id other",
            "--ttl 30",
            "--auth dummy",
        ] {
            assert!(command(&format!("{args} {extra}")).is_err());
        }
        for missing in ["--lease-stdin", "--json", "--operation-id"] {
            assert!(command(&args.replace(missing, "")).is_err());
        }
        for ready in [false, true] {
            let good = json!({"ok":true,"requestId":"request","seq":"51","result":{
                "operationId":ID,"action":TUNNEL_HEALTH,"ready":ready}});
            assert!(valid(&params, &good, "request"));
            assert!(!valid(&params, &good, "other"));
            for (field, value) in [
                ("operationId", json!("wrong")),
                ("action", json!(REVISION)),
                ("ready", json!("true")),
                ("port", json!(48117)),
                ("header", json!("value")),
            ] {
                let mut altered = good.clone();
                altered["result"][field] = value;
                assert!(!valid(&params, &altered, "request"));
            }
        }
    }

    #[test]
    fn r178_remote_session_cli_cannot_set_a_host_path_or_command_and_rejects_foreign_receipts() {
        for (name, action) in [("ssh-revision", REVISION), ("sftp-verify", VERIFY)] {
            let args = format!("{name} --operation-id {ID} --lease-stdin --json");
            let params = command(&args).unwrap().1;
            assert_eq!(expected(&params), Some(params.clone()));
            for flag in [
                "--command echo",
                "--host localhost",
                "--path path",
                "--fingerprint value",
                "--password example",
            ] {
                assert!(command(&format!("{args} {flag}")).is_err());
            }
            let mut body = json!({"operationId":ID,"action":action,"matches":false});
            if action == REVISION {
                body["exitCode"] = json!(0);
            }
            let good = json!({"ok":true,"requestId":"req","seq":"4","result":body});
            assert!(valid(&params, &good, "req"));
            for (key, wrong) in [
                (
                    "action",
                    json!(if action == VERIFY { REVISION } else { VERIFY }),
                ),
                ("operationId", json!("other")),
                ("payload", json!("example")),
                ("exitCode", json!(1)),
                ("matches", json!("true")),
            ] {
                let mut altered = good.clone();
                altered["result"][key] = wrong;
                assert!(!valid(&params, &altered, "req"));
            }
        }
    }

    #[test]
    fn r541_hbase_accepts_a_single_boolean_and_no_caller_supplied_cell_or_server() {
        let cmd = format!("hbase-flag --operation-id {ID} --lease-stdin --json");
        let (request, expected) = command(&cmd).unwrap();
        assert_eq!(request, "domain.execute");
        assert_eq!(expected, json!({"action":HBASE,"operationId":ID}));
        for field in [
            "row",
            "table",
            "family",
            "qualifier",
            "column",
            "command",
            "url",
            "password",
        ] {
            assert!(command(&format!("{cmd} --{field} other")).is_err());
        }
        let response = json!({"requestId":"id","ok":true,"seq":"1","result":{
            "operationId":ID,"action":"hbase.get","value":false}});
        assert!(valid(&expected, &response, "id"));
        for (key, field) in [
            ("action", json!(FLAG)),
            ("value", json!("true")),
            ("operationId", json!("other")),
            ("table", json!("rollout")),
            ("row", json!("private")),
            ("data", json!(true)),
        ] {
            let mut forged = response.clone();
            forged["result"][key] = field;
            assert!(!valid(&expected, &forged, "id"));
        }
    }

    #[test]
    fn r136_redis_cli_never_accepts_a_key_selector_or_arbitrary_result() {
        let key = "qa_flags:review";
        for name in ["redis-flag", "redis-list-keys", "redis-counters"] {
            assert!(
                command(&format!(
                    "{name} --lease-stdin --operation-id {ID} --key {key}"
                ))
                .is_err()
            );
        }
        let flag = json!({"action":FLAG,"operationId":ID});
        let keys = json!({"action":KEYS,"operationId":ID});
        let mut result = json!({"ok":true,"seq":"1","requestId":"x","result":{"action":FLAG,"operationId":ID,"key":key,"value":false}});
        assert!(valid(&flag, &result, "x"));
        assert!(!valid(&keys, &result, "x"));
        result["result"]["value"] = json!("false");
        assert!(!valid(&flag, &result, "x"));
        result["result"] = json!({"action":KEYS,"operationId":ID,"keys":[key]});
        assert!(valid(&keys, &result, "x"));
        for bad in [
            json!([key, key]),
            json!(["a*"]),
            json!(["x::y"]),
            json!([1]),
            json!(["x\n"]),
        ] {
            result["result"]["keys"] = bad;
            assert!(!valid(&keys, &result, "x"));
        }
    }

    #[test]
    fn r133_mysql_cli_binds_the_protocol_before_displaying_results() {
        let request = json!({"action":MYSQL,"operationId":ID});
        let mut reply = json!({"ok":true,"seq":"1","requestId":"x","result":{"action":MYSQL,"operationId":ID,
            "schema":"geometry","table":"shapes","columns":[{"name":"shape_id","category":"integer","nullable":false}]}});
        assert!(valid(&request, &reply, "x"));
        reply["result"]["action"] = json!(DESCRIBE);
        assert!(!valid(&request, &reply, "x"));
        reply["result"]["action"] = json!(MYSQL);
        reply["result"]["accountHost"] = json!("unexpected");
        assert!(!valid(&request, &reply, "x"));
        assert!(command("mysql-describe --lease-stdin --server-uuid example").is_err());
    }

    #[test]
    fn r130_cli_refuses_substitution_or_extra_fields_on_private_receipts() {
        let request = json!({"action":DESCRIBE,"operationId":ID});
        let col = json!({"name":"field","category":"text","nullable":true});
        let mut response = json!({"requestId":"r","seq":"7","ok":true,"result":{"operationId":ID,"action":DESCRIBE,
            "schema":"public","table":"shape","columns":[col]}});
        assert!(valid(&request, &response, "r"));
        assert!(!valid(&request, &response, "other"));
        response["result"]["columns"] = json!([col, col]);
        assert!(!valid(&request, &response, "r"));
        response["result"]["columns"] = json!([col]);
        response["result"]["host"] = json!("example");
        assert!(!valid(&request, &response, "r"));
        let state = json!({"state":"ready","action":DESCRIBE,"operationId":ID,"expiresAtMs":12});
        response["result"] = state.clone();
        assert!(valid(
            &json!({"action":"session.get","operationId":ID}),
            &response,
            "r"
        ));
        response["result"] = json!({"items":[state]});
        assert!(valid(&json!({"action":"session.list"}), &response, "r"));
        response["result"]["items"][0]["url"] = json!("bad");
        assert!(!valid(&json!({"action":"session.list"}), &response, "r"));
    }
}
