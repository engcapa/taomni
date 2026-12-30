//! Consume one relationship projection. Never accept a schema, table,
//! credential, column or query from the Worker command line.
use super::{Value, identifier, size};
use std::collections::HashSet;
pub(super) const ACTION: &str = "db.postgres.foreign_key";

pub(super) fn id(raw: &str) -> bool {
    uuid::Uuid::parse_str(raw).is_ok_and(|i| {
        i.get_version_num() == 4
            && i.get_variant() == uuid::Variant::RFC4122
            && i.to_string() == raw
    })
}

fn rule(value: &Value) -> bool {
    matches!(value.as_str(), Some("noAction" | "restrict" | "cascade"))
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    let mut from = HashSet::new();
    let mut to = HashSet::new();
    size(expected, 2)
        && expected["action"] == ACTION
        && size(body, 12)
        && body["action"] == ACTION
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(id)
        && identifier(&body["schema"])
        && body["schema"]
            .as_str()
            .is_some_and(|s| s != "information_schema" && !s.starts_with("pg_"))
        && identifier(&body["table"])
        && identifier(&body["constraint"])
        && identifier(&body["references"])
        && body["references"] != body["table"]
        && matches!(body["match"].as_str(), Some("simple" | "full"))
        && rule(&body["onUpdate"])
        && rule(&body["onDelete"])
        && body["deferrable"].is_boolean()
        && body["initiallyDeferred"].is_boolean()
        && (body["deferrable"] == true || body["initiallyDeferred"] == false)
        && body["pairs"].as_array().is_some_and(|pairs| {
            (1..=16).contains(&pairs.len())
                && pairs.iter().all(|pair| {
                    size(pair, 2)
                        && identifier(&pair["column"])
                        && identifier(&pair["referencedColumn"])
                        && from.insert(pair["column"].as_str())
                        && to.insert(pair["referencedColumn"].as_str())
                })
        })
}

#[cfg(test)]
mod tests {
    use super::ACTION;
    use crate::worker_session::{expected, supports, valid};
    use serde_json::{Value, json};

    const ID: &str = "b23bbb41-7860-48e0-925e-f0739923ca58";
    const COMMAND: &str = "postgres-foreign-key";

    fn parse(flags: &str) -> Option<Value> {
        let args = format!("orchestration {COMMAND} {flags}")
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (kind, params) = crate::parse_subcommand(COMMAND, &args).ok()?;
        assert_eq!(kind, "domain.execute");
        Some(params)
    }
    fn request() -> Value {
        json!({"action":ACTION,"operationId":ID})
    }
    fn response() -> Value {
        json!({"ok":true,"requestId":"current","seq":"11","result":{
            "action":ACTION,"operationId":ID,"schema":"public","table":"shapes",
            "constraint":"shapes_palette_fk","references":"palettes","pairs":[
            {"column":"shape_id","referencedColumn":"external_id"},{"column":"name","referencedColumn":"label"}],
            "match":"full","onUpdate":"cascade","onDelete":"restrict","deferrable":true,"initiallyDeferred":false
        }})
    }

    #[test]
    fn r946_cli_foreign_key_accepts_only_original_v4_operation_json_and_lease() {
        assert!(supports(COMMAND));
        let flags = format!("--operation-id {ID} --lease-stdin --json");
        assert_eq!(parse(&flags), Some(request()));
        assert_eq!(expected(&request()), Some(request()));
        for extra in [
            "--schema public",
            "--table shapes",
            "--constraint foo",
            "--columns a,b",
            "--connection local",
            "--sql query",
            "--host example",
            "--password-file input",
            "--retry-request old",
            "--json",
            "--lease-stdin",
            "--operation-id bad",
        ] {
            assert!(parse(&format!("{flags} {extra}")).is_none(), "{extra}");
        }
        for flag in ["--json", "--lease-stdin"] {
            assert!(parse(&flags.replace(flag, "")).is_none());
        }
        assert!(parse("--lease-stdin --json").is_none());
        assert!(parse(&flags.replace(ID, &ID.to_uppercase())).is_none());
        assert!(parse(&flags.replace("-48e0-", "-18e0-")).is_none());
        assert!(parse(&flags.replace("-925e-", "-025e-")).is_none());
    }

    #[test]
    fn r946_cli_foreign_key_rejects_unknown_rules_extra_metadata_and_ambiguous_pairs() {
        assert!(valid(&request(), &response(), "current"));
        for patch in [
            json!({"schema":"pg_catalog"}),
            json!({"table":"public.shapes"}),
            json!({"references":"shapes"}),
            json!({"operationId":uuid::Uuid::new_v4().to_string()}),
            json!({"action":"db.postgres.indexes"}),
            json!({"match":"partial"}),
            json!({"onUpdate":"setNull"}),
            json!({"onDelete":"trigger"}),
            json!({"constraintOid":123}),
            json!({"index":"private"}),
            json!({"sql":"not allowed"}),
            json!({"constraint":"select *"}),
            json!({"deferrable":false,"initiallyDeferred":true}),
            json!({"pairs":[]}),
            json!({"pairs":[{"column":"x","referencedColumn":"y","oid":42}]}),
            json!({"pairs":[{"column":"x","referencedColumn":"a"},{"column":"x","referencedColumn":"b"}]}),
            json!({"pairs":[{"column":"x","referencedColumn":"a"},{"column":"y","referencedColumn":"a"}]}),
        ] {
            let mut reply = response();
            reply["result"]
                .as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            assert!(!valid(&request(), &reply, "current"), "{patch}");
        }
        for n in [1, 16, 17] {
            let mut reply = response();
            reply["result"]["pairs"] = json!(
                (0..n)
                    .map(|i| json!({"column":format!("a{i}"),"referencedColumn":format!("b{i}")}))
                    .collect::<Vec<_>>()
            );
            assert_eq!(valid(&request(), &reply, "current"), n <= 16);
        }
    }

    #[test]
    fn r946_cli_foreign_key_status_and_disclosure_are_not_interchangeable() {
        let status = json!({"operationId":ID,"action":ACTION,"state":"ready","expiresAtMs":53});
        let mut envelope = response();
        envelope["result"] = status.clone();
        let get = json!({"action":"session.get","operationId":ID});
        assert!(valid(&get, &envelope, "current"));
        assert!(!valid(&request(), &envelope, "current"));
        assert!(!valid(&get, &response(), "current"));
        assert!(!valid(&request(), &response(), "stale"));
        envelope["result"] = json!({"items":[status]});
        assert!(valid(
            &json!({"action":"session.list"}),
            &envelope,
            "current"
        ));
        envelope["result"]["items"][0]["schema"] = json!("public");
        assert!(!valid(
            &json!({"action":"session.list"}),
            &envelope,
            "current"
        ));
    }
}
