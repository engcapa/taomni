//! MySQL 8.0/8.4. Only the TLS transport is shared with the independent MariaDB path. All identifiers
//! are bound parameters. Never accept SQL or a connection ID from a caller.
use super::{Failure, Projection, Review, catalog::Target, metadata::Column};
use Failure::*;
use sha2::{Digest, Sha256};
use sqlx_core::{executor::Executor, query::query, row::Row, sql_str::AssertSqlSafe};
use sqlx_mysql::{MySqlConnection, MySqlDatabaseError, MySqlRow};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

mod admission;
use super::mysql_receipt::Phase;
use admission::current;
mod identity;
mod indexes;
mod maria;
#[cfg(test)]
pub(super) use maria::check_cancel as check_maria_cancel;
pub(super) use maria::read as read_mariadb;
mod transport;
use identity::{Identity, authorize};
use transport::Channel;
type Result<T> = std::result::Result<T, Failure>;

const ROOT: &str = "TAOMNI_ORCH_MYSQL_CA_PEM";
fn trusted_root(t: &Target) -> Result<Option<Vec<u8>>> {
    if t.engine == super::Engine::Mariadb {
        let pin = super::mariadb::approved(t)?;
        let raw = std::env::var("TAOMNI_ORCH_MARIADB_CA_PEM").map_err(|_| Failed)?;
        return root_pem(&raw, &pin.root_sha256).map(Some);
    }
    let pin = t.mysql.as_ref().ok_or(Failed)?;
    let Some(expected) = &pin.root_sha256 else {
        return Ok(None);
    };
    let raw = std::env::var(ROOT).map_err(|_| Failed)?;
    root_pem(&raw, expected).map(Some)
}
fn root_pem(raw: &str, expected: &str) -> Result<Vec<u8>> {
    if raw.len() > 32 * 1024
        || !raw.starts_with("-----BEGIN CERTIFICATE-----")
        || !raw.trim_end().ends_with("-----END CERTIFICATE-----")
        || raw.matches("-----BEGIN").count() != 1
        || hex::encode(Sha256::digest(raw.as_bytes())) != expected
    {
        return Err(Failed);
    }
    Ok(raw.as_bytes().to_vec())
}

fn category(ty: &str) -> Result<&'static str> {
    match ty {
        "tinyint" | "smallint" | "mediumint" | "int" | "bigint" => Ok("integer"),
        "decimal" | "float" | "double" => Ok("number"),
        "text" | "varchar" | "char" | "mediumtext" | "tinytext" | "longtext" => Ok("text"),
        "binary" | "varbinary" | "tinyblob" | "blob" | "mediumblob" | "longblob" => Ok("binary"),
        "date" | "datetime" | "time" | "timestamp" | "year" => Ok("temporal"),
        "json" => Ok("json"),
        _ => Err(Failed),
    }
}

