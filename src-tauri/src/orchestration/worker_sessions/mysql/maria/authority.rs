//! A MariaDB login must hold one column-only SELECT and nothing through
//! implicit PUBLIC grants or roles. Do not reuse MySQL's authority query.
use super::{Failure::*, MySqlConnection, Result, Review, Target, approved, query};
use futures::TryStreamExt;
use sqlx_core::{executor::Executor, row::Row};
use std::collections::BTreeSet;
use zeroize::Zeroizing;

const SESSION: &str = "SET SESSION tx_read_only=1, max_statement_time=3, lock_wait_timeout=2,
    innodb_lock_wait_timeout=2, time_zone='+00:00', sql_quote_show_create=1";

const PROOF: &str = r#"SELECT CAST(CONNECTION_ID() AS UNSIGNED),
    CAST((BINARY CURRENT_USER()=BINARY ? AND BINARY DATABASE()=BINARY ?
    AND CURRENT_ROLE() IS NULL AND BINARY @@version=BINARY ?
    AND @@GLOBAL.server_id=? AND LENGTH(@@GLOBAL.server_uid) BETWEEN 16 AND 96
    AND BINARY LOWER(SHA2(@@GLOBAL.server_uid,256))=BINARY ?
    AND @@SESSION.tx_read_only=1 AND @@SESSION.max_statement_time=3
    AND @@SESSION.in_transaction=? AND @@SESSION.lock_wait_timeout=2
    AND @@SESSION.innodb_lock_wait_timeout=2 AND @@SESSION.time_zone='+00:00'
    AND EXISTS(SELECT 1 FROM information_schema.SESSION_STATUS
      WHERE VARIABLE_NAME='SSL_CIPHER' AND LENGTH(VARIABLE_VALUE)>0)) AS UNSIGNED)"#;

#[derive(PartialEq, Eq)]
pub(super) struct Identity {
    pub(super) thread: u64,
    target: String,
}
impl Identity {
    pub(super) fn control(&self, other: &Self) -> bool {
        self.thread != 0
            && other.thread != 0
            && self.thread != other.thread
            && self.target == other.target
    }
}

#[derive(Default)]
struct Grants {
    usage: bool,
    projection: bool,
}

impl Grants {
    fn record(&mut self, t: &Target, rule: &str) -> Result<()> {
        if rule.len() > 8192 {
            return Err(Permissions);
        }
        let who = format!(" TO `{}`@`{}`", t.principal, approved(t)?.account_host);
        if let Some(detail) = rule
            .strip_prefix(&format!("GRANT USAGE ON *.*{who}"))
            .and_then(|s| s.strip_suffix(" REQUIRE SSL"))
        {
            if self.usage {
                return Err(Permissions);
            }
            // Some 10.11 releases include the account's opaque authentication
            // string on SHOW GRANTS. Validate only its envelope, then discard it.
            if !detail.is_empty()
                && !detail
                    .strip_prefix(" IDENTIFIED BY PASSWORD '*")
                    .and_then(|s| s.strip_suffix('\''))
                    .is_some_and(|v| v.len() == 40 && v.bytes().all(|c| c.is_ascii_hexdigit()))
            {
                return Err(Permissions);
            }
            self.usage = true;
            return Ok(());
        }
        if self.projection {
            return Err(Permissions);
        }
        let suffix = format!(") ON `{}`.`{}`{who}", t.database, t.table);
        let names = rule
            .strip_prefix("GRANT SELECT (")
            .and_then(|v| v.strip_suffix(&suffix))
            .ok_or(Permissions)?;
        let mut remaining = t
            .columns
            .iter()
            .map(|s| s.as_str())
            .collect::<BTreeSet<_>>();
        for entry in names.split(',') {
            let name = entry
                .trim()
                .strip_prefix('`')
                .and_then(|v| v.strip_suffix('`'))
                .ok_or(Permissions)?;
            if !remaining.remove(name) {
                return Err(Permissions);
            }
        }
        if !remaining.is_empty() {
            return Err(Permissions);
        }
        self.projection = true;
        Ok(())
    }
    fn complete(self, public: bool) -> Result<()> {
        if self.usage && self.projection && !public {
            Ok(())
        } else {
            Err(Permissions)
        }
    }
}

pub(super) async fn begin(
    conn: &mut MySqlConnection,
    review: &Review,
    transaction: bool,
) -> Result<Identity> {
    let phase = if transaction {
        super::Phase::Read
    } else {
        super::Phase::Control
    };
    super::current(review, phase)?;
    conn.execute(SESSION).await.map_err(|_| Failed)?;
    if transaction {
        super::current(review, phase)?;
        conn.execute("START TRANSACTION READ ONLY")
            .await
            .map_err(|_| Failed)?;
    }
    verify(conn, review, transaction).await
}

pub(super) async fn verify(
    conn: &mut MySqlConnection,
    review: &Review,
    transaction: bool,
) -> Result<Identity> {
    let phase = if transaction {
        super::Phase::Read
    } else {
        super::Phase::Control
    };
    super::current(review, phase)?;
    let t = &review.remote()?.source.target;
    let pin = approved(t)?;
    let row = query(PROOF)
        .bind(format!("{}@{}", t.principal, pin.account_host))
        .bind(&t.database)
        .bind(&pin.server_version)
        .bind(u64::from(pin.server_id))
        .bind(&pin.server_uid_sha256)
        .bind(if transaction { 1_u64 } else { 0_u64 })
        .fetch_one(&mut *conn)
        .await
        .map_err(|_| Permissions)?;
    let thread = row.try_get::<u64, _>(0).map_err(|_| Permissions)?;
    if row.len() != 2 || thread == 0 || row.try_get::<u64, _>(1).map_err(|_| Permissions)? != 1 {
        return Err(Permissions);
    }
    super::current(review, phase)?;
    let mut grants = Grants::default();
    {
        let mut rows = conn.fetch("SHOW GRANTS");
        while let Some(row) = rows.try_next().await.map_err(|_| Permissions)? {
            if row.len() != 1 {
                return Err(Permissions);
            }
            let grant = Zeroizing::new(row.try_get::<String, _>(0).map_err(|_| Permissions)?);
            grants.record(t, &grant)?;
        }
    }
    super::current(review, phase)?;
    let public = conn
        .fetch("SHOW GRANTS FOR PUBLIC")
        .try_next()
        .await
        .map_err(|_| Permissions)?
        .is_some();
    grants.complete(public)?;
    super::current(review, phase)?;
    Ok(Identity {
        thread,
        target: t.digest(),
    })
}

#[cfg(test)]
#[path = "grant_tests.rs"]
mod tests;
