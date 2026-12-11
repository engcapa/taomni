use super::model::DbConfig;
use super::session::DbHandle;
use crate::database::sql;
use crate::database::tx;
use sqlx_core::pool::Pool;
use sqlx_mysql::MySql;
use sqlx_postgres::Postgres;
use tokio_util::sync::CancellationToken;

/// Live Hologres smoke test for issue #101. It is ignored so normal test
/// runs do not depend on the user's network or credentials.
#[tokio::test]
#[ignore = "requires TAOMNI_TEST_HOST1/TAOMNI_TEST_AK1/TAOMNI_TEST_SK1 and Hologres network access"]
async fn hologres_postgres_session_lists_schemas_and_executes_query() {
    let host = std::env::var("TAOMNI_TEST_HOST1")
        .expect("TAOMNI_TEST_HOST1 must contain the Hologres PostgreSQL host");
    let username = std::env::var("TAOMNI_TEST_AK1")
        .expect("TAOMNI_TEST_AK1 must contain the Hologres access key");
    let password = std::env::var("TAOMNI_TEST_SK1")
        .expect("TAOMNI_TEST_SK1 must contain the Hologres secret key");
    let config = DbConfig {
        engine: "PostgreSQL".into(),
        host,
        port: 80,
        username: Some(username),
        password: Some(password),
        database: Some("cdp".into()),
        catalog: None,
        ssl: false,
        timeout_secs: Some(30),
        http_port: None,
        protocol: None,
        presto_dialect: None,
        db_index: None,
        network_settings: None,
    };

    let active_schema = sql::new_active_schema_slot(&config);
    let handle = sql::connect_postgres(
        &config,
        config.password.as_deref(),
        active_schema,
        tx::TxState::shared(),
    )
    .await
    .expect("Hologres PostgreSQL connect should succeed");
    let pool = match handle {
        DbHandle::Postgres(pool) => pool,
        _ => unreachable!("PostgreSQL config must create a Postgres pool"),
    };

    let schemas = sql::list_schemas_postgres(&pool)
        .await
        .expect("Hologres PostgreSQL schema listing should succeed");
    assert!(
        !schemas.is_empty(),
        "Hologres PostgreSQL schema listing should return at least one schema"
    );

    let result =
        sql::execute_postgres(&pool, "SELECT 1 AS taomni_smoke", &CancellationToken::new())
            .await
            .expect("Hologres PostgreSQL query execution should succeed");
    assert_eq!(result.columns[0].name, "taomni_smoke");
    assert_eq!(result.rows[0][0].as_deref(), Some("1"));

    pool.close().await;
}

/// MySQL connection settings for the live session tests. Credentials and host
/// come from the environment so the suite never embeds them.
fn mysql_live_config() -> DbConfig {
    let host = std::env::var("TAOMNI_TEST_MYSQL_HOST")
        .expect("TAOMNI_TEST_MYSQL_HOST must contain the MySQL host");
    let username = std::env::var("TAOMNI_TEST_MYSQL_USER")
        .expect("TAOMNI_TEST_MYSQL_USER must contain the MySQL user");
    let password = std::env::var("TAOMNI_TEST_MYSQL_PASSWORD")
        .expect("TAOMNI_TEST_MYSQL_PASSWORD must contain the MySQL password");
    let port = std::env::var("TAOMNI_TEST_MYSQL_PORT")
        .ok()
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(3306);
    let database = std::env::var("TAOMNI_TEST_MYSQL_DATABASE")
        .ok()
        .filter(|value| !value.is_empty());
    DbConfig {
        engine: "MySQL".into(),
        host,
        port,
        username: Some(username),
        password: Some(password),
        database,
        catalog: None,
        ssl: false,
        timeout_secs: Some(30),
        http_port: None,
        protocol: None,
        presto_dialect: None,
        db_index: None,
        network_settings: None,
    }
}

