//! Trusted first-migration coordination. The desktop renderer can supply two
//! whitelisted scalars after unlock. It cannot choose a database, run the
//! migration, retire a writer, or change the actual preview permissions.
use super::{
    Evidence, Marker, Policy, Status, legacy_source,
    maintenance::{self, MaintenanceError},
    safe_id, storage,
};
use crate::{runtime::paths::ProfilePaths, state::CoreState};
use rusqlite::{Connection, Error, Result, Transaction, params};
use serde::{Deserialize, Serialize};

const TABLE: &str = "core_document_upgrade_input";
const LIMIT: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Writers {
    Legacy,
    Retired,
}

/// This is deliberately decided by the compiled application composition.
/// No CLI, environment variable, renderer argument or restored row can set it.
pub(super) fn writers() -> Writers {
    if CoreState::LEGACY_DOCUMENT_WRITERS_ACTIVE {
        Writers::Legacy
    } else {
        Writers::Retired
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "lowercase",
    deny_unknown_fields
)]
enum Observation<T> {
    Missing,
    Invalid,
    Unreadable,
    Value(T),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum LegacyMarker {
    None,
    Failed,
    Committed {
        #[serde(skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
        revision: u64,
        scripts_invalid: bool,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RendererInput {
    marker: Observation<LegacyMarker>,
    file_open_scripts: Observation<bool>,
}

impl RendererInput {
    fn validate(&self) -> Result<()> {
        let committed = matches!(
            self.marker,
            Observation::Value(LegacyMarker::Committed { .. })
        );
        if matches!(self.marker, Observation::Unreadable)
            || matches!(self.file_open_scripts, Observation::Unreadable)
            || (committed || matches!(self.marker, Observation::Invalid))
                && self.file_open_scripts != Observation::Missing
        {
            return Err(Error::InvalidQuery);
        }
        if let Observation::Value(LegacyMarker::Committed {
            owner, revision, ..
        }) = &self.marker
            && (!matches!(*revision, 1..=9_007_199_254_740_991)
                || owner.as_ref().is_some_and(|value| !safe_id(value)))
        {
            return Err(Error::InvalidQuery);
        }
        Ok(())
    }

    fn evidence(self) -> (Evidence<Marker>, Evidence<bool>) {
        let marker = match self.marker {
            Observation::Missing => Evidence::Missing,
            Observation::Invalid => Evidence::Invalid,
            Observation::Unreadable => Evidence::Unreadable,
            Observation::Value(LegacyMarker::None) => Evidence::Value(Marker::None),
            Observation::Value(LegacyMarker::Failed) => Evidence::Value(Marker::Failed),
            Observation::Value(LegacyMarker::Committed {
                owner,
                revision,
                scripts_invalid,
            }) => Evidence::Value(Marker::Committed {
                owner,
                revision,
                scripts_invalid,
            }),
        };
        let file = match self.file_open_scripts {
            Observation::Missing => Evidence::Missing,
            Observation::Invalid => Evidence::Invalid,
            Observation::Unreadable => Evidence::Unreadable,
            Observation::Value(scripts) => Evidence::Value(scripts),
        };
        (marker, file)
    }
}

pub(super) fn init_schema(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS main.core_document_upgrade_input (
            id INTEGER PRIMARY KEY CHECK(id=1),
            generation TEXT NOT NULL,
            payload TEXT NOT NULL
        );",
    )
}

fn queued(db: &Connection, generation: &str) -> Result<Option<RendererInput>> {
    let valid: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_list
                       WHERE schema='main' AND name=?1 AND type='table')
            AND count(*)=3 AND sum(hidden)=0 AND sum(pk>0)=1
            AND sum(name='id' AND pk=1 AND upper(type)='INTEGER')=1
            AND sum(name IN ('generation','payload') AND [notnull]=1 AND upper(type)='TEXT')=2
         FROM pragma_table_xinfo(?1, 'main')",
        [TABLE],
        |row| row.get(0),
    )?;
    if !valid {
        return Err(Error::InvalidQuery);
    }
    let mut stmt = db.prepare(
        "SELECT id,
                CASE WHEN length(CAST(generation AS BLOB)) BETWEEN 1 AND 128 THEN generation END,
                CASE WHEN typeof(payload)='text' AND length(CAST(payload AS BLOB)) BETWEEN 1 AND ?1
                     THEN CAST(payload AS BLOB) END
         FROM main.core_document_upgrade_input LIMIT 2",
    )?;
    let mut rows = stmt.query([LIMIT as i64])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let id: i64 = row.get(0)?;
    let previous: String = row.get(1)?;
    let payload: Option<Vec<u8>> = row.get(2)?;
    if id != 1 || rows.next()?.is_some() {
        return Err(Error::InvalidQuery);
    }
    if previous != generation {
        return Ok(None);
    }
    // A damaged transient copy is never an observation, even when the
    // original generation still matches. Ask the trusted main window for
    // a fresh read. Do not edit anything during this lookup or downgrade
    // schema, owner, duplicate-row or SQLite errors to missing evidence.
    Ok(payload
        .and_then(|bytes| serde_json::from_slice::<RendererInput>(&bytes).ok())
        .filter(|input| input.validate().is_ok()))
}

