use super::*;
use serde_json::{Value, json};

fn target() -> Target {
    serde_json::from_value(super::super::example()).unwrap()
}
fn meta(fields: &[&str]) -> Value {
    json!(
        fields
            .iter()
            .map(|s| json!({"name":s,"type":"varchar(400)"}))
            .collect::<Vec<_>>()
    )
}
fn rights(public: bool) -> Value {
    let (rows, count) = if public {
        (
            json!([{
                "UserIdentity":"public","Catalog":"default_catalog",
                "Grants":"GRANT SELECT ON ALL TABLES IN DATABASE information_schema TO ROLE 'public'"
            }]),
            1,
        )
    } else {
        (
            json!([
                {"UserIdentity":"'sr_reader'@'192.0.2.84'","Catalog":null,
                    "Grants":"GRANT 'public' TO 'sr_reader'@'192.0.2.84'"},
                {"UserIdentity":"'sr_reader'@'192.0.2.84'","Catalog":"default_catalog",
                    "Grants":"GRANT SELECT ON TABLE geometry.shapes TO USER 'sr_reader'@'192.0.2.84'"}
            ]),
            2,
        )
    };
    json!({"meta":meta(&["UserIdentity","Catalog","Grants"]),"data":rows,
        "statistics":{"scanRows":0,"scanBytes":0,"returnRows":count}})
}
fn payload() -> Vec<Value> {
    let row = |i: usize, name: &str, kind: &str, nullable: &str| {
        json!({"data":[
            "4.1.0 0782ad7","'sr_reader'@'192.0.2.84'","public","NONE","default_catalog","geometry","71","1",
            "geometry","shapes","50342","OLAP","DUP_KEYS","geometry","shapes",i.to_string(),name,kind,nullable
        ]})
    };
    vec![
        json!({"connectionId":71}),
        json!({"meta":meta(&HEADERS)}),
        row(1, "shape_id", "bigint", "NO"),
        row(2, "name", "varchar", "YES"),
        json!({"statistics":{"scanRows":4,"scanBytes":501,"returnRows":2}}),
    ]
}
fn packet(rows: &[Value]) -> String {
    rows.iter().map(|v| v.to_string() + "\n").collect()
}
#[test]
fn r1096_starrocks_fixed_three_statements_only_inspect_internal_metadata() {
    let mut t = target();
    assert_eq!(Query::Reader.command(&t).unwrap(), "SHOW GRANTS;");
    assert_eq!(
        Query::Public.command(&t).unwrap(),
        "SHOW GRANTS FOR ROLE public;"
    );
    let sql = Query::Columns.command(&t).unwrap();
    assert!(sql.contains("FROM information_schema.tables_config f"));
    assert!(sql.contains("JOIN information_schema.columns c"));
    assert!(sql.contains("f.TABLE_SCHEMA='geometry' AND f.TABLE_NAME='shapes'"));
    assert!(sql.ends_with("ORDER BY c.ORDINAL_POSITION LIMIT 33;"));
    assert_eq!(sql.matches(';').count(), 1);
    for term in [
        "SELECT *",
        "FROM geometry",
        "JOIN geometry",
        "KILL ",
        "SHOW PROCESSLIST",
        "GRANT ",
        "COLUMN_DEFAULT",
        "COMMENT",
        "shape_id",
        "sr_reader",
    ] {
        assert!(!sql.contains(term));
    }
    for bad in ["public.copy", "a' OR 1=1", "escaped;SHOW GRANTS", "a\nb"] {
        t.table = bad.to_owned();
        assert!(Query::Columns.command(&t).is_err());
    }
}
#[test]
fn r1096_starrocks_only_explicit_public_and_one_exact_table_grant_without_assignment_rights() {
    let t = target();
    let valid = |v: &Value| grants(v.to_string().as_bytes(), &t, Query::Reader).is_ok();
    let source = rights(false);
    assert!(valid(&source));
    assert!(!valid(&rights(true)));
    for (i, k, v) in [
        (0, "UserIdentity", json!("'sr_reader'@'%'")),
        (0, "Catalog", json!("default_catalog")),
        (
            0,
            "Grants",
            json!("GRANT 'public', 'db_admin' TO 'sr_reader'@'192.0.2.84'"),
        ),
        (1, "Catalog", json!("default")),
        (1, "UserIdentity", json!("'sr_other'@'192.0.2.84'")),
        (
            1,
            "Grants",
            json!("GRANT SELECT ON TABLE geometry.* TO USER 'sr_reader'@'192.0.2.84'"),
        ),
        (
            1,
            "Grants",
            json!(
                "GRANT SELECT ON TABLE geometry.shapes TO USER 'sr_reader'@'192.0.2.84' WITH GRANT OPTION"
            ),
        ),
        (
            1,
            "Grants",
            json!("GRANT SELECT, INSERT ON TABLE geometry.shapes TO USER 'sr_reader'@'192.0.2.84'"),
        ),
        (1, "Token", json!("hidden")),
    ] {
        let mut copy = source.clone();
        copy["data"][i as usize][k] = v;
        assert!(!valid(&copy), "{k}");
    }
    let mut missing = source.clone();
    missing["data"][0]
        .as_object_mut()
        .unwrap()
        .remove("Catalog");
    assert!(!valid(&missing));
    let mut implicit = source.clone();
    implicit["data"].as_array_mut().unwrap().remove(0);
    implicit["statistics"]["returnRows"] = json!(1);
    assert!(!valid(&implicit));
    let duplicate = source
        .to_string()
        .replace("\"Catalog\":null", "\"Catalog\":null,\"Catalog\":null");
    assert!(grants(duplicate.as_bytes(), &t, Query::Reader).is_err());
}
#[test]
fn r1096_starrocks_rechecks_the_builtin_role_without_trusting_implicit_membership_or_operator_rights()
 {
    let t = target();
    let valid = |v: &Value| grants(v.to_string().as_bytes(), &t, Query::Public).is_ok();
    let source = rights(true);
    assert!(valid(&source));
    for cause in [
        "extra",
        "inherited",
        "empty",
        "wrong_stats",
        "wrong_role",
        "wrong_grant",
        "wrong_meta",
    ] {
        let mut copy = source.clone();
        match cause {
            "extra" => {
                copy["data"]
                    .as_array_mut()
                    .unwrap()
                    .push(rights(false)["data"][1].clone());
                copy["statistics"]["returnRows"] = json!(2);
            }
            "inherited" => copy["data"][0]["Grants"] = json!("GRANT 'db_admin' TO ROLE 'public'"),
            "empty" => {
                copy["data"] = json!([]);
                copy["statistics"]["returnRows"] = json!(0);
            }
            "wrong_stats" => copy["statistics"]["scanRows"] = json!(1),
            "wrong_role" => copy["data"][0]["UserIdentity"] = json!("observer"),
            "wrong_meta" => copy["meta"][1]["name"] = json!("Hidden"),
            _ => {
                copy["data"][0]["Grants"] =
                    json!("GRANT SELECT ON ALL TABLES IN ALL DATABASES TO ROLE 'public'")
            }
        }
        assert!(!valid(&copy), "{cause}");
    }
}
#[test]
fn r1096_starrocks_proves_each_role_server_table_column_and_policy_value_on_every_row() {
    let t = target();
    let source = payload();
    let raw = packet(&source);
    let rows = fields(raw.as_bytes(), &t).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (rows[0].name.as_str(), rows[0].nullable),
        ("shape_id", false)
    );
    assert_eq!(
        (
            rows[1].position,
            rows[1].sql_type.as_str(),
            rows[1].nullable
        ),
        (2, "varchar", true)
    );
    for i in 0..HEADERS.len() {
        for row in [2, 3] {
            let mut copy = source.clone();
            copy[row]["data"][i] = json!("other");
            assert!(
                fields(packet(&copy).as_bytes(), &t).is_err(),
                "{} {row}",
                HEADERS[i]
            );
        }
    }
    for (pos, value) in [
        (3, "external"),
        (4, "iceberg"),
        (6, "072"),
        (7, "0"),
        (10, "50343"),
        (11, "LAKE"),
        (12, "PRI_KEYS"),
        (15, "1"),
        (18, "NO"),
    ] {
        let mut copy = source.clone();
        copy[3]["data"][pos as usize] = json!(value);
        assert!(fields(packet(&copy).as_bytes(), &t).is_err());
    }
}
#[test]
fn r1096_starrocks_requires_the_connection_header_and_one_exact_counted_trailer_after_all_rows() {
    let t = target();
    let source = payload();
    let raw = packet(&source);
    for i in 0..source.len() {
        let mut copy = source.clone();
        copy.remove(i);
        assert!(fields(packet(&copy).as_bytes(), &t).is_err());
        let mut repeated = source.clone();
        repeated.insert(i, source[i].clone());
        assert!(fields(packet(&repeated).as_bytes(), &t).is_err());
    }
    for broken in [
        raw.replace(
            "\"connectionId\":71",
            "\"connectionId\":71,\"connectionId\":71",
        ),
        raw.replace("\"connectionId\":71", "\"connectionId\":72"),
        raw.replace("\"returnRows\":2", "\"returnRows\":1"),
        raw.replace("\"scanBytes\":501", "\"scanBytes\":16777217"),
        raw.replace("\"scanRows\":4", "\"scanRows\":100001"),
        raw.replace("\"sr_type\"", "\"sr_column\""),
        raw.replace("varchar(400)", "varchar(-2)"),
        raw.replace("\"shape_id\"", "null"),
        raw.replace("\"shape_id\"", "\"shape_id\",\"hidden\""),
        raw.replace("\"shape_id\"", &format!("\"{}\"", "a".repeat(8193))),
        format!("{raw}\n"),
        format!("{raw}{{\"status\":\"FAILED\"}}\n"),
    ] {
        assert_ne!(broken, raw);
        assert!(fields(broken.as_bytes(), &t).is_err());
    }
}
