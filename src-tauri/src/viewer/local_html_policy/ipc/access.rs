//! Settings-only access decisions. Validate the window, profile and lock
//! epoch again under SQLite ownership so a stale prompt cannot write.
use super::{
    AppHandle, AppState, DENIED, Deserialize, Emitter, STORAGE, Session, Value, begin_write,
    binding, live,
};
use crate::viewer::{
    local_html::owner::{Owner, Permissions},
    local_html_policy::local_access::{self, Row},
};
use rusqlite::Connection;

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Envelope {
    Access(Request),
    Legacy(super::Request),
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Request {
    ReadAccess {},
    SaveAccess {
        expected: String,
        access: Permissions,
        confirmed: bool,
    },
}

fn execute(
    db: &mut Connection,
    local: &Owner,
    owner: &str,
    request: Request,
    current: impl FnOnce() -> bool,
) -> Result<(bool, Row, bool, bool), &'static str> {
    let (live_revision, fallback) = local.local_access().ok_or(STORAGE)?;
    let (accepted, row) = match request {
        Request::ReadAccess {} => {
            let tx = db.unchecked_transaction().map_err(|_| STORAGE)?;
            let row = local_access::read(&tx, fallback).map_err(|_| STORAGE)?;
            tx.commit().map_err(|_| STORAGE)?;
            (true, row)
        }
        Request::SaveAccess {
            expected,
            access,
            confirmed,
        } => {
            let revision = expected
                .strip_prefix(owner)
                .and_then(|s| s.strip_prefix("access:"))
                .and_then(|s| {
                    s.parse::<i64>()
                        .ok()
                        .filter(|n| *n >= 0 && n.to_string() == s)
                })
                .ok_or(DENIED)? as u64;
            let tx = begin_write(db, current)?;
            let seen = local_access::read(&tx, fallback).map_err(|_| STORAGE)?;
            if seen.revision < live_revision {
                return Err(STORAGE);
            }
            if seen.revision == revision
                && !confirmed
                && ((access.network && !seen.access.network)
                    || (access.scripts && !seen.access.scripts)
                    || (access.resources && !seen.access.resources))
            {
                return Err(DENIED);
            }
            local_access::save_in(tx, revision, fallback, access).map_err(|_| STORAGE)?
        }
    };
    // This remains serialized with respect to other Settings reads and
    // writes. No GUI call is made under either the SQLite or owner lock.
    let revoked = local
        .apply_local_access(row.revision, row.access)
        .map_err(|_| STORAGE)?;
    Ok((accepted, row, row.revision != live_revision, revoked > 0))
}

pub(super) fn run(
    app: &AppHandle,
    state: &AppState,
    session: &Session,
    owner: &str,
    request: Request,
) -> Result<Value, &'static str> {
    let (accepted, row, changed, revoked) = {
        let mut db = state.core.db.lock().map_err(|_| STORAGE)?;
        execute(&mut db, &state.core.local_html, owner, request, || {
            binding(app, session, state).is_ok_and(|actual| actual == owner)
        })?
    };
    if changed {
        // No paths, window IDs, tokens or permissions in the broadcast.
        app.emit("core://local-html-access", revoked)
            .map_err(|_| STORAGE)?;
    }
    if live(app, session, state)? != owner {
        return Err(DENIED);
    }
    Ok(serde_json::json!({
        "accepted": accepted,
        "revision": format!("{owner}access:{}", row.revision),
        "access": row.access
    }))
}

#[cfg(test)]
mod tests;
