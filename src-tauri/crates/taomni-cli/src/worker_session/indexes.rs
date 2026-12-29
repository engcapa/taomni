//! The owner chooses all index names and key columns. Neither connection
//! settings nor ad-hoc selections belong on the Worker command line.
use super::{Value, identifier, operation, size};
use std::collections::HashSet;

fn index(row: &Value) -> bool {
    let mut seen = HashSet::new();
    size(row, 5)
        && identifier(&row["name"])
        && row["method"] == "btree"
        && row["primary"].is_boolean()
        && row["unique"].is_boolean()
        && (row["primary"] == false || row["unique"] == true)
        && row["columns"].as_array().is_some_and(|cols| {
            (1..=16).contains(&cols.len())
                && cols
                    .iter()
                    .all(|item| identifier(item) && seen.insert(item.as_str()))
        })
}

pub(super) fn valid(expected: &Value, body: &Value) -> bool {
    let mut seen = HashSet::new();
    size(body, 5)
        && body["operationId"] == expected["operationId"]
        && body["operationId"].as_str().is_some_and(operation)
        && body["action"] == expected["action"]
        && identifier(&body["schema"])
        && identifier(&body["table"])
        && body["indexes"].as_array().is_some_and(|items| {
            (1..=16).contains(&items.len())
                && items.iter().filter(|item| item["primary"] == true).count() <= 1
                && items
                    .iter()
                    .all(|item| index(item) && seen.insert(item["name"].as_str()))
        })
}

#[cfg(test)]
mod tests {
    use super::super::*;

    const ID: &str = "09b2aff2-450c-4e75-84b3-7498323221cb";
    fn selection() -> Value {
        json!({"action":PG_INDEXES,"operationId":ID})
    }
    fn reply() -> Value {
        json!({"requestId":"index","ok":true,"seq":"11","result":{
        "action":PG_INDEXES,"operationId":ID,"table":"shapes","schema":"public","indexes":[
            {"name":"by_name","method":"btree","primary":false,"unique":false,"columns":["name","shape_id"]},
            {"name":"shapes_pkey","method":"btree","primary":true,"unique":true,"columns":["shape_id"]}
        ]}})
    }
    #[test]
    fn r466_index_receipt_requires_exact_typed_index_and_opaque_operation() {
        let req = selection();
        assert_eq!(expected(&req), Some(req.clone()));
        assert!(valid(&req, &reply(), "index"));
        let get = json!({"action":"session.get","operationId":ID});
        let state = json!({"action":PG_INDEXES,"operationId":ID,"state":"ready","expiresAtMs":45});
        assert!(status(&state));
        let mut envelope = reply();
        envelope["result"] = state;
        assert!(valid(&get, &envelope, "index"));
        assert!(!valid(&req, &envelope, "index"));
        for field in ["operationId", "schema", "table", "action", "indexes"] {
            let mut answer = reply();
            answer["result"][field] = Value::Null;
            assert!(!valid(&req, &answer, "index"));
        }
        let mut answer = reply();
        answer["result"]["sql"] = json!("unrelated");
        assert!(!valid(&req, &answer, "index"));
        for action in [DESCRIBE, MYSQL, "session.get"] {
            let foreign = json!({"action":action,"operationId":ID});
            assert!(!valid(&foreign, &reply(), "index"));
        }
    }
    #[test]
    fn r466_invalid_index_metadata_is_never_accepted_as_a_result() {
        for patch in [
            json!({"name":"shapes_pkey"}),
            json!({"name":"other.index"}),
            json!({"method":"hash"}),
            json!({"primary":true,"unique":true}),
            json!({"primary":true}),
            json!({"unique":0}),
            json!({"primary":"true"}),
            json!({"columns":[]}),
            json!({"columns":["id","id"]}),
            json!({"columns":["(lower(name))"]}),
            json!({"definition":"redacted"}),
            json!({"columns":(0..17).map(|i|format!("col_{i}")).collect::<Vec<_>>()}),
        ] {
            let mut answer = reply();
            answer["result"]["indexes"][0]
                .as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            assert!(!valid(&selection(), &answer, "index"), "{patch}");
        }
        for count in [0, 16, 17] {
            let mut answer = reply();
            answer["result"]["indexes"]=json!((0..count).map(|i|json!({
                "name":format!("key_{i}"),"method":"btree","columns":["name"],"primary":false,"unique":false
            })).collect::<Vec<_>>());
            assert_eq!(valid(&selection(), &answer, "index"), count == 16);
        }
    }
}
