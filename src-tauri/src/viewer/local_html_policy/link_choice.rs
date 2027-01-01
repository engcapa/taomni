//! Core owns the link choice even while the old HTML script migration is
//! pending. Saving a destination must never mark those other fields migrated.
//! The first complete document-policy transaction consumes the temporary row.
use super::{Evidence, Link, Policy, legacy_source::link_default, storage};
use crate::runtime::paths::ProfilePaths;
use rusqlite::{Connection, Error, Result, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

const TABLE: &str = "core_document_link_choice";

pub(super) fn init_schema(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS main.core_document_link_choice (
        id INTEGER PRIMARY KEY CHECK(id=1),
        revision INTEGER NOT NULL CHECK(revision>=1),
        target TEXT NOT NULL CHECK(target IN ('ask','system'))
    );",
    )
}

/// Generic writes accept only ask/system. The verified module choice uses a
/// dedicated operation after migration to the complete document policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Choice {
    Ask,
    System,
    #[serde(skip)]
    QualifiedBrowser,
}

impl From<Choice> for Link {
    fn from(value: Choice) -> Self {
        match value {
            Choice::Ask => Self::Ask,
            Choice::System => Self::System,
            Choice::QualifiedBrowser => Self::Plugin,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preference {
    pub(crate) target: Link,
    /// Text keeps a full SQLite integer intact across an IPC round trip.
    pub(crate) revision: String,
    pub(crate) warning: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SaveResult {
    pub(crate) accepted: bool,
    pub(crate) preference: Preference,
}

enum Source {
    Committed(Policy),
    Choice { revision: i64, target: Link },
    Legacy(Preference),
}

impl Source {
    fn preference(&self) -> Preference {
        match self {
            Self::Committed(row) => Preference {
                target: row.link,
                revision: format!("document:{}", row.revision),
                warning: row.link_warning,
            },
            Self::Choice { revision, target } => Preference {
                target: *target,
                revision: format!("choice:{revision}"),
                warning: false,
            },
            Self::Legacy(preference) => preference.clone(),
        }
    }
}

fn pending(db: &Connection) -> Result<Option<(i64, Link)>> {
    let valid: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_list
                       WHERE schema='main' AND name=?1 AND type='table')
            AND count(*)=3 AND sum(hidden)=0 AND sum(pk>0)=1
            AND sum(name='id' AND pk=1 AND upper(type)='INTEGER')=1
            AND sum(name='revision' AND [notnull]=1 AND upper(type)='INTEGER')=1
            AND sum(name='target' AND [notnull]=1 AND upper(type)='TEXT')=1
         FROM pragma_table_xinfo(?1, 'main')",
        [TABLE],
        |row| row.get(0),
    )?;
    if !valid {
        return Err(Error::InvalidQuery);
    }
    let mut stmt =
        db.prepare("SELECT id,revision,target FROM main.core_document_link_choice LIMIT 2")?;
    let mut rows = stmt.query([])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let id: i64 = row.get(0)?;
    let revision: i64 = row.get(1)?;
    let target: String = row.get(2)?;
    let link = match target.as_str() {
        "ask" => Link::Ask,
        "system" => Link::System,
        _ => return Err(Error::InvalidQuery),
    };
    if id != 1 || revision < 1 || rows.next()?.is_some() {
        return Err(Error::InvalidQuery);
    }
    Ok(Some((revision, link)))
}

fn current(db: &Connection, paths: &ProfilePaths) -> Result<Source> {
    if paths.browser_partition.is_some() {
        return Err(Error::InvalidQuery);
    }
    if let Some(row) = storage::read(db)? {
        return Ok(Source::Committed(row));
    }
    if let Some((revision, target)) = pending(db)? {
        return Ok(Source::Choice { revision, target });
    }
    let (target, revision, warning) = match link_default(paths, db) {
        Ok((owner, Evidence::Value((revision, value)))) => (
            value,
            format!("legacy:{owner}:{revision}:{}", value.as_str()),
            false,
        ),
        Ok((owner, Evidence::Missing)) => (Link::Ask, format!("empty:{owner}"), false),
        _ => (Link::Ask, "legacy:unknown".to_owned(), true),
    };
    Ok(Source::Legacy(Preference {
        target,
        revision,
        warning,
    }))
}

/// Settings reads do not initialize any Browser session or migration marker.
pub(crate) fn read(db: &Connection, paths: &ProfilePaths) -> Result<Preference> {
    let tx = db.unchecked_transaction()?;
    let value = current(&tx, paths)?.preference();
    tx.commit()?;
    Ok(value)
}

/// Serialize all writes with migration and script-policy edits. A stale
/// caller gets the current authoritative receipt and must retry explicitly.
pub(crate) fn save(
    db: &mut Connection,
    paths: &ProfilePaths,
    expected: &str,
    choice: Choice,
) -> Result<SaveResult> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let source = current(&tx, paths)?;
    let seen = source.preference();
    if expected != seen.revision {
        tx.commit()?;
        return Ok(SaveResult {
            accepted: false,
            preference: seen,
        });
    }
    if choice == Choice::QualifiedBrowser && !matches!(&source, Source::Committed(_)) {
        return Err(Error::InvalidQuery);
    }
    let target = Link::from(choice);
    let preference = if let Source::Committed(mut policy) = source {
        storage::require_direct_write(&tx, "core_document_preferences")?;
        let revision = (policy.revision as i64)
            .checked_add(1)
            .ok_or(Error::InvalidQuery)?;
        let changed = tx.execute(
            "UPDATE main.core_document_preferences SET revision=?1, link_target=?2, link_warning=0
             WHERE id=1 AND revision=?3",
            params![revision, target.as_str(), policy.revision as i64],
        )?;
        policy.revision = revision as u64;
        policy.link = target;
        policy.link_warning = false;
        storage::commit_exact(tx, changed, &policy)?;
        Source::Committed(policy).preference()
    } else {
        storage::require_direct_write(&tx, TABLE)?;
        let revision = match source {
            Source::Choice { revision, .. } => {
                revision.checked_add(1).ok_or(Error::InvalidQuery)?
            }
            _ => 1,
        };
        let changed = tx.execute(
            "INSERT INTO main.core_document_link_choice(id,revision,target) VALUES(1,?1,?2)
             ON CONFLICT(id) DO UPDATE SET revision=excluded.revision, target=excluded.target",
            params![revision, target.as_str()],
        )?;
        if changed != 1 || pending(&tx)? != Some((revision, target)) {
            return Err(Error::InvalidQuery);
        }
        tx.commit()?;
        Source::Choice { revision, target }.preference()
    };
    Ok(SaveResult {
        accepted: true,
        preference,
    })
}

/// The caller commits this delete and the complete singleton atomically.
pub(super) fn adopt_pending(db: &Connection, policy: &mut Policy) -> Result<()> {
    if let Some((revision, target)) = pending(db)? {
        storage::require_direct_write(db, TABLE)?;
        policy.revision = revision.checked_add(1).ok_or(Error::InvalidQuery)? as u64;
        policy.link = target;
        policy.link_warning = false;
        if db.execute("DELETE FROM main.core_document_link_choice WHERE id=1", [])? != 1 {
            return Err(Error::InvalidQuery);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
