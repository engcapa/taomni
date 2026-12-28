//! An interrupted undo may have moved the edited leaf out of the worktree.
//! Such an apparently clean tree is not safe to retire. The cleanup reservation
//! and manual recovery both run under the same store writer.
use super::{Ticket, identity, stale, valid_name};
use crate::orchestration::{contract::OrchestrationError, store::OrchestrationStore};
use crate::viewer::paths::ScopedRoot;
use std::path::Path;
use uuid::Uuid;

pub(in crate::orchestration) fn verify(
    store: &OrchestrationStore,
    dispatch: &str,
) -> Result<(), OrchestrationError> {
    let mut query = store
        .conn
        .prepare(
            "SELECT key,value_json FROM settings
         WHERE key GLOB 'document.undo.v1.*'
           AND json_extract(value_json,'$.history.dispatch')=?1
           AND json_extract(value_json,'$.completed') IS NOT 1",
        )
        .map_err(|_| stale())?;
    let rows = query
        .query_map([dispatch], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|_| stale())?;
    let mut vault = None;
    for row in rows {
        let (key, raw) = row.map_err(|_| stale())?;
        let ticket: Ticket = serde_json::from_str(&raw).map_err(|_| stale())?;
        let loc = ticket.history.as_ref().ok_or_else(stale)?;
        if loc.generation != store.generation() || !valid_name(&ticket.name) {
            return Err(stale());
        }
        if vault.is_none() {
            let database = store.conn.path().map(Path::new).ok_or_else(stale)?;
            let path = database.parent().ok_or_else(stale)?.join("document-undo");
            crate::orchestration::provider_private::private_directory(&path)?;
            vault = Some(ScopedRoot::new_exact_unix(&path).map_err(|_| stale())?);
        }
        let pinned = vault.as_ref().ok_or_else(stale)?;
        let id = Uuid::parse_str(key.strip_prefix("document.undo.v1.").ok_or_else(stale)?)
            .map_err(|_| stale())?;
        if !pinned
            .absent_leaf_exact_unix(&format!(".taomni-recover-{id}"))
            .unwrap_or(false)
            || identity(pinned, &ticket.name)? != ticket.saved
        {
            return Err(stale());
        }
    }
    Ok(())
}
