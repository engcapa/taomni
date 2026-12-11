use super::connection::mysql_connect_options;
use super::mysql_catalog::add_mysql_schema_name;
use super::mysql_catalog::mysql_table_kind;
use super::schema_helpers::quote_mysql_ident;
use super::schema_helpers::quote_mysql_table;
use super::schema_helpers::quote_sqlserver_ident;
use super::schema_helpers::sqlserver_default_schema;
use super::schema_helpers::sqlserver_qualified;
use super::statements::is_query;
use super::statements::needs_mysql_text_protocol;
use super::statements::parse_default_schema_switch;
use crate::database::DbConfig;
use std::collections::BTreeSet;

fn mysql_test_config() -> DbConfig {
    DbConfig {
        engine: "MySQL".into(),
        host: "127.0.0.1".into(),
        port: 3306,
        username: Some("tester".into()),
        password: Some("test-password".into()),
        database: Some("app".into()),
        catalog: None,
        ssl: false,
        timeout_secs: None,
        http_port: None,
        protocol: None,
        presto_dialect: None,
        db_index: None,
        network_settings: None,
    }
}

/// Issue #946: `MySqlConnectOptions::new()` defaults `timezone` to `+00:00`,
/// so sqlx rewrites `SET time_zone` on every handshake and pins
/// `@@session.time_zone` to UTC. The options expose no time-zone getter, so
/// read the field back from the derived `Debug` output instead.
#[test]
fn mysql_connect_options_leave_session_time_zone_unset() {
    let opts = mysql_connect_options(&mysql_test_config(), Some("test-password"));
    let debug = format!("{opts:?}");
    let timezone = debug
        .split("timezone: ")
        .nth(1)
        .and_then(|rest| rest.split(',').next())
        .map(str::trim);
    assert_eq!(
        timezone,
        Some("None"),
        "MySQL sessions must inherit the server time zone, not sqlx's UTC default"
    );
}

#[test]
fn mysql_schema_names_include_visible_databases_and_deduplicate() {
    let mut names = BTreeSet::new();
    add_mysql_schema_name(&mut names, Some("mysql".into()));
    add_mysql_schema_name(&mut names, Some(" information_schema ".into()));
    add_mysql_schema_name(&mut names, Some("test".into()));
    add_mysql_schema_name(&mut names, Some("test".into()));
    add_mysql_schema_name(&mut names, Some("app".into()));

    assert_eq!(
        names.into_iter().collect::<Vec<_>>(),
        vec![
            "app".to_string(),
            "information_schema".to_string(),
            "mysql".to_string(),
            "test".to_string()
        ]
    );
}

#[test]
fn mysql_identifier_quoting_escapes_backticks() {
    assert_eq!(quote_mysql_ident("te`st"), "`te``st`");
    assert_eq!(
        quote_mysql_table(Some("db`1"), "ta`ble"),
        "`db``1`.`ta``ble`"
    );
}

#[test]
fn mysql_table_kind_maps_views() {
    assert_eq!(mysql_table_kind("VIEW"), "view");
    assert_eq!(mysql_table_kind("BASE TABLE"), "table");
}

#[test]
fn sqlserver_identifier_quoting_escapes_brackets() {
    assert_eq!(quote_sqlserver_ident("te]st"), "[te]]st]");
    assert_eq!(
        sqlserver_qualified(Some("dbo]x"), "ta]ble"),
        "[dbo]]x].[ta]]ble]"
    );
}

#[test]
fn sqlserver_default_schema_falls_back_to_dbo() {
    assert_eq!(sqlserver_default_schema(None), "dbo");
    assert_eq!(sqlserver_default_schema(Some("  ")), "dbo");
    assert_eq!(sqlserver_default_schema(Some("sales")), "sales");
}

#[test]
fn query_detection_skips_leading_comments() {
    assert!(is_query("-- explain selected statement\nSELECT 1"));
    assert!(is_query("/* leading ; block */ SHOW TABLES"));
    assert!(is_query(
        "# mysql comment\nWITH cte AS (SELECT 1) SELECT * FROM cte"
    ));
    assert!(!is_query("-- mutate\nINSERT INTO t VALUES (1)"));
    assert!(!is_query("/* unterminated"));
}

#[test]
fn mysql_use_requires_text_protocol() {
    assert!(needs_mysql_text_protocol("USE `app`"));
    assert!(needs_mysql_text_protocol("-- switch\nUSE app;"));
    assert!(!needs_mysql_text_protocol("INSERT INTO t VALUES (1)"));
    assert!(!needs_mysql_text_protocol("SELECT 1"));
}

#[test]
fn parse_default_schema_switch_supports_common_dialects() {
    assert_eq!(
        parse_default_schema_switch("USE `ali-model-tools`"),
        Some("ali-model-tools".into())
    );
    assert_eq!(
        parse_default_schema_switch("use ecommerce;"),
        Some("ecommerce".into())
    );
    assert_eq!(
        parse_default_schema_switch(r#"SET search_path TO "sales""#),
        Some("sales".into())
    );
    assert_eq!(
        parse_default_schema_switch(r#"ALTER SESSION SET CURRENT_SCHEMA = "HR""#),
        Some("HR".into())
    );
    assert_eq!(parse_default_schema_switch("SELECT 1"), None);
}
