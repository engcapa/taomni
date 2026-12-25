//! Live database read-only qualification probes with real server-side cancellation & confirmation
//! (SQLite, Redis, MySQL/MariaDB, PostgreSQL) (R3-09, CR-08).

use super::contract::{ErrorCode, OrchestrationError};
use super::db_qualification::{
    LiveQualificationEvidence, fingerprint_target, sanitize_url_endpoint,
};
use super::domain_gates::DatabaseQualification;
use std::path::Path;
use std::time::Duration;

/// Live SQLite read-only qualification on a real database file, including real `interrupt_handle`
/// engine-level query cancellation (`SQLITE_INTERRUPT`) and fresh-reopen read-only re-verification.
pub fn qualify_sqlite_read_only(
    db_path: &Path,
    read_sql: &str,
    forbidden_write_sql: &str,
) -> Result<LiveQualificationEvidence, OrchestrationError> {
    let flags =
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = rusqlite::Connection::open_with_flags(db_path, flags).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.sqliteOpenRoFailed",
        )
    })?;
    let _ = conn.execute_batch("PRAGMA query_only = ON;");
    let version: String = conn
        .query_row("SELECT sqlite_version()", [], |r| r.get(0))
        .unwrap_or_else(|_| "unknown".into());
    let before: i64 = conn
        .query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| r.get(0))
        .unwrap_or(0);
    let read_ok = conn.query_row(read_sql, [], |r| r.get::<_, i64>(0)).is_ok();
    let write_res = conn.execute(forbidden_write_sql, []);
    let (write_rejected, write_error) = match write_res {
        Ok(_) => (false, "UNEXPECTED_WRITE_SUCCEEDED".into()),
        Err(e) => (true, e.to_string()),
    };
    let after: i64 = conn
        .query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| r.get(0))
        .unwrap_or(-1);
    let unchanged = before == after;

    // Real engine-level cancel probe: interrupt a heavy recursive CTE via SQLite interrupt handle.
    let interrupt = conn.get_interrupt_handle();
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(10));
        interrupt.interrupt();
    });
    let cancel_res: rusqlite::Result<i64> = conn.query_row(
        "WITH RECURSIVE cnt(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM cnt WHERE x < 50000000) SELECT SUM(x) FROM cnt",
        [],
        |r| r.get(0),
    );
    let _ = stopper.join();
    let cancel_verified = matches!(
        cancel_res,
        Err(rusqlite::Error::SqliteFailure(err, _))
            if err.code == rusqlite::ErrorCode::OperationInterrupted
    );
    drop(conn);

    // Real reconnect probe: open a fresh RO handle and confirm write is still rejected.
    let reconnect_verified = rusqlite::Connection::open_with_flags(db_path, flags)
        .map(|fresh| {
            let _ = fresh.execute_batch("PRAGMA query_only = ON;");
            fresh
                .query_row(read_sql, [], |r| r.get::<_, i64>(0))
                .is_ok()
                && fresh.execute(forbidden_write_sql, []).is_err()
        })
        .unwrap_or(false);

    let canonical_ep = std::fs::canonicalize(db_path)
        .unwrap_or_else(|_| db_path.to_path_buf())
        .to_string_lossy()
        .into_owned();
    let principal = "ro-handle".to_string();
    let fp = fingerprint_target("sqlite", &canonical_ep, &principal);
    let qual = DatabaseQualification::evaluate(
        "sqlite",
        version,
        true,
        read_ok && write_rejected && unchanged,
        cancel_verified && reconnect_verified,
    );
    Ok(LiveQualificationEvidence {
        qualification: qual,
        connector: "rusqlite-bundled".into(),
        principal,
        target_fingerprint: fp,
        read_succeeded: read_ok,
        write_rejected,
        write_error,
        before_snapshot: format!("sqlite_master_count={before}"),
        after_snapshot: format!("sqlite_master_count={after}"),
        cancel_verified,
        reconnect_verified,
    })
}

