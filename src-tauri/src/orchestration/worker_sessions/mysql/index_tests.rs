use super::*;
use serde_json::json;

fn target() -> Target {
    let mut input = super::super::entry();
    input["mysqlIndexes"] =
        json!([{"name":"by_name","keyParts":2},{"name":"PRIMARY","keyParts":1}]);
    serde_json::from_value(input).unwrap()
}

fn valid() -> Vec<KeyPart> {
    [
        ("PRIMARY", 1, 0, "shape_id"),
        ("by_name", 1, 1, "name"),
        ("by_name", 2, 1, "shape_id"),
    ]
    .into_iter()
    .map(|(index, sequence, non_unique, column)| KeyPart {
        name: index.into(),
        sequence,
        non_unique,
        column: Some(column.into()),
    })
    .collect()
}

#[test]
fn r476_mysql_statement_never_interpolates_names_or_returns_hidden_values() {
    let marker = uuid::Uuid::new_v4();
    for (columns, indexes) in [(1, 1), (2, 16), (128, 16)] {
        let sql = statement(columns, indexes, marker).unwrap();
        assert_eq!(sql.matches('?').count(), columns + indexes + 2);
        assert_eq!(sql.matches(&marker.to_string()).count(), 2);
        for check in [
            "s.INDEX_TYPE='BTREE'",
            "s.IS_VISIBLE='YES'",
            "s.SUB_PART IS NULL",
            "s.EXPRESSION IS NULL",
            "c.GENERATION_EXPRESSION=''",
            "c.EXTRA NOT LIKE '%INVISIBLE%'",
            "CAST(s.TABLE_SCHEMA AS BINARY)=CAST(? AS BINARY)",
            "CAST(s.TABLE_NAME AS BINARY)=CAST(? AS BINARY)",
            "t.ENGINE='InnoDB'",
            "THEN c.COLUMN_NAME ELSE NULL END",
            "LEFT JOIN",
            "ORDER BY CAST(s.INDEX_NAME AS BINARY),s.SEQ_IN_INDEX LIMIT 257",
        ] {
            assert!(sql.contains(check), "{check}");
        }
        for denied in [
            ";",
            "SHOW CREATE",
            "SELECT *",
            "CARDINALITY",
            "INDEX_COMMENT",
            "by_name",
            "shape_id",
        ] {
            assert!(!sql.contains(denied));
        }
    }
    for (columns, indexes) in [(0, 1), (129, 1), (1, 17), (1, 0)] {
        assert_eq!(statement(columns, indexes, marker), Err(Permissions));
    }
}

#[test]
fn r476_mysql_result_preserves_selected_index_order_and_key_sequence() {
    let t = target();
    let response = project(&t, valid())
        .unwrap()
        .response(&t, "selected")
        .unwrap();
    assert_eq!(
        response,
        json!({"operationId":"selected","action":"db.mysql.indexes","schema":"geometry",
        "table":"shapes","indexes":[
        {"name":"by_name","method":"btree","primary":false,"unique":false,"columns":["name","shape_id"]},
        {"name":"PRIMARY","method":"btree","primary":true,"unique":true,"columns":["shape_id"]}]})
    );
    let mut unique = valid();
    unique[1].non_unique = 0;
    unique[2].non_unique = 0;
    let value = project(&t, unique).unwrap().response(&t, "x").unwrap();
    assert_eq!(value["indexes"][0]["unique"], true);
    assert_eq!(value["indexes"][0]["primary"], false);
}

#[test]
fn r476_mysql_disallows_hidden_missing_repeated_or_additional_parts_and_inconsistent_uniqueness() {
    let target = target();
    for change in 0..14 {
        let mut parts = valid();
        match change {
            0 => parts[2].column = None,
            1 => parts[1].column = Some("hidden".into()),
            2 => parts[2].column = Some("name".into()),
            3 => parts[2].sequence = 1,
            4 => parts[1].sequence = 0,
            5 => parts[1].sequence = 3,
            6 => parts[2].non_unique = 0,
            7 => parts[1].non_unique = 2,
            8 => parts[0].non_unique = 1,
            9 => parts[0].name = "primary".into(),
            10 => parts[2].name = "other".into(),
            11 => parts.swap(1, 2),
            12 => {
                parts.pop();
            }
            _ => parts.push(valid().remove(0)),
        }
        assert!(
            matches!(project(&target, parts), Err(Permissions)),
            "{change}"
        );
    }
}

#[test]
fn r476_mysql_does_not_infer_a_shorter_index_when_the_last_key_is_missing() {
    let mut t = target();
    let mut truncated = valid();
    truncated.pop();
    assert!(matches!(project(&t, truncated), Err(Permissions)));
    t.mysql_indexes[0].key_parts = 1;
    let mut reordered = valid();
    reordered[2].name = "PRIMARY".into();
    t.mysql_indexes[1].key_parts = 2;
    assert!(matches!(project(&t, reordered), Err(Permissions)));
    assert!(matches!(project(&t, valid()), Err(Permissions)));
}
