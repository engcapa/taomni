//! A separate consumption request. Status calls never yield a name and
//! this command accepts no actual library ID, address or session handle.
use super::{Value, size};
pub(super) const ACTION: &str = "session.read_public_profile";
pub(super) fn id(value: &str) -> bool {
    uuid::Uuid::parse_str(value)
        .is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == value)
}

pub(super) fn name(raw: &str) -> bool {
    let Some(text) = raw.strip_prefix("Dev · ") else {
        return false;
    };
    let lower = text.to_ascii_lowercase();
    !text.is_empty()
        && text.len() <= 96
        && text.chars().count() <= 40
        && text == text.trim()
        && !text.contains("  ")
        && !text.contains("AIza")
        && ![
            "github_pat_",
            "ghp_",
            "sk-ant-",
            "sk-proj-",
            "xoxb-",
            "lease-",
            "bearer eyj",
        ]
        .iter()
        .any(|part| lower.contains(*part))
        && text.chars().any(char::is_alphanumeric)
        && text.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '\u{4e00}'..='\u{9fff}')
        })
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    let item = &body["profile"];
    size(expected, 3)
        && expected["action"] == "session.get"
        && expected["view"] == "publicDevelopment"
        && size(body, 3)
        && body["action"] == ACTION
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(id)
        && size(item, 4)
        && item["name"].as_str().is_some_and(name)
        && item["protocol"] == "Browser"
        && item["developmentOnly"] == true
        && item["hasCredentials"] == false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker_session::{expected, supports, valid as validate};
    use serde_json::json;
    const ID: &str = "c9cc3551-8c65-45d7-9562-68918d9d92b3";
    fn parse(flags: &str) -> Option<Value> {
        let args: Vec<_> = format!("orchestration session-public-name {flags}")
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let (cmd, data) = crate::parse_subcommand(&args[1], &args).ok()?;
        assert_eq!(cmd, "domain.execute");
        Some(data)
    }
    fn claim() -> Value {
        json!({"action":"session.get","operationId":ID,"view":"publicDevelopment"})
    }
    fn response() -> Value {
        json!({"ok":true,"requestId":"one","seq":"8","result":{"operationId":ID,"action":ACTION,
            "profile":{"name":"Dev · Atlas 构建","protocol":"Browser","developmentOnly":true,"hasCredentials":false}}})
    }
    #[test]
    fn r766_public_name_cli_only_claims_the_explicit_view_under_a_current_worker_lease() {
        assert!(supports("session-public-name"));
        let base = format!("--lease-stdin --operation-id {ID} --json");
        let data = parse(&base).unwrap();
        assert_eq!(data, claim());
        assert_eq!(expected(&data), Some(data.clone()));
        for extra in [
            "--session-id example",
            "--port 3000",
            "--name sample",
            "--address http://localhost",
            "--target 1",
            "--retry-request old",
            "--operation-id extra",
            "--json",
            "--lease-stdin",
            "--view all",
        ] {
            assert!(parse(&format!("{base} {extra}")).is_none(), "{extra}");
        }
        for invalid in [
            base.replace("--json", ""),
            base.replace("--lease-stdin", ""),
            base.replace(ID, &ID.to_uppercase()),
            base.replace(ID, "c9cc3551-8c65-15d7-9562-68918d9d92b3"),
            "--lease-stdin --json".to_string(),
        ] {
            assert!(parse(&invalid).is_none());
        }
    }

    #[test]
    fn r766_public_name_cli_never_treats_generic_status_as_authority_or_returns_connection_metadata()
     {
        let data = claim();
        let reply = response();
        let old = json!({"action":"session.get","operationId":ID});
        let list = json!({"action":"session.list"});
        assert!(validate(&data, &reply, "one"));
        assert!(!validate(&data, &reply, "other"));
        assert!(!validate(&old, &reply, "one"));
        assert!(!validate(&list, &reply, "one"));
        let mut status = reply.clone();
        status["result"] =
            json!({"operationId":ID,"action":ACTION,"state":"ready","expiresAtMs":20});
        assert!(validate(&old, &status, "one"));
        assert!(!validate(&data, &status, "one"));
        status["result"] = json!({"items":[status["result"]]});
        assert!(validate(&list, &status, "one"));
        for (key, value) in [
            ("sessionId", json!("private")),
            ("port", json!(9000)),
            ("address", json!("localhost")),
            ("credentials", json!("vault:example")),
            ("protocol", json!("SSH")),
            ("hasCredentials", json!(true)),
            ("developmentOnly", json!(false)),
            ("name", json!("other")),
            ("name", json!("Dev · a/b")),
            ("name", json!("Dev · GHP_hiddensample")),
            ("name", json!("Dev ·  leading")),
            ("name", json!("Dev · x\nother")),
            ("name", json!("Dev · \u{1b}[8m")),
            ("name", json!(format!("Dev · {}", "中".repeat(33)))),
            ("name", json!(format!("Dev · {}", "a".repeat(41)))),
        ] {
            let mut bad = reply.clone();
            bad["result"]["profile"][key] = value;
            assert!(!validate(&data, &bad, "one"), "{key}");
        }
        for (key, value) in [
            ("action", "session.get"),
            ("operationId", "changed"),
            ("secret", "hidden"),
        ] {
            let mut bad = reply.clone();
            bad["result"][key] = json!(value);
            assert!(!validate(&data, &bad, "one"));
        }
        let mut other = claim();
        other["view"] = json!("all");
        assert!(!validate(&other, &reply, "one"));
    }
}