#[cfg(test)]
pub(super) fn stage(
    db: &mut Connection,
    gate: Writers,
    generation: &str,
    input: RendererInput,
) -> Result<()> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    stage_in(tx, gate, generation, input)
}

/// Called only after a trusted main-shell check. An installed writer always
/// rejects the request before touching legacy data or any migration marker.
pub(super) fn stage_in(
    tx: Transaction<'_>,
    gate: Writers,
    generation: &str,
    input: RendererInput,
) -> Result<()> {
    if gate != Writers::Retired || generation.is_empty() || generation.len() > 128 {
        return Err(Error::InvalidQuery);
    }
    input.validate()?;
    if storage::read(&tx)?.is_some() || queued(&tx, generation)?.is_some() {
        return tx.commit();
    }
    storage::require_direct_write(&tx, TABLE)?;
    let payload = serde_json::to_string(&input).map_err(|_| Error::InvalidQuery)?;
    if payload.len() > LIMIT {
        return Err(Error::InvalidQuery);
    }
    let changed = tx.execute(
        "INSERT INTO main.core_document_upgrade_input (id,generation,payload)
         VALUES(1,?1,?2) ON CONFLICT(id) DO UPDATE SET generation=excluded.generation,payload=excluded.payload",
        params![generation, payload],
    )?;
    if changed != 1 || queued(&tx, generation)?.as_ref() != Some(&input) {
        return Err(Error::InvalidQuery);
    }
    tx.commit()
}

pub(super) fn pending_status(
    db: &Connection,
    gate: Writers,
    generation: &str,
) -> Result<&'static str> {
    if gate == Writers::Legacy {
        return Ok("pending");
    }
    Ok(if queued(db, generation)?.is_some() {
        "staged"
    } else {
        "needs-evidence"
    })
}

/// Executed only inside the same transaction as the first full policy row.
pub(super) fn consume(tx: &Connection) -> Result<()> {
    storage::require_direct_write(tx, TABLE)?;
    if tx.execute("DELETE FROM main.core_document_upgrade_input", [])? > 1 {
        return Err(Error::InvalidQuery);
    }
    Ok(())
}

fn activate(
    paths: &ProfilePaths,
    gate: Writers,
) -> std::result::Result<Option<Policy>, MaintenanceError> {
    if gate != Writers::Retired {
        return Ok(None);
    }
    maintenance::quiescent(paths, |db, locked| {
        if let Some(existing) = storage::read(db)? {
            return Ok(Some(existing));
        }
        let generation = crate::runtime::generation::current(&locked.data)
            .map_err(|_| MaintenanceError::Unavailable)?;
        let Some(input) = queued(db, generation.as_str())? else {
            return Ok(None);
        };
        let policy = legacy_source::initialize_from_profile(db, locked, || input.evidence())?;
        debug_assert_ne!(policy.migration, Status::Unreadable);
        Ok(Some(policy))
    })
}

/// Run before acquiring desktop or headless runtime leases. Existing
/// recovery transactions always win. A busy or unreadable profile keeps
/// its pending state and the offline owner still starts without scripts.
pub(crate) fn before_startup(paths: &ProfilePaths) {
    if activate(paths, writers()).is_err() {
        tracing::warn!("Local document preference migration deferred");
    }
}

#[cfg(test)]
mod tests;