/// Live Redis ACL read-only qualification (§6.4, R3-09):
/// Verifies restricted ACL principal, `GET` read, `SET` NOPERM denial, before/after snapshot,
/// and fresh-connection ACL re-verification. Because Redis read-only ACL accounts do NOT have
/// server-side `CLIENT KILL` / query-cancel proof, `cancel_verified` stays `false` and
/// `freeform_query_allowed` remains CLOSED (`false`), permitting ONLY typed read commands!
pub async fn qualify_redis_read_only(
    redis_url: &str,
    read_key: &str,
    forbidden_write_key: &str,
) -> Result<LiveQualificationEvidence, OrchestrationError> {
    let client = redis::Client::open(redis_url).map_err(|_| {
        OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidRedisUrl")
    })?;
    let mut con = client
        .get_multiplexed_async_connection()
        .await
        .map_err(|_| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                true,
                "orch.error.redisConnectFailed",
            )
        })?;
    let info: String = redis::cmd("INFO")
        .arg("server")
        .query_async(&mut con)
        .await
        .unwrap_or_default();
    let version = info
        .lines()
        .find_map(|l| l.strip_prefix("redis_version:"))
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "unknown".into());
    let principal: String = redis::cmd("ACL")
        .arg("WHOAMI")
        .query_async(&mut con)
        .await
        .unwrap_or_else(|_| "unknown".into());
    let before_val: Option<String> = redis::cmd("GET")
        .arg(read_key)
        .query_async(&mut con)
        .await
        .unwrap_or(None);
    let read_succeeded = before_val.is_some();
    let write_res: redis::RedisResult<String> = redis::cmd("SET")
        .arg(forbidden_write_key)
        .arg("must-be-denied")
        .query_async(&mut con)
        .await;
    let (write_rejected, write_error) = match write_res {
        Ok(ok) => (false, format!("UNEXPECTED_OK:{ok}")),
        Err(e) => (true, e.to_string()),
    };
    let check_forbidden: Option<String> = redis::cmd("GET")
        .arg(forbidden_write_key)
        .query_async(&mut con)
        .await
        .unwrap_or(None);
    let after_val: Option<String> = redis::cmd("GET")
        .arg(read_key)
        .query_async(&mut con)
        .await
        .unwrap_or(None);
    let unchanged = before_val == after_val && check_forbidden.is_none();
    drop(con);

    // R3-09: Client task abort does NOT prove Redis server-side command cancellation; keep
    // `cancel_verified = false` so Redis general/freeform exec stays locked off (§6.4).
    let cancel_verified = false;

    let reconnect_verified = match client.get_multiplexed_async_connection().await {
        Ok(mut fresh) => {
            let who: String = redis::cmd("ACL")
                .arg("WHOAMI")
                .query_async(&mut fresh)
                .await
                .unwrap_or_default();
            let retry_set: redis::RedisResult<String> = redis::cmd("SET")
                .arg(forbidden_write_key)
                .arg("must-still-deny")
                .query_async(&mut fresh)
                .await;
            who == principal && retry_set.is_err()
        }
        Err(_) => false,
    };

    let ro_account = principal != "default" && !principal.is_empty();
    let fp = fingerprint_target("redis", &sanitize_url_endpoint(redis_url), &principal);
    let qual = DatabaseQualification::evaluate(
        "redis",
        version,
        ro_account,
        read_succeeded && write_rejected && unchanged,
        cancel_verified && reconnect_verified,
    );
    Ok(LiveQualificationEvidence {
        qualification: qual,
        connector: "redis-rs-1.2".into(),
        principal,
        target_fingerprint: fp,
        read_succeeded,
        write_rejected,
        write_error,
        before_snapshot: format!("{read_key}={before_val:?}"),
        after_snapshot: format!("{read_key}={after_val:?},forbidden={check_forbidden:?}"),
        cancel_verified,
        reconnect_verified,
    })
}

