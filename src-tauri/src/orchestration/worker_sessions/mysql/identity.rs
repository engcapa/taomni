//! MySQL 8 column-only grants. Deliberately reject table-wide SELECT,
//! proxy privileges, accounts with roles and unfamiliar grant syntax.
use super::{Failure::*, Phase, Result, Review, Target, current};
use sqlx_core::{executor::Executor, query::query, row::Row};
use sqlx_mysql::MySqlConnection;
use std::collections::BTreeSet;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Identity {
    pub connection: u64,
    principal: String,
    server: String,
    version: String,
}

impl Identity {
    pub(super) fn same_server(&self, other: &Self) -> bool {
        self.connection != other.connection
            && self.principal == other.principal
            && self.version == other.version
            && self.server == other.server
    }
}

fn grants(t: &Target, rows: &[String]) -> Result<()> {
    let pin = t.mysql.as_ref().ok_or(Failed)?;
    let who = format!(" TO `{}`@`{}`", t.principal, pin.account_host);
    let suffix = format!(") ON `{}`.`{}`{who}", t.database, t.table);
    let mut usage = false;
    let mut columns = false;
    for row in rows {
        if !usage && row == &format!("GRANT USAGE ON *.*{who}") {
            usage = true;
            continue;
        }
        if columns || row.len() > 12288 {
            return Err(Failed);
        }
        let names = row
            .strip_prefix("GRANT SELECT (")
            .and_then(|s| s.strip_suffix(&suffix))
            .ok_or(Failed)?;
        let mut expected: BTreeSet<&str> = t.columns.iter().map(String::as_str).collect();
        for item in names.split(',') {
            let item = item.trim();
            let name = item
                .strip_prefix('`')
                .and_then(|s| s.strip_suffix('`'))
                .unwrap_or(item);
            if !expected.remove(name) {
                return Err(Failed);
            }
        }
        if !expected.is_empty() {
            return Err(Failed);
        }
        columns = true;
    }
    if !usage || !columns {
        return Err(Failed);
    }
    Ok(())
}

pub(super) async fn authorize(
    conn: &mut MySqlConnection,
    review: &Review,
    phase: Phase,
) -> Result<Identity> {
    current(review, phase)?;
    conn.execute("SET SESSION transaction_read_only=1, max_execution_time=3000, lock_wait_timeout=2, innodb_lock_wait_timeout=2")
        .await.map_err(|_|Failed)?;
    verify(conn, review, phase).await
}

pub(super) async fn verify(
    conn: &mut MySqlConnection,
    review: &Review,
    phase: Phase,
) -> Result<Identity> {
    let t = &review.remote()?.source.target;
    let pin = t.mysql.as_ref().ok_or(Failed)?;
    current(review, phase)?;
    let row = query(
        "SELECT CAST(CONNECTION_ID() AS UNSIGNED), CURRENT_USER(), DATABASE(),
        @@server_uuid, @@version, CURRENT_ROLE(), CAST(@@session.transaction_read_only AS UNSIGNED),
        CAST(@@session.max_execution_time AS UNSIGNED)",
    )
    .fetch_one(&mut *conn)
    .await
    .map_err(|_| Failed)?;
    let identity = Identity {
        connection: row.try_get(0).map_err(|_| Failed)?,
        principal: row.try_get(1).map_err(|_| Failed)?,
        server: row.try_get(3).map_err(|_| Failed)?,
        version: row.try_get(4).map_err(|_| Failed)?,
    };
    if identity.connection == 0
        || identity.principal != format!("{}@{}", t.principal, pin.account_host)
        || identity.server != pin.server_uuid
        || identity.version != pin.server_version
        || row.try_get::<String, _>(2).map_err(|_| Failed)? != t.database
        || row.try_get::<String, _>(5).map_err(|_| Failed)? != "NONE"
        || row.try_get::<u64, _>(6).map_err(|_| Failed)? != 1
        || row.try_get::<u64, _>(7).map_err(|_| Failed)? != 3000
    {
        return Err(Failed);
    }
    // SHOW GRANTS includes mandatory roles. Do not use a privilege cache.
    current(review, phase)?;
    let rows = conn.fetch_all("SHOW GRANTS").await.map_err(|_| Failed)?;
    if rows.len() != 2 {
        return Err(Permissions);
    }
    let rules = rows
        .iter()
        .map(|row| row.try_get::<String, _>(0).map_err(|_| Failed))
        .collect::<Result<Vec<_>>>()?;
    grants(t, &rules).map_err(|_| Permissions)?;
    current(review, phase)?;
    Ok(identity)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r133_mysql_qualification_accepts_only_exact_column_grants() {
        let t: Target = serde_json::from_value(super::super::tests::entry()).unwrap();
        let usage = "GRANT USAGE ON *.* TO `shape_reader`@`127.0.0.1`".to_owned();
        let select="GRANT SELECT (`name`, `shape_id`) ON `geometry`.`shapes` TO `shape_reader`@`127.0.0.1`".to_owned();
        assert!(grants(&t, &[usage.clone(), select.clone()]).is_ok());
        assert!(grants(&t, &[select.clone(), usage.clone()]).is_ok());
        for bad in [
            select.replace("shape_id", "hidden"),
            select.replace("name", "shape_id"),
            select.replace("SELECT", "UPDATE"),
            select.replace("geometry", "other"),
            select.replace("127.0.0.1", "%"),
            select.replace("shape_reader", "root"),
            select.replace(" (`name`, `shape_id`)", ""),
            format!("{select} WITH GRANT OPTION"),
            format!("{select}; DELETE"),
        ] {
            assert!(grants(&t, &[usage.clone(), bad]).is_err());
        }
        assert!(
            grants(
                &t,
                &[
                    usage.clone(),
                    select.clone(),
                    "GRANT `role` TO `shape_reader`@`127.0.0.1`".into()
                ]
            )
            .is_err()
        );
        assert!(grants(&t, &[usage.clone(), usage]).is_err());
        assert!(grants(&t, &[select]).is_err());
    }
}
