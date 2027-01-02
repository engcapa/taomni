//! Only this Core singleton can authorize scripts, network and declared
//! resources for explicitly selected local files. Browser identity preferences
//! and historical migration evidence are never consulted for these grants.
use super::storage::require_direct_write;
use crate::viewer::local_html::owner::Permissions;
use rusqlite::{Connection, Error, Result, Transaction, params};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Row {
    pub revision: u64,
    pub access: Permissions,
}

pub(super) fn init_schema(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS main.core_local_html_access (
           id INTEGER PRIMARY KEY CHECK(id=1),
           schema_version INTEGER NOT NULL CHECK(schema_version=1),
           revision INTEGER NOT NULL CHECK(revision>=1),
           scripts INTEGER NOT NULL CHECK(scripts IN (0,1)),
           network INTEGER NOT NULL CHECK(network IN (0,1)),
           resources INTEGER NOT NULL CHECK(resources IN (0,1)))",
    )
}

/// Evaluate the legacy fallback once at startup. A previous explicit
/// restriction, conflict or even an old opt-in stays offline until the
/// profile owner has reviewed the live switches. A new profile starts open.
pub(super) fn initial(db: &Connection) -> Result<Row> {
    use super::script_choice::{Selection, current};
    let fresh = match current(db)? {
        Selection::Pending { revision, .. } => revision == 0,
        Selection::Committed(policy) => {
            policy.migration == super::Status::NoSource && policy.revision == 1 && !policy.scripts
        }
    };
    read(
        db,
        if fresh {
            Permissions::LOCAL
        } else {
            Permissions::OFFLINE
        },
    )
}

pub(super) fn read(db: &Connection, fallback: Permissions) -> Result<Row> {
    // Never treat a malformed, redirected or multiply populated table as a
    // new profile. Missing schema is a failure, an empty valid table is new.
    let valid: bool = db.query_row(
        "SELECT EXISTS (
            SELECT 1 FROM pragma_table_list WHERE schema='main'
            AND name='core_local_html_access' AND type='table')
            AND count(*)=6 AND sum(hidden)=0 AND sum(pk>0)=1
            AND sum(name='id' AND upper(type)='INTEGER' AND pk=1)=1
            AND sum(name IN ('schema_version','revision','scripts','network','resources')
                    AND upper(type)='INTEGER' AND [notnull]=1)=5
         FROM pragma_table_xinfo('core_local_html_access','main')",
        [],
        |row| row.get(0),
    )?;
    if !valid {
        return Err(Error::InvalidQuery);
    }
    let mut statement = db.prepare(
        "SELECT id, schema_version, revision, scripts, network, resources
         FROM main.core_local_html_access LIMIT 2",
    )?;
    let mut rows = statement.query([])?;
    let Some(row) = rows.next()? else {
        return Ok(Row {
            revision: 0,
            access: fallback,
        });
    };
    let id: i64 = row.get(0)?;
    let schema: i64 = row.get(1)?;
    let revision: i64 = row.get(2)?;
    let boolean = |index: usize| match row.get::<_, i64>(index)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(Error::InvalidQuery),
    };
    let access = Permissions {
        scripts: boolean(3)?,
        network: boolean(4)?,
        resources: boolean(5)?,
    };
    if id != 1 || schema != 1 || revision <= 0 || rows.next()?.is_some() {
        return Err(Error::InvalidQuery);
    }
    Ok(Row {
        revision: revision as u64,
        access,
    })
}

pub(super) fn save_in(
    tx: Transaction<'_>,
    expected: u64,
    fallback: Permissions,
    access: Permissions,
) -> Result<(bool, Row)> {
    let current = read(&tx, fallback)?;
    if current.revision != expected || current.access == access {
        tx.commit()?;
        return Ok((current.revision == expected, current));
    }
    require_direct_write(&tx, "core_local_html_access")?;
    let revision = i64::try_from(expected + 1).map_err(|_| Error::InvalidQuery)?;
    let changed = tx.execute(
        "INSERT INTO main.core_local_html_access (id, schema_version, revision, scripts, network, resources)
         VALUES(1, 1, ?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET revision=?1, scripts=?2, network=?3, resources=?4
         WHERE revision=?5",
        params![revision, access.scripts, access.network, access.resources, expected as i64],
    )?;
    let next = Row {
        revision: revision as u64,
        access,
    };
    if changed != 1 || read(&tx, fallback)? != next {
        return Err(Error::InvalidQuery);
    }
    tx.commit()?;
    Ok((true, next))
}

#[cfg(test)]
mod tests;