#[allow(clippy::too_many_arguments)]
fn finalize_sql_evidence(
    engine: &str,
    connector: &str,
    url: &str,
    version: String,
    principal: String,
    before: usize,
    after: usize,
    write_rejected: bool,
    write_error: String,
    cancel_verified: bool,
    reconnect_verified: bool,
) -> LiveQualificationEvidence {
    let read_succeeded = before > 0;
    let unchanged = before == after;
    let fp = fingerprint_target(engine, &sanitize_url_endpoint(url), &principal);
    let qual = DatabaseQualification::evaluate(
        engine,
        version,
        true,
        read_succeeded && write_rejected && unchanged,
        cancel_verified && reconnect_verified,
    );
    LiveQualificationEvidence {
        qualification: qual,
        connector: connector.into(),
        principal,
        target_fingerprint: fp,
        read_succeeded,
        write_rejected,
        write_error,
        before_snapshot: format!("rows={before}"),
        after_snapshot: format!("rows={after}"),
        cancel_verified,
        reconnect_verified,
    }
}

/// Live MySQL/MariaDB dedicated read-only session qualification with REAL server-side `KILL QUERY`
/// cancellation and server `INFORMATION_SCHEMA.PROCESSLIST` confirmation (R3-09 / CR-08).
pub async fn qualify_mysql_read_only(
    mysql_url: &str,
    read_sql: &str,
    forbidden_write_sql: &str,
) -> Result<LiveQualificationEvidence, OrchestrationError> {
    use sqlx_core::connection::Connection as _;
    use sqlx_core::executor::Executor as _;
    use sqlx_core::row::Row as _;

    let mut conn = sqlx_mysql::MySqlConnection::connect(mysql_url)
        .await
        .map_err(|_| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                true,
                "orch.error.mysqlConnectFailed",
            )
        })?;
    conn.execute("SET SESSION TRANSACTION READ ONLY")
        .await
        .map_err(|_| {
            OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.mysqlRoSessionFailed",
            )
        })?;
    let version = sqlx_core::query::query("SELECT VERSION()")
        .fetch_one(&mut conn)
        .await
        .ok()
        .and_then(|r| r.try_get::<String, _>(0).ok())
        .unwrap_or_else(|| "unknown".into());
    let principal = sqlx_core::query::query("SELECT CURRENT_USER()")
        .fetch_one(&mut conn)
        .await
        .ok()
        .and_then(|r| r.try_get::<String, _>(0).ok())
        .unwrap_or_else(|| "unknown".into());
    let conn_id: Option<u64> = sqlx_core::query::query("SELECT CONNECTION_ID()")
        .fetch_one(&mut conn)
        .await
        .ok()
        .and_then(|r| {
            r.try_get::<u64, _>(0)
                .ok()
                .or_else(|| r.try_get::<i64, _>(0).ok().map(|v| v as u64))
        });

    let before = sqlx_core::query::query(sqlx_core::sql_str::AssertSqlSafe(read_sql.to_string()))
        .fetch_all(&mut conn)
        .await
        .map(|r| r.len())
        .unwrap_or(0);
    let (write_rejected, write_error) = match sqlx_core::query::query(
        sqlx_core::sql_str::AssertSqlSafe(forbidden_write_sql.to_string()),
    )
    .execute(&mut conn)
    .await
    {
        Ok(_) => (false, "UNEXPECTED_WRITE_SUCCEEDED".into()),
        Err(e) => (true, e.to_string()),
    };
    let after = sqlx_core::query::query(sqlx_core::sql_str::AssertSqlSafe(read_sql.to_string()))
        .fetch_all(&mut conn)
        .await
        .map(|r| r.len())
        .unwrap_or(usize::MAX);

    // R3-09: Real server-side `KILL QUERY <conn_id>` + PROCESSLIST confirmation!
    let mut cancel_verified = false;
    if let Some(cid) = conn_id {
        if let Ok(mut ctrl) = sqlx_mysql::MySqlConnection::connect(mysql_url).await {
            let started = std::time::Instant::now();
            let killer = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(80)).await;
                let kill_ok = ctrl
                    .execute(sqlx_core::sql_str::AssertSqlSafe(format!(
                        "KILL QUERY {cid}"
                    )))
                    .await
                    .is_ok();
                tokio::time::sleep(Duration::from_millis(40)).await;
                let active_sleep: i64 = sqlx_core::query::query(
                    "SELECT COUNT(*) FROM INFORMATION_SCHEMA.PROCESSLIST WHERE ID = ? AND INFO LIKE '%SLEEP%'",
                )
                .bind(cid)
                .fetch_one(&mut ctrl)
                .await
                .ok()
                .and_then(|r| r.try_get::<i64, _>(0).ok())
                .unwrap_or(-1);
                let _ = ctrl.close().await;
                (kill_ok, active_sleep == 0)
            });
            let sleep_res = sqlx_core::query::query("SELECT SLEEP(10)")
                .fetch_one(&mut conn)
                .await;
            let elapsed = started.elapsed();
            let (kill_ok, server_stopped) = killer.await.unwrap_or((false, false));
            // MySQL/MariaDB returns `SLEEP() == 1` (interrupted) or error 1317 well before 10s!
            let query_interrupted = match sleep_res {
                Ok(row) => row
                    .try_get::<i64, _>(0)
                    .map(|v| v == 1)
                    .or_else(|_| row.try_get::<u64, _>(0).map(|v| v == 1))
                    .unwrap_or(false),
                Err(_) => true,
            };
            cancel_verified =
                kill_ok && server_stopped && query_interrupted && elapsed < Duration::from_secs(5);
        }
    }
    let _ = conn.close().await;

    let reconnect_verified = match sqlx_mysql::MySqlConnection::connect(mysql_url).await {
        Ok(mut fresh) => {
            let ro_ok = fresh
                .execute("SET SESSION TRANSACTION READ ONLY")
                .await
                .is_ok();
            let who = sqlx_core::query::query("SELECT CURRENT_USER()")
                .fetch_one(&mut fresh)
                .await
                .ok()
                .and_then(|r| r.try_get::<String, _>(0).ok())
                .unwrap_or_default();
            let denies = sqlx_core::query::query(sqlx_core::sql_str::AssertSqlSafe(
                forbidden_write_sql.to_string(),
            ))
            .execute(&mut fresh)
            .await
            .is_err();
            let _ = fresh.close().await;
            ro_ok && who == principal && denies
        }
        Err(_) => false,
    };
    Ok(finalize_sql_evidence(
        "mysql",
        "sqlx-mysql-0.9",
        mysql_url,
        version,
        principal,
        before,
        after,
        write_rejected,
        write_error,
        cancel_verified,
        reconnect_verified,
    ))
}

