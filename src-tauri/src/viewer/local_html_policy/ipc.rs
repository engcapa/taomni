//! Main-window settings only. The receipt is tied to the real WebView,
//! profile generation and lock epoch. No renderer can grant script execution.
use super::{
    script_choice::{self, Selection},
    transition::{self, RendererInput},
};
use crate::{state::AppState, windowing::origin::main_shell_allowed};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, ResourceTable, WebviewWindow};

const DENIED: &str = "DOCUMENT_POLICY_DENIED";
const STORAGE: &str = "DOCUMENT_POLICY_STORAGE";

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
enum Request {
    Read {},
    Save {
        expected: String,
        scripts: bool,
        confirmed: bool,
    },
    Stage {
        expected: String,
        evidence: RendererInput,
    },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    revision: String,
    scripts: bool,
    stored: bool,
    migration: &'static str,
    author_scripts_allowed: bool,
}

#[derive(Debug, Serialize)]
struct Response {
    accepted: bool,
    preference: Receipt,
}

struct Session(String);
impl tauri::Resource for Session {}

fn session(table: &mut ResourceTable) -> Arc<Session> {
    for (id, _) in table.names() {
        if let Ok(existing) = table.get::<Session>(id) {
            return existing;
        }
    }
    let created = Arc::new(Session(uuid::Uuid::new_v4().simple().to_string()));
    table.add_arc(created.clone());
    created
}

fn attached(table: &ResourceTable, caller: &Session) -> bool {
    table.names().any(|(id, _)| {
        table
            .get::<Session>(id)
            .is_ok_and(|entry| std::ptr::eq(caller, entry.as_ref()))
    })
}

fn live(app: &AppHandle, caller: &Session, state: &AppState) -> Result<String, &'static str> {
    let window = app.get_webview_window("main").ok_or(DENIED)?;
    if !main_shell_allowed(app, &window)
        || !attached(&window.resources_table(), caller)
        || state.core.paths.browser_partition.is_some()
    {
        return Err(DENIED);
    }
    let vault = state
        .core
        .local_html
        .vault_status("main")
        .map_err(|_| DENIED)?;
    if vault.locked
        || !state
            .core
            .vault
            .status()
            .is_ok_and(|v| v.state != crate::vault::VaultStateKind::Locked)
    {
        return Err(DENIED);
    }
    Ok(format!(
        "{}:{}:{}:",
        caller.0,
        state.core._profile.generation.as_str(),
        vault.epoch
    ))
}

fn receipt(
    db: &Connection,
    selected: &Selection,
    generation: &str,
    owner: &str,
) -> rusqlite::Result<Receipt> {
    let (scripts, stored, migration) = match selected {
        Selection::Committed(policy) => (policy.scripts, true, policy.migration.as_str()),
        Selection::Pending { revision, scripts } => (
            *scripts,
            *revision > 0,
            transition::pending_status(db, transition::writers(), generation)?,
        ),
    };
    Ok(Receipt {
        revision: format!("{owner}{}", selected.version()),
        scripts,
        stored,
        migration,
        author_scripts_allowed: false,
    })
}

fn execute(
    db: &mut Connection,
    operation: Request,
    generation: &str,
    owner: &str,
) -> Result<(Response, Option<u64>), &'static str> {
    let expected_version = |expected: String| {
        expected
            .strip_prefix(owner)
            .filter(|raw| !raw.is_empty() && raw.len() < 64)
            .map(str::to_owned)
            .ok_or(DENIED)
    };
    let (accepted, selection) = match operation {
        Request::Read {} => (true, script_choice::read(db).map_err(|_| STORAGE)?),
        Request::Save {
            expected,
            scripts,
            confirmed,
        } => {
            if scripts && !confirmed {
                return Err(DENIED);
            }
            let expected = expected_version(expected)?;
            script_choice::save(db, &expected, scripts).map_err(|_| STORAGE)?
        }
        Request::Stage { expected, evidence } => {
            if transition::writers() != transition::Writers::Retired {
                return Err(DENIED);
            }
            let expected = expected_version(expected)?;
            let seen = script_choice::read(db).map_err(|_| STORAGE)?;
            let current = expected == seen.version();
            if current {
                transition::stage(db, transition::writers(), generation, evidence)
                    .map_err(|_| STORAGE)?;
            }
            (current, script_choice::read(db).map_err(|_| STORAGE)?)
        }
    };
    let preference = receipt(db, &selection, generation, owner).map_err(|_| STORAGE)?;
    let revision = match selection {
        Selection::Committed(row) => Some(row.revision),
        Selection::Pending { .. } => None,
    };
    Ok((
        Response {
            accepted,
            preference,
        },
        revision,
    ))
}

#[tauri::command]
pub(crate) async fn core_document_policy(
    app: AppHandle,
    window: WebviewWindow,
    request: Value,
) -> Result<Value, &'static str> {
    if !main_shell_allowed(&app, &window) {
        return Err(DENIED);
    }
    let operation: Request = serde_json::from_value(request).map_err(|_| DENIED)?;
    let owner = session(&mut window.resources_table());
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let key = live(&app, &owner, &state)?;
        let notify = !matches!(operation, Request::Read {});
        let (reply, revision) = {
            let mut db = state.core.db.lock().map_err(|_| STORAGE)?;
            execute(
                &mut db,
                operation,
                state.core._profile.generation.as_str(),
                &key,
            )?
        };
        if notify && reply.accepted {
            if let Some(revision) = revision {
                // Never allow a persisted value to turn on execution. Leave
                // newer revisions alone if a concurrent operation won.
                let _ = state.core.local_html.apply_offline_revision(revision);
                let _ = app.emit("core://web-link-policy", ());
            }
            let _ = app.emit("core://document-policy", ());
        }
        if live(&app, &owner, &state)? != key {
            return Err(DENIED);
        }
        serde_json::to_value(reply).map_err(|_| STORAGE)
    })
    .await
    .map_err(|_| DENIED)?
}

#[cfg(test)]
mod tests;