fn project(rows: Vec<MySqlRow>, target: &Target) -> Result<Projection> {
    if rows.len() != target.columns.len() || rows.is_empty() || rows.len() > 128 {
        return Err(Failed);
    }
    let mut index = BTreeMap::new();
    for row in rows {
        if row.len() != 3 {
            return Err(Failed);
        }
        let name: String = row.try_get(0).map_err(|_| Failed)?;
        let ty: String = row.try_get(1).map_err(|_| Failed)?;
        let null: String = row.try_get(2).map_err(|_| Failed)?;
        let nullable = match null.as_str() {
            "YES" => true,
            "NO" => false,
            _ => return Err(Failed),
        };
        if index.insert(name, (category(&ty)?, nullable)).is_some() {
            return Err(Failed);
        }
    }
    let columns = target
        .columns
        .iter()
        .map(|name| {
            let (category, nullable) = index.remove(name).ok_or(Failed)?;
            Column::checked(name, name.clone(), category, nullable)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Projection::Columns(columns))
}

const COLUMNS: &str = r#"SELECT c.COLUMN_NAME,c.DATA_TYPE,c.IS_NULLABLE
FROM information_schema.COLUMNS c INNER JOIN information_schema.TABLES t
ON t.TABLE_SCHEMA=c.TABLE_SCHEMA AND t.TABLE_NAME=c.TABLE_NAME
WHERE BINARY c.TABLE_SCHEMA=BINARY ? AND BINARY c.TABLE_NAME=BINARY ?
  AND t.TABLE_TYPE='BASE TABLE' AND t.ENGINE='InnoDB'
  AND c.GENERATION_EXPRESSION='' AND c.EXTRA NOT LIKE '%INVISIBLE%'
  AND c.COLUMN_NAME IN "#;

fn statement(size: usize, marker: uuid::Uuid) -> Result<AssertSqlSafe<String>> {
    if !(1..=128).contains(&size) {
        return Err(Failed);
    }
    let slots = vec!["?"; size].join(",");
    // Only generated placeholders and a locally generated UUID enter SQL.
    Ok(AssertSqlSafe(format!(
        "{COLUMNS}({slots}) AND '{marker}'='{marker}' LIMIT 129"
    )))
}

async fn cancel(review: &Review, original: &Identity, marker: uuid::Uuid) -> Result<()> {
    // Recheck the exact server, account, column grants and the active marker.
    // If the credentials are already revoked there is no second login.
    let mut ctl = Channel::open(review, Phase::Control).await?;
    let authoritative = authorize(&mut ctl.conn, review, Phase::Control).await?;
    if !original.same_server(&authoritative) {
        return Err(Unconfirmed);
    }
    let target = &review.remote()?.source.target;
    current(review, Phase::Control)?;
    let current_query = admission::pending(
        review,
        Phase::Control,
        query(
            "SELECT CAST(COUNT(*) AS UNSIGNED) FROM information_schema.PROCESSLIST
        WHERE ID=? AND USER=? AND DB=? AND COMMAND IN ('Execute','Query') AND LOCATE(?,INFO)>0",
        )
        .bind(original.connection)
        .bind(&target.principal)
        .bind(&target.database)
        .bind(marker.to_string())
        .fetch_one(&mut ctl.conn),
    )
    .await?
    .map_err(|_| Unconfirmed)?;
    if current_query
        .try_get::<u64, _>(0)
        .map_err(|_| Unconfirmed)?
        != 1
    {
        return Err(Unconfirmed);
    }
    current(review, Phase::Control)?;
    // MySQL accepts only a numeric thread identifier for KILL QUERY.
    admission::pending(
        review,
        Phase::Control,
        ctl.conn
            .execute(AssertSqlSafe(format!("KILL QUERY {}", original.connection))),
    )
    .await?
    .map_err(|_| Unconfirmed)?;
    ctl.close().await
}

async fn read_query(
    review: &Review,
    identity: &Identity,
    stop: &CancellationToken,
    marker: uuid::Uuid,
    future: impl std::future::Future<
        Output = std::result::Result<Vec<MySqlRow>, sqlx_core::error::Error>,
    >,
) -> Result<Vec<MySqlRow>> {
    watch_query(review, stop, future, cancel(review, identity, marker)).await
}

// The transport deadline and positive cancellation receipt are identical.
// Each product provides its own independent control and authority protocol.
async fn watch_query(
    review: &Review,
    stop: &CancellationToken,
    future: impl std::future::Future<
        Output = std::result::Result<Vec<MySqlRow>, sqlx_core::error::Error>,
    >,
    control: impl std::future::Future<Output = Result<()>>,
) -> Result<Vec<MySqlRow>> {
    if stop.is_cancelled() {
        return Err(Revoked);
    }
    current(review, Phase::Read)?;
    tokio::pin!(future);
    tokio::select! {
        biased;
        _=stop.cancelled()=>{},
        outcome=&mut future=>return outcome.map_err(|_|Failed),
        _=tokio::time::sleep(Duration::from_secs(4))=>{},
    }
    // Do not poll the control future for a watchdog timeout, Vault lock
    // or ordinary token signal. Those are not owner decisions to log in.
    let sent = stop.is_cancelled()
        && current(review, Phase::Control).is_ok()
        && matches!(timeout(Duration::from_secs(2), control).await, Ok(Ok(())));
    match timeout(Duration::from_secs(2), future).await {
        Ok(Err(e))
            if sent
                && e.as_database_error()
                    .and_then(|err| err.try_downcast_ref::<MySqlDatabaseError>())
                    .is_some_and(|db| db.number() == 1317) =>
        {
            Err(Cancelled)
        }
        Ok(Ok(_)) => Err(Revoked),
        _ => Err(Unconfirmed),
    }
}

async fn begin(conn: &mut MySqlConnection, review: &Review) -> Result<Identity> {
    let identity = authorize(conn, review, Phase::Read).await?;
    current(review, Phase::Read)?;
    conn.execute("START TRANSACTION READ ONLY")
        .await
        .map_err(|_| Failed)?;
    Ok(identity)
}

async fn rollback(mut channel: Channel) -> Result<()> {
    timeout(Duration::from_secs(2), channel.conn.execute("ROLLBACK"))
        .await
        .map_err(|_| Unconfirmed)?
        .map_err(|_| Unconfirmed)?;
    channel.close().await
}

pub(super) async fn read(review: Arc<Review>, stop: CancellationToken) -> Result<Projection> {
    let target = &review.remote()?.source.target;
    let marker = uuid::Uuid::new_v4();
    let sql = statement(target.columns.len(), marker)?;
    let mut channel = tokio::select! {
        biased;
        _=stop.cancelled()=>return Err(Revoked),
        result=timeout(Duration::from_secs(8),Channel::open(&review, Phase::Read))=>result.map_err(|_|Unconfirmed)??,
    };
    let identity = tokio::select! {
        biased;
        _=stop.cancelled()=>return Err(Unconfirmed),
        result=timeout(Duration::from_secs(5),begin(&mut channel.conn,&review))=>result.map_err(|_|Unconfirmed)??,
    };
    let mut request = query(sql).bind(&target.database).bind(&target.table);
    for name in &target.columns {
        request = request.bind(name)
    }
    let rows = read_query(
        &review,
        &identity,
        &stop,
        marker,
        request.fetch_all(&mut channel.conn),
    )
    .await;
    let result = async {
        let columns = project(rows?, target)?;
        if review.access.scope != super::Scope::MysqlIndexes {
            return Ok(columns);
        }
        indexes::inspect(&mut channel.conn, &review, &identity, target, &stop).await
    }
    .await;
    rollback(channel).await?;
    let projected = result?;
    if stop.is_cancelled() {
        return Err(Revoked);
    }
    current(&review, Phase::Read)?;
    Ok(projected)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) fn entry() -> serde_json::Value {
    tests::entry()
}

#[cfg(test)]
pub(super) async fn check_cancellation(
    review: &Review,
    stop: CancellationToken,
    interrupt: impl FnOnce() + Send + 'static,
) {
    tests::cancel_on_fixture(review, stop, interrupt).await;
}

#[cfg(test)]
pub(super) mod receipt_checks;