/// Live PostgreSQL dedicated read-only session qualification with REAL server-side
/// `pg_cancel_backend(pid)` cancellation, SQLSTATE `57014` verification, and `pg_stat_activity`
/// server-side stop confirmation (R3-09 / CR-08).
pub async fn qualify_postgres_read_only(
    pg_url: &str,
    read_sql: &str,
    forbidden_write_sql: &str,
) -> Result<LiveQualificationEvidence, OrchestrationError> {
    use sqlx_core::connection::Connection as _;
    use sqlx_core::executor::Executor as _;
    use sqlx_core::row::Row as _;

    let mut conn = sqlx_postgres::PgConnection::connect(pg_url)
        .await
        .map_err(|_| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                true,
                "orch.error.postgresConnectFailed",
            )
        })?;
    conn.execute("SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY")
        .await
        .map_err(|_| {
            OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.postgresRoSessionFailed",
            )
        })?;
    let version = sqlx_core::query::query("SELECT version()")
        .fetch_one(&mut conn)
        .await
        .ok()
        .and_then(|r| r.try_get::<String, _>(0).ok())
        .unwrap_or_else(|| "unknown".into());
    let principal = sqlx_core::query::query("SELECT current_user::text")
        .fetch_one(&mut conn)
        .await
        .ok()
        .and_then(|r| r.try_get::<String, _>(0).ok())
        .unwrap_or_else(|| "unknown".into());
    let backend_pid: Option<i32> = sqlx_core::query::query("SELECT pg_backend_pid()")
        .fetch_one(&mut conn)
        .await
        .ok()
        .and_then(|r| r.try_get::<i32, _>(0).ok());

    let before = sqlx_core::query::query(sqlx_core::sql_str::AssertSqlSafe(read_sql.to_string()))
        .fetch_all(&mut conn)
        .await
        .map(|r| r.len())
        .unwrap_or(0);
    let (write_rejected, write_error) = match sqlx_core::query::query(
        sqlx_core::sql_str::AssertSqlSafe(forbidden_write_sql.to_string()),
    )
    .execute(&mut conn)
    .await
    {
        Ok(_) => (false, "UNEXPECTED_WRITE_SUCCEEDED".into()),
        Err(e) => (true, e.to_string()),
    };
    let after = sqlx_core::query::query(sqlx_core::sql_str::AssertSqlSafe(read_sql.to_string()))
        .fetch_all(&mut conn)
        .await
        .map(|r| r.len())
        .unwrap_or(usize::MAX);

    // R3-09: Real server-side `pg_cancel_backend(pid)` + SQLSTATE 57014 + `pg_stat_activity` check!
    let mut cancel_verified = false;
    if let Some(pid) = backend_pid {
        if let Ok(mut ctrl) = sqlx_postgres::PgConnection::connect(pg_url).await {
            let started = std::time::Instant::now();
            let canceller = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(80)).await;
                let signaled = sqlx_core::query::query("SELECT pg_cancel_backend($1)")
                    .bind(pid)
                    .fetch_one(&mut ctrl)
                    .await
                    .ok()
                    .and_then(|r| r.try_get::<bool, _>(0).ok())
                    .unwrap_or(false);
                tokio::time::sleep(Duration::from_millis(40)).await;
                let still_running: i64 = sqlx_core::query::query(
                    "SELECT COUNT(*) FROM pg_stat_activity WHERE pid = $1 AND state = 'active' AND query LIKE '%pg_sleep%'",
                )
                .bind(pid)
                .fetch_one(&mut ctrl)
                .await
                .ok()
                .and_then(|r| r.try_get::<i64, _>(0).ok())
                .unwrap_or(-1);
                let _ = ctrl.close().await;
                (signaled, still_running == 0)
            });
            let sleep_res = sqlx_core::query::query("SELECT pg_sleep(10)")
                .fetch_one(&mut conn)
                .await;
            let elapsed = started.elapsed();
            let (signaled, server_stopped) = canceller.await.unwrap_or((false, false));
            let cancelled_err = match sleep_res {
                Err(sqlx_core::Error::Database(db_err)) => {
                    db_err.code().as_deref() == Some("57014")
                }
                _ => false,
            };
            cancel_verified =
                signaled && server_stopped && cancelled_err && elapsed < Duration::from_secs(5);
        }
    }
    let _ = conn.close().await;

    let reconnect_verified = match sqlx_postgres::PgConnection::connect(pg_url).await {
        Ok(mut fresh) => {
            let ro_ok = fresh
                .execute("SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY")
                .await
                .is_ok();
            let who = sqlx_core::query::query("SELECT current_user::text")
                .fetch_one(&mut fresh)
                .await
                .ok()
                .and_then(|r| r.try_get::<String, _>(0).ok())
                .unwrap_or_default();
            let denies = sqlx_core::query::query(sqlx_core::sql_str::AssertSqlSafe(
                forbidden_write_sql.to_string(),
            ))
            .execute(&mut fresh)
            .await
            .is_err();
            let _ = fresh.close().await;
            ro_ok && who == principal && denies
        }
        Err(_) => false,
    };
    Ok(finalize_sql_evidence(
        "postgres",
        "sqlx-postgres-0.9",
        pg_url,
        version,
        principal,
        before,
        after,
        write_rejected,
        write_error,
        cancel_verified,
        reconnect_verified,
    ))
}
