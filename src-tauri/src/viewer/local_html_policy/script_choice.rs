//! Saving explicitly in General must not run the legacy migration. Until
//! 01G retires its writers, keep just one versioned choice for the profile.
//! Neither a pending nor a migrated preference is an execution grant.
use super::{Policy, storage};
use rusqlite::{Connection, Error, Result, Transaction, params};

const TABLE: &str = "core_document_script_choice";

pub(super) fn init_schema(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS main.core_document_script_choice (
            id INTEGER PRIMARY KEY CHECK(id=1),
            revision INTEGER NOT NULL CHECK(revision>=1),
            scripts INTEGER NOT NULL CHECK(scripts IN (0,1))
        );",
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Selection {
    Pending { revision: u64, scripts: bool },
    Committed(Policy),
}

impl Selection {
    pub fn version(&self) -> String {
        match self {
            Self::Pending { revision, .. } => format!("pending:{revision}"),
            Self::Committed(row) => format!("document:{}", row.revision),
        }
    }
}

fn pending(db: &Connection) -> Result<Option<(u64, bool)>> {
    let valid: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_list
                       WHERE schema='main' AND name=?1 AND type='table')
            AND count(*)=3 AND sum(hidden)=0 AND sum(pk>0)=1
            AND sum(name='id' AND pk=1 AND upper(type)='INTEGER')=1
            AND sum(name IN ('revision', 'scripts') AND [notnull]=1 AND upper(type)='INTEGER')=2
         FROM pragma_table_xinfo(?1, 'main')",
        [TABLE],
        |row| row.get(0),
    )?;
    if !valid {
        return Err(Error::InvalidQuery);
    }
    let mut stmt =
        db.prepare("SELECT id,revision,scripts FROM main.core_document_script_choice LIMIT 2")?;
    let mut rows = stmt.query([])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let id: i64 = row.get(0)?;
    let revision: i64 = row.get(1)?;
    let scripts: i64 = row.get(2)?;
    if id != 1 || revision < 1 || !matches!(scripts, 0 | 1) || rows.next()?.is_some() {
        return Err(Error::InvalidQuery);
    }
    Ok(Some((revision as u64, scripts == 1)))
}

pub(super) fn current(db: &Connection) -> Result<Selection> {
    if let Some(row) = storage::read(db)? {
        return Ok(Selection::Committed(row));
    }
    let (revision, scripts) = pending(db)?.unwrap_or((0, false));
    Ok(Selection::Pending { revision, scripts })
}

pub(super) fn read(db: &Connection) -> Result<Selection> {
    let tx = db.unchecked_transaction()?;
    let seen = current(&tx)?;
    tx.commit()?;
    Ok(seen)
}

fn next(revision: u64) -> Result<u64> {
    revision
        .checked_add(1)
        .filter(|n| *n <= i64::MAX as u64)
        .ok_or(Error::InvalidQuery)
}

#[cfg(test)]
pub(super) fn save(
    db: &mut Connection,
    expected: &str,
    scripts: bool,
) -> Result<(bool, Selection)> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    save_in(tx, expected, scripts)
}

/// Enter only after the IPC coordinator has rechecked the original owner
/// under the acquired SQLite write transaction.
pub(super) fn save_in(
    tx: Transaction<'_>,
    expected: &str,
    scripts: bool,
) -> Result<(bool, Selection)> {
    let before = current(&tx)?;
    if before.version() != expected {
        tx.commit()?;
        return Ok((false, before));
    }
    let saved = match before {
        Selection::Committed(mut policy) => {
            storage::require_direct_write(&tx, "core_document_preferences")?;
            let revision = next(policy.revision)?;
            let changed = tx.execute(
                "UPDATE main.core_document_preferences SET revision=?1,scripts=?2
                 WHERE id=1 AND revision=?3",
                params![revision as i64, scripts, policy.revision as i64],
            )?;
            policy.revision = revision;
            // The link target, its warning and the migration history are
            // deliberately unchanged, including an unavailable module.
            policy.scripts = scripts;
            storage::commit_exact(tx, changed, &policy)?;
            Selection::Committed(policy)
        }
        Selection::Pending { revision, .. } => {
            storage::require_direct_write(&tx, TABLE)?;
            let revision = next(revision)?;
            let changed = tx.execute(
                "INSERT INTO main.core_document_script_choice(id, revision, scripts)
                 VALUES(1, ?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET revision=excluded.revision, scripts=excluded.scripts",
                params![revision as i64, scripts],
            )?;
            if changed != 1 || pending(&tx)? != Some((revision, scripts)) {
                return Err(Error::InvalidQuery);
            }
            tx.commit()?;
            Selection::Pending { revision, scripts }
        }
    };
    Ok((true, saved))
}

/// The explicit Core choice takes precedence over every legacy value. Keep
/// the maximum resulting revision when links also have a pending choice.
pub(super) fn adopt_pending(tx: &Connection, policy: &mut Policy) -> Result<()> {
    if let Some((revision, scripts)) = pending(tx)? {
        storage::require_direct_write(tx, TABLE)?;
        policy.revision = policy.revision.max(next(revision)?);
        policy.scripts = scripts;
        if tx.execute(
            "DELETE FROM main.core_document_script_choice WHERE id=1",
            [],
        )? != 1
        {
            return Err(Error::InvalidQuery);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
