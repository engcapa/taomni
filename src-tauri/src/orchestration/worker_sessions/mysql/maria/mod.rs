//! Only the registered MariaDB 10.11 information schema projection.
//! No caller can supply SQL, a thread, an endpoint, or a table name.
use super::{
    Channel, Failure, MySqlConnection, MySqlRow, Phase, Projection, Result, Review, Target,
    category, current, query, rollback, watch_query,
};
use crate::orchestration::worker_sessions::mariadb::{Observation, approved};
use Failure::*;
use authority::{Identity, begin, verify};
use sqlx_core::{executor::Executor, row::Row, sql_str::AssertSqlSafe};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

mod authority;

// The administrator reserves a per-object random UUID in a strictly shaped
// table comment. Only its digest is registered or compared. Never return
// comments, defaults, expressions, samples, constraints, or offending text.
const METADATA: &str = r#"SELECT c.COLUMN_NAME,c.DATA_TYPE,c.IS_NULLABLE
FROM information_schema.COLUMNS c
JOIN information_schema.TABLES t ON BINARY t.TABLE_SCHEMA=BINARY c.TABLE_SCHEMA
  AND BINARY t.TABLE_NAME=BINARY c.TABLE_NAME
WHERE BINARY t.TABLE_SCHEMA=BINARY ? AND BINARY t.TABLE_NAME=BINARY ?
  AND t.TABLE_TYPE='BASE TABLE' AND t.ENGINE='InnoDB'
  AND UNIX_TIMESTAMP(t.CREATE_TIME)=?
  AND LENGTH(t.TABLE_COMMENT)=52
  AND BINARY t.TABLE_COMMENT REGEXP '^taomni-maria-v1:[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$'
  AND BINARY LOWER(SHA2(t.TABLE_COMMENT,256))=BINARY ?
  AND EXISTS(SELECT 1 FROM information_schema.PARTITIONS p
    WHERE BINARY p.TABLE_SCHEMA=BINARY t.TABLE_SCHEMA AND BINARY p.TABLE_NAME=BINARY t.TABLE_NAME
    AND p.PARTITION_NAME IS NULL AND p.SUBPARTITION_NAME IS NULL)
  AND c.IS_GENERATED='NEVER' AND c.EXTRA IN ('','auto_increment')
  AND BINARY c.COLUMN_NAME IN "#;

fn statement(count: usize, marker: Uuid) -> Result<AssertSqlSafe<String>> {
    if !(1..=32).contains(&count) {
        return Err(Permissions);
    }
    let placeholders = vec!["?"; count].join(",");
    Ok(AssertSqlSafe(format!(
        "{METADATA}({placeholders}) AND '{marker}'='{marker}' LIMIT 33"
    )))
}

// In MariaDB the active query itself has an ID. A connection that moves
// on to another statement is not a valid cancellation target.
const CURRENT: &str = "SELECT CAST(QUERY_ID AS UNSIGNED) FROM information_schema.PROCESSLIST
    WHERE ID=? AND BINARY USER=BINARY ? AND BINARY DB=BINARY ?
    AND COMMAND IN ('Query','Execute') AND QUERY_ID>0 AND LOCATE(?,INFO)>0 LIMIT 2";

async fn interrupt(review: &Review, original: &Identity, marker: Uuid) -> Result<()> {
    let mut control = Channel::open(review, Phase::Control).await?;
    let proof = begin(&mut control.conn, review, false).await?;
    if !original.control(&proof) {
        return Err(Unconfirmed);
    }
    let target = &review.remote()?.source.target;
    current(review, Phase::Control)?;
    let rows = super::admission::pending(
        review,
        Phase::Control,
        query(CURRENT)
            .bind(original.thread)
            .bind(&target.principal)
            .bind(&target.database)
            .bind(marker.to_string())
            .fetch_all(&mut control.conn),
    )
    .await?
    .map_err(|_| Unconfirmed)?;
    let [one] = rows.as_slice() else {
        return Err(Unconfirmed);
    };
    let id = one.try_get::<u64, _>(0).map_err(|_| Unconfirmed)?;
    if id == 0 {
        return Err(Unconfirmed);
    }
    current(review, Phase::Control)?;
    super::admission::pending(
        review,
        Phase::Control,
        control
            .conn
            .execute(AssertSqlSafe(format!("KILL QUERY ID {id}"))),
    )
    .await?
    .map_err(|_| Unconfirmed)?;
    control.close().await
}

