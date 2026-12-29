//! The worker can only name an opaque desktop operation. No connection
//! details, credentials or user-defined statements belong in these commands.
use serde_json::{Value, json};
use uuid::Uuid;

mod chat;
pub(crate) mod web;
use chat::CHAT;
use web::{FOLLOW, SNAPSHOT};
mod language;
mod listing;
use language::{DEFINITION, REFERENCES, RENAME};
mod notes;
use notes::{NOTE_READ, NOTE_SEARCH};

const OBJECT_LIST: &str = "storage.list_prefix";
const OBJECT_SIZE: &str = "storage.object_size";
const OBJECT_VERIFY: &str = "storage.verify_object";
const REVISION: &str = "terminal.run";
const VERIFY: &str = "sftp.verify_file";
const KEYS: &str = "redis.list_keys";
const BUILD: &str = "workspace.build";
const TEST: &str = "workspace.test";
const FLAG: &str = "redis.get";
const MYSQL: &str = "db.mysql.describe";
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
        ("build-result", Some(id)) => json!({"action":BUILD,"operationId":id}),
        ("definition-result", Some(id)) => json!({"action":DEFINITION,"operationId":id}),
        ("references-result", Some(id)) => json!({"action":REFERENCES,"operationId":id}),
        ("rename-preview", Some(id)) => json!({"action":RENAME,"operationId":id}),
        ("test-result", Some(id)) => json!({"action":TEST,"operationId":id}),
        ("ssh-revision", Some(id)) => json!({"action":REVISION,"operationId":id}),
        ("notes-search", Some(id)) => json!({"action":NOTE_SEARCH,"operationId":id}),
        ("notes-read", Some(id)) => json!({"action":NOTE_READ,"operationId":id}),
        ("object-list", Some(id)) => json!({"action":OBJECT_LIST,"operationId":id}),
        ("object-size", Some(id)) => json!({"action":OBJECT_SIZE,"operationId":id}),
        ("object-verify", Some(id)) => json!({"action":OBJECT_VERIFY,"operationId":id}),
        ("sftp-verify", Some(id)) => json!({"action":VERIFY,"operationId":id}),
        ("redis-list-keys", Some(id)) => json!({"action":KEYS,"operationId":id}),
        ("redis-flag", Some(id)) => json!({"action":FLAG,"operationId":id}),
        ("mysql-describe", Some(id)) => json!({"action":MYSQL,"operationId":id}),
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
                | MYSQL
                | KEYS
                | FLAG
                | BUILD
                | TEST
                | DEFINITION
                | REFERENCES
                | RENAME
                | REVISION
                | VERIFY
                | OBJECT_SIZE
                | OBJECT_VERIFY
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
fn status(item: &Value) -> bool {
    size(item, 4)
        && item["operationId"].as_str().is_some_and(operation)
        && matches!(
            item["action"].as_str(),
            Some(
                DESCRIBE
                    | MYSQL
                    | KEYS
                    | FLAG
                    | BUILD
                    | TEST
                    | DEFINITION
                    | REFERENCES
                    | RENAME
                    | REVISION
                    | VERIFY
                    | OBJECT_SIZE
                    | OBJECT_VERIFY
                    | NOTE_READ
                    | NOTE_SEARCH
                    | CHAT
                    | FOLLOW
                    | SNAPSHOT
                    | OBJECT_LIST
            )
        )
        && matches!(item["state"].as_str(), Some("reading" | "ready"))
        && item["expiresAtMs"]
            .as_u64()
            .is_some_and(|t| t > 0 && t <= 9_007_199_254_740_991)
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
    match expected["action"].as_str() {
        Some("session.list") => {
            size(body, 1)
                && body["items"]
                    .as_array()
                    .is_some_and(|v| v.len() <= 1 && v.iter().all(status))
        }
        Some("session.get") => status(body) && expected["operationId"] == body["operationId"],
        Some(CHAT) => chat::valid(expected, body),
        Some(SNAPSHOT | FOLLOW) => web::valid(expected, body),
        Some(NOTE_READ | NOTE_SEARCH) => notes::valid(expected, body),
        Some(DEFINITION | REFERENCES | RENAME) => language::valid(expected, body),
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
        Some(REVISION | VERIFY | OBJECT_VERIFY) => {
            let exec = expected["action"] == REVISION;
            size(body, if exec { 4 } else { 3 })
                && body["action"] == expected["action"]
                && body["operationId"] == expected["operationId"]
                && body["operationId"].as_str().is_some_and(operation)
                && body["matches"].is_boolean()
                && (!exec || body["exitCode"].as_u64() == Some(0))
        }
        Some(BUILD | TEST) => {
            size(body, 4)
                && body["action"] == expected["action"]
                && body["operationId"] == expected["operationId"]
                && body["exitCode"].as_u64().is_some_and(|code| code <= 255)
                && matches!(
                    (body["action"].as_str(), body["recipe"].as_str()),
                    (
                        Some(BUILD),
                        Some("python-bytecode" | "rust-metadata" | "c-object" | "cpp-object")
                    ) | (Some(TEST), Some("python-tests" | "node-tests"))
                )
        }
        Some(KEYS) => {
            let mut unique = std::collections::HashSet::new();
            size(body, 3)
                && body["action"] == KEYS
                && body["operationId"] == expected["operationId"]
                && body["keys"].as_array().is_some_and(|list| {
                    list.len() <= 16 && list.iter().all(|k| key(k) && unique.insert(k.as_str()))
                })
        }
        Some(FLAG) => {
            size(body, 4)
                && body["action"] == FLAG
                && body["operationId"] == expected["operationId"]
                && key(&body["key"])
                && body["value"].is_boolean()
        }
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
            ("sftp-verify", VERIFY),
            ("object-list", OBJECT_LIST),
            ("object-size", OBJECT_SIZE),
            ("object-verify", OBJECT_VERIFY),
            ("postgres-describe", DESCRIBE),
            ("mysql-describe", MYSQL),
            ("redis-flag", FLAG),
            ("build-result", BUILD),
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
    fn r141_workspace_cli_cannot_launch_code_or_replace_a_build_with_a_test_report() {
        assert!(
            command(&format!(
                "test-result --operation-id {ID} --lease-stdin --command test"
            ))
            .is_err()
        );
        assert!(
            command(&format!(
                "build-result --operation-id {ID} --lease-stdin --path x"
            ))
            .is_err()
        );
        let test = json!({"action":TEST,"operationId":ID});
        let mut result = json!({"ok":true,"seq":"8","requestId":"r","result":{
            "action":TEST,"operationId":ID,"recipe":"python-tests","exitCode":0}});
        assert!(valid(&test, &result, "r"));
        for bad in [json!(-1), json!(256), json!("0"), json!(true)] {
            result["result"]["exitCode"] = bad;
            assert!(!valid(&test, &result, "r"));
        }
        result["result"]["exitCode"] = json!(1);
        result["result"]["recipe"] = json!("c-object");
        assert!(!valid(&test, &result, "r"));
        result["result"]["action"] = json!(BUILD);
        assert!(!valid(&test, &result, "r"));
        let build = json!({"action":BUILD,"operationId":ID});
        assert!(valid(&build, &result, "r"));
        result["result"]["stdout"] = json!("untrusted");
        assert!(!valid(&build, &result, "r"));
    }

    #[test]
    fn r136_redis_cli_never_accepts_a_key_selector_or_arbitrary_result() {
        let key = "qa_flags:review";
        for name in ["redis-flag", "redis-list-keys"] {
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
