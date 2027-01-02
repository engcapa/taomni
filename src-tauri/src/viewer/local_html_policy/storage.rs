//! The session database owns one document policy per Core profile.
use super::{LegacyInput, Link, Policy, Status, resolve_legacy};
use rusqlite::{Connection, Result, TransactionBehavior, params};

/// Absence of the singleton is the only pending marker. Schema creation
/// deliberately does not insert a default or mark migration complete.
pub(crate) fn init_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch("CREATE TABLE IF NOT EXISTS main.core_document_preferences (
      id INTEGER PRIMARY KEY CHECK(id=1), schema_version INTEGER NOT NULL CHECK(schema_version=1),
      revision INTEGER NOT NULL CHECK(revision>=1), scripts INTEGER NOT NULL CHECK(scripts IN (0,1)),
      link_target TEXT NOT NULL CHECK(link_target IN ('ask','system','plugin')),
      migration TEXT NOT NULL CHECK(migration IN ('migrated','no-source','conflict','invalid','unreadable')),
      link_warning INTEGER NOT NULL CHECK(link_warning IN(0,1)));")?;
    super::local_access::init_schema(conn)?;
    super::link_choice::init_schema(conn)?;
    super::script_choice::init_schema(conn)?;
    super::transition::init_schema(conn)
}

/// Only the physical singleton in the main database is authoritative. An
/// invalid restored table must never be treated as permission to re-import.
fn check_storage(conn: &Connection) -> Result<()> {
    let valid: bool = conn.query_row(
        "SELECT EXISTS (
             SELECT 1 FROM pragma_table_list
             WHERE schema='main' AND name='core_document_preferences' AND type='table'
         ) AND count(*)=7 AND sum(hidden)=0 AND sum(pk>0)=1
           AND sum(name='id' AND upper(type)='INTEGER' AND pk=1)=1
           AND sum(name IN ('schema_version','revision','scripts','link_warning')
                   AND upper(type)='INTEGER' AND [notnull]=1)=4
           AND sum(name IN ('link_target','migration')
                   AND upper(type)='TEXT' AND [notnull]=1)=2
         FROM pragma_table_xinfo('core_document_preferences','main')",
        [],
        |row| row.get(0),
    )?;
    if !valid {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(())
}

pub(crate) fn read(conn: &Connection) -> Result<Option<Policy>> {
    check_storage(conn)?;
    let mut stmt = conn.prepare(
        "SELECT id, schema_version, revision, scripts, link_target, migration, link_warning
         FROM main.core_document_preferences LIMIT 2",
    )?;
    let mut rows = stmt.query([])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let id: i64 = row.get(0)?;
    let schema: i64 = row.get(1)?;
    let revision: i64 = row.get(2)?;
    let scripts: i64 = row.get(3)?;
    let link: String = row.get(4)?;
    let migration: String = row.get(5)?;
    let warning: i64 = row.get(6)?;
    if id != 1
        || schema != 1
        || revision < 1
        || !matches!(scripts, 0 | 1)
        || !matches!(warning, 0 | 1)
        || rows.next()?.is_some()
    {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(Some(Policy {
        revision: revision as u64,
        scripts: scripts == 1,
        link: Link::parse(&link).ok_or(rusqlite::Error::InvalidQuery)?,
        migration: Status::parse(&migration).ok_or(rusqlite::Error::InvalidQuery)?,
        link_warning: warning == 1,
    }))
}

/// This singleton has never owned triggers. A restored schema must not be
/// able to suppress the migration marker or redirect a write to other rows.
/// A pre-existing valid row stays readable while a failed write is retried.
pub(super) fn require_direct_write(conn: &Connection, table: &str) -> Result<()> {
    let triggered: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM main.sqlite_schema
                         WHERE type='trigger' AND tbl_name=?1 COLLATE NOCASE)
             OR EXISTS(SELECT 1 FROM temp.sqlite_schema
                         WHERE type='trigger' AND tbl_name=?1 COLLATE NOCASE)",
        [table],
        |r| r.get(0),
    )?;
    if triggered {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(())
}

pub(super) fn commit_exact(
    tx: rusqlite::Transaction<'_>,
    changed: usize,
    expected: &Policy,
) -> Result<()> {
    if changed != 1 || read(&tx)?.as_ref() != Some(expected) {
        return Err(rusqlite::Error::InvalidQuery);
    }
    tx.commit()
}

#[derive(Debug)]
pub(crate) enum InitializeError {
    Database(rusqlite::Error),
    LegacyUnreadable,
}
impl From<rusqlite::Error> for InitializeError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Database(e)
    }
}
impl std::fmt::Display for InitializeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Database(_) => f.write_str("core-document-policy-storage"),
            Self::LegacyUnreadable => f.write_str("legacy-document-policy-unreadable"),
        }
    }
}
impl std::error::Error for InitializeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Database(e) => Some(e),
            _ => None,
        }
    }
}

/// New committed value always wins. The snapshot callback is not invoked on
/// subsequent reads. Unreadable sources, DB failures and interrupted writes
/// leave no marker, so an explicit retry can finish without losing old data.
pub(crate) fn initialize_once(
    conn: &mut Connection,
    snapshot: impl FnOnce(&Connection) -> Result<LegacyInput>,
) -> std::result::Result<Policy, InitializeError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(existing) = read(&tx)? {
        tx.commit()?;
        return Ok(existing);
    }
    require_direct_write(&tx, "core_document_preferences")?;
    let mut policy = resolve_legacy(&snapshot(&tx)?);
    if policy.migration == Status::Unreadable {
        return Err(InitializeError::LegacyUnreadable);
    }
    super::link_choice::adopt_pending(&tx, &mut policy)?;
    super::script_choice::adopt_pending(&tx, &mut policy)?;
    super::transition::consume(&tx)?;
    let changed = tx.execute(
        "INSERT INTO main.core_document_preferences
         (id, schema_version, revision, scripts, link_target, migration, link_warning)
         VALUES (1,1,?5,?1,?2,?3,?4)",
        params![
            policy.scripts,
            policy.link.as_str(),
            policy.migration.as_str(),
            policy.link_warning,
            policy.revision as i64,
        ],
    )?;
    commit_exact(tx, changed, &policy)?;
    Ok(policy)
}
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum WriteOutcome {
    Accepted(Policy),
    Conflict(Policy),
}
/// Profile CAS. Caller must separately enforce trusted main-window ownership,
/// script confirmation and plugin availability. No new IPC is provided here.
pub(crate) fn write(
    conn: &mut Connection,
    expected_revision: u64,
    scripts: bool,
    link: Link,
) -> Result<WriteOutcome> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut current = read(&tx)?.ok_or(rusqlite::Error::InvalidQuery)?;
    if current.revision != expected_revision {
        tx.commit()?;
        return Ok(WriteOutcome::Conflict(current));
    }
    require_direct_write(&tx, "core_document_preferences")?;
    let revision = current
        .revision
        .checked_add(1)
        .filter(|v| *v <= i64::MAX as u64)
        .ok_or(rusqlite::Error::InvalidQuery)?;
    let changed = tx.execute(
        "UPDATE main.core_document_preferences
         SET revision=?1, scripts=?2, link_target=?3
         WHERE id=1 AND revision=?4",
        params![
            revision as i64,
            scripts,
            link.as_str(),
            expected_revision as i64
        ],
    )?;
    current.revision = revision;
    current.scripts = scripts;
    current.link = link;
    commit_exact(tx, changed, &current)?;
    Ok(WriteOutcome::Accepted(current))
}
