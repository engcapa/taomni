//! The owner chooses all index names and key columns. Neither connection
//! settings nor ad-hoc selections belong on the Worker command line.
use super::{Value, identifier, operation, size};
use std::collections::HashSet;

fn index(row: &Value, mysql: bool) -> bool {
    let mut seen = HashSet::new();
    size(row, 5)
        && (if mysql && row["primary"] == true {
            row["name"] == "PRIMARY"
        } else {
            identifier(&row["name"]) && (!mysql || row["name"] != "primary")
        })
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
    let mysql = body["action"] == super::MYSQL_INDEXES;
    size(body, 5)
        && (!mysql
            || (!matches!(
                body["schema"].as_str(),
                Some("mysql" | "sys" | "performance_schema" | "information_schema")
            )))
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
                    .all(|item| index(item, mysql) && seen.insert(item["name"].as_str()))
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
    fn r476_mysql_indexes_require_matching_protocol_and_exact_primary_sentinel() {
        let query = json!({"operationId":ID,"action":MYSQL_INDEXES});
        let mut answer = reply();
        assert!(!valid(&query, &answer, "index"));
        answer["result"]["action"] = json!(MYSQL_INDEXES);
        assert!(!valid(&query, &answer, "index"));
        answer["result"]["indexes"][1]["name"] = json!("PRIMARY");
        assert!(valid(&query, &answer, "index"));
        assert_eq!(expected(&query), Some(query.clone()));
        assert!(!valid(&selection(), &answer, "index"));
        assert!(status(
            &json!({"state":"ready","operationId":ID,"action":MYSQL_INDEXES,"expiresAtMs":1})
        ));
        for patch in [
            json!({"name":"primary"}),
            json!({"name":"Primary"}),
            json!({"unique":false}),
            json!({"primary":false}),
            json!({"column":"hidden"}),
            json!({"columns":["PRIMARY"]}),
        ] {
            let mut malformed = answer.clone();
            malformed["result"]["indexes"][1]
                .as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            assert!(!valid(&query, &malformed, "index"));
        }
        for schema in ["mysql", "sys", "performance_schema", "information_schema"] {
            let mut malformed = answer.clone();
            malformed["result"]["schema"] = json!(schema);
            assert!(!valid(&query, &malformed, "index"));
        }
        answer["result"]["action"] = json!(PG_INDEXES);
        assert!(!valid(&selection(), &answer, "index"));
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