type Extracted = Vec<(String, &'static str, bool)>;

fn decode(target: &Target, values: Vec<(String, String, String)>) -> Result<Extracted> {
    approved(target)?;
    if values.len() != target.columns.len() {
        return Err(Permissions);
    }
    let mut names = BTreeMap::new();
    for (name, ty, nullability) in values {
        let nullable = match nullability.as_str() {
            "YES" => true,
            "NO" => false,
            _ => return Err(Failed),
        };
        let kind = category(&ty)?;
        // MariaDB JSON is a text alias. Do not promise MySQL JSON semantics.
        if kind == "json" || names.insert(name, (kind, nullable)).is_some() {
            return Err(Failed);
        }
    }
    target
        .columns
        .iter()
        .map(|name| {
            let (kind, nullable) = names.remove(name).ok_or(Permissions)?;
            Ok((name.clone(), kind, nullable))
        })
        .collect()
}

async fn columns(
    conn: &mut MySqlConnection,
    review: &Review,
    original: &Identity,
    stop: &CancellationToken,
) -> Result<Extracted> {
    let target = &review.remote()?.source.target;
    let pin = approved(target)?;
    let marker = Uuid::new_v4();
    let mut cmd = query(statement(target.columns.len(), marker)?)
        .bind(&target.database)
        .bind(&target.table)
        .bind(pin.created_unix)
        .bind(&pin.table_tag_sha256);
    for column in &target.columns {
        cmd = cmd.bind(column);
    }
    let rows = watch_query(
        review,
        stop,
        cmd.fetch_all(conn),
        interrupt(review, original, marker),
    )
    .await?;
    if stop.is_cancelled() {
        return Err(Revoked);
    }
    current(review, Phase::Read)?;
    decode(
        target,
        rows.into_iter()
            .map(|row: MySqlRow| {
                if row.len() != 3 {
                    return Err(Failed);
                }
                Ok((
                    row.try_get(0).map_err(|_| Failed)?,
                    row.try_get(1).map_err(|_| Failed)?,
                    row.try_get(2).map_err(|_| Failed)?,
                ))
            })
            .collect::<Result<Vec<_>>>()?,
    )
}

async fn recheck(
    conn: &mut MySqlConnection,
    review: &Review,
    original: &Identity,
    stop: &CancellationToken,
) -> Result<()> {
    let proof = tokio::select! {
        biased;
        _ = stop.cancelled()=>return Err(Unconfirmed),
        result=timeout(Duration::from_secs(4),verify(conn,review,true))=>result.map_err(|_|Unconfirmed)??,
    };
    if &proof != original {
        return Err(Permissions);
    }
    Ok(())
}

pub(in super::super) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> Result<Projection> {
    let target = &review.remote()?.source.target;
    approved(target)?;
    let mut channel = tokio::select! {
        biased;
        _=stop.cancelled()=>return Err(Revoked),
        result=timeout(Duration::from_secs(8),Channel::open(&review, Phase::Read))=>result.map_err(|_|Unconfirmed)??,
    };
    let identity = tokio::select! {
        biased;
        _=stop.cancelled()=>return Err(Unconfirmed),
        result=timeout(Duration::from_secs(5),begin(&mut channel.conn,&review,true))=>result.map_err(|_|Unconfirmed)??,
    };
    let result = async {
        let first = columns(&mut channel.conn, &review, &identity, &stop).await?;
        recheck(&mut channel.conn, &review, &identity, &stop).await?;
        let current = columns(&mut channel.conn, &review, &identity, &stop).await?;
        if first != current {
            return Err(Permissions);
        }
        recheck(&mut channel.conn, &review, &identity, &stop).await?;
        Observation::checked(&review.token, target, current)
    }
    .await;
    rollback(channel).await?;
    if stop.is_cancelled() && result.is_ok() {
        return Err(Revoked);
    }
    let projection = result?;
    current(&review, Phase::Read)?;
    Ok(Projection::MariaColumns(projection))
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(in super::super) async fn check_cancel(
    review: &Review,
    stop: CancellationToken,
    interrupt: impl FnOnce() + Send + 'static,
) {
    tests::cancel_on_fixture(review, stop, interrupt).await;
}