async fn mysql_live_pool(config: &DbConfig) -> Pool<MySql> {
    let active_schema = sql::new_active_schema_slot(config);
    let handle = sql::connect_mysql(
        config,
        config.password.as_deref(),
        active_schema,
        tx::TxState::shared(),
    )
    .await
    .expect("MySQL connect should succeed");
    match handle {
        DbHandle::MySql(pool) => pool,
        _ => unreachable!("MySQL config must create a MySql pool"),
    }
}

/// Live MySQL regression for issue #946. sqlx pins the session time zone to
/// `+00:00` unless the options disable it, which shifts `NOW()` and every
/// time-zone-dependent expression away from the server. The test compares a
/// Taomni session with the server global value and repeats it after an explicit
/// reconnect, because the bug also re-applied on reconnect.
#[tokio::test]
#[ignore = "requires TAOMNI_TEST_MYSQL_HOST/TAOMNI_TEST_MYSQL_USER/TAOMNI_TEST_MYSQL_PASSWORD and a reachable MySQL server"]
async fn mysql_session_inherits_server_time_zone() {
    let config = mysql_live_config();

    for attempt in ["initial", "reconnect"] {
        let pool = mysql_live_pool(&config).await;

        let result = sql::execute_mysql(
            &pool,
            "SELECT @@global.time_zone, @@session.time_zone, @@system_time_zone",
            &CancellationToken::new(),
        )
        .await
        .expect("MySQL time zone query should succeed");
        let row = result
            .rows
            .first()
            .expect("time zone query must return a row");
        let global = row[0].clone();
        let session = row[1].clone();
        let system = row[2].clone();
        assert_eq!(
            session, global,
            "{attempt} connection: @@session.time_zone ({session:?}) must inherit \
             @@global.time_zone ({global:?}), server system zone {system:?}"
        );
        pool.close().await;
    }
}

/// Live MySQL regression. sqlx declares `NaiveDateTime` as a DATETIME value, so
/// a TIMESTAMP column failed the `try_get` type check and the grid rendered
/// NULL for every TIMESTAMP cell. The test keeps one temporary table per
/// connection, so it proves the decode (including NULL and DATETIME) without
/// leaving anything behind in the test database.
#[tokio::test]
#[ignore = "requires TAOMNI_TEST_MYSQL_HOST/TAOMNI_TEST_MYSQL_USER/TAOMNI_TEST_MYSQL_PASSWORD and a reachable MySQL server"]
async fn mysql_timestamp_columns_decode_as_server_wall_clock() {
    let config = mysql_live_config();
    let pool = mysql_live_pool(&config).await;
    let token = CancellationToken::new();

    sql::execute_mysql(
        &pool,
        "CREATE TEMPORARY TABLE taomni_timestamp_probe (\
             id INT PRIMARY KEY, \
             ts TIMESTAMP NOT NULL, \
             ts_null TIMESTAMP NULL, \
             dt DATETIME NOT NULL)",
        &token,
    )
    .await
    .expect("temporary table creation should succeed");
    sql::execute_mysql(
        &pool,
        "INSERT INTO taomni_timestamp_probe VALUES \
             (1, '2026-01-02 03:04:05', NULL, '2026-01-02 03:04:05')",
        &token,
    )
    .await
    .expect("probe insert should succeed");

    let result = sql::execute_mysql(
        &pool,
        "SELECT ts, ts_null, dt FROM taomni_timestamp_probe ORDER BY id",
        &token,
    )
    .await
    .expect("probe select should succeed");
    assert_eq!(
        result
            .columns
            .iter()
            .map(|column| column.type_name.as_str())
            .collect::<Vec<_>>(),
        vec!["TIMESTAMP", "TIMESTAMP", "DATETIME"],
        "probe columns must expose the MySQL metadata types"
    );
    assert_eq!(
        result.rows,
        vec![vec![
            Some("2026-01-02 03:04:05".to_string()),
            None,
            Some("2026-01-02 03:04:05".to_string()),
        ]],
        "TIMESTAMP must keep the server wall clock and NULL must stay NULL"
    );

    pool.close().await;
}
