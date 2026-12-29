//! Opt-in, read-only mode on backup_inspect. Never provides a restore
//! ticket, an offline ACL receipt, paths or details of other rollback files.
use super::{Inspection, Origin, Result};
use serde::{Deserialize, Serialize};
#[cfg(any(windows, test))]
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicBool, Ordering},
};
use tauri::{AppHandle, WebviewWindow};

const UNAVAILABLE: &str = "AGENT_PREVIOUS_UNAVAILABLE";
const INVALID: &str = "AGENT_PREVIOUS_INVALID";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviousRequest {
    request_id: String,
    cancel: bool,
}

impl PreviousRequest {
    fn validate(&self, path: &str, password: bool, withdraw: bool) -> Result<()> {
        if !path.is_empty()
            || password
            || withdraw
            || !uuid::Uuid::parse_str(&self.request_id).is_ok_and(|id| {
                id.get_version_num() == 4
                    && id.get_variant() == uuid::Variant::RFC4122
                    && id.to_string() == self.request_id
            })
        {
            return Err(INVALID.into());
        }
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum InspectReply {
    Archive(Inspection),
    #[cfg(any(windows, test))]
    Previous(History),
}

#[cfg(any(windows, test))]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    scope: &'static str,
    request_id: String,
    copies: Vec<Display>,
    empty: usize,
    blocked: usize,
}

#[cfg(any(windows, test))]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Display {
    id: String,
    files: Vec<&'static str>,
    database_bytes: String,
    change_files: Vec<&'static str>,
    change_directory: bool,
    outer_read_shared: bool,
}

#[cfg(any(windows, test))]
struct Scan {
    id: String,
    owner: Origin,
    stopped: Weak<AtomicBool>,
}

#[cfg(any(windows, test))]
#[derive(Default)]
pub(in crate::backup) struct Checks(Mutex<Option<Scan>>);

#[cfg(any(windows, test))]
impl Checks {
    // This identity and cancellation state are isolated from the
    // existing archive review and staging authorizations.
    fn start(
        &self,
        request: &PreviousRequest,
        owner: &Origin,
        current: &Origin,
    ) -> Result<Option<Arc<AtomicBool>>> {
        owner.require(current)?;
        let mut active = self.0.lock().map_err(|_| UNAVAILABLE)?;
        if let Some(scan) = active.as_ref() {
            if request.cancel {
                if scan.owner == *owner && scan.id == request.request_id {
                    if let Some(flag) = scan.stopped.upgrade() {
                        flag.store(true, Ordering::Release);
                    }
                    active.take();
                }
                return Ok(None);
            }
            if let Some(flag) = scan.stopped.upgrade() {
                if scan.owner == *owner && scan.id == request.request_id {
                    return Err(INVALID.into());
                }
                flag.store(true, Ordering::Release);
            }
        }
        if request.cancel {
            return Ok(None);
        }
        let stopped = Arc::new(AtomicBool::new(false));
        *active = Some(Scan {
            owner: owner.clone(),
            id: request.request_id.clone(),
            stopped: Arc::downgrade(&stopped),
        });
        Ok(Some(stopped))
    }
}

#[cfg(any(windows, test))]
fn available(owner: &Origin, current: &Origin, stopped: &AtomicBool) -> bool {
    !stopped.load(Ordering::Acquire) && owner.require(current).is_ok()
}

pub(in crate::backup) async fn inspect(
    app: AppHandle,
    window: WebviewWindow,
    owner: Origin,
    request: PreviousRequest,
    path: &str,
    password: bool,
    withdraw: bool,
) -> Result<Option<InspectReply>> {
    request.validate(path, password, withdraw)?;
    owner.require(&Origin::capture(&app, &window))?;
    #[cfg(not(windows))]
    {
        let _ = request.cancel;
        Err(UNAVAILABLE.into())
    }
    #[cfg(windows)]
    {
        use crate::backup::scheduler::BackupCoordinator;
        use tauri::Manager;
        let Some(stopped) = app.state::<BackupCoordinator>().previous_agents.start(
            &request,
            &owner,
            &Origin::capture(&app, &window),
        )?
        else {
            return Ok(None);
        };
        tauri::async_runtime::spawn_blocking(move || {
            let settings = app.state::<BackupCoordinator>();
            let _operation = settings.operation.try_lock().map_err(|_| UNAVAILABLE)?;
            let current = || available(&owner, &Origin::capture(&app, &window), &stopped);
            let profile = crate::resolved_app_data_dir(&app).map_err(|_| UNAVAILABLE)?;
            let list = taomni_profile_locks::windows_private_files::inspect_previous_agents(
                &profile, current,
            )
            .map_err(|_| UNAVAILABLE)?;
            let report = History {
                scope: "agent-previous-list",
                request_id: request.request_id,
                empty: list.empty,
                blocked: list.blocked,
                copies: list
                    .copies
                    .into_iter()
                    .map(|entry| Display {
                        id: entry.id,
                        files: entry.files,
                        database_bytes: entry.database_bytes.to_string(),
                        change_files: entry.change_files,
                        change_directory: entry.change_directory,
                        outer_read_shared: entry.outer_read_shared,
                    })
                    .collect(),
            };
            let state = app.state::<crate::state::AppState>();
            let service = state.core.orchestration.service();
            let _permit = service
                .agent_restore_guard(owner.vault_epoch)
                .map_err(|_| UNAVAILABLE)?;
            if !current() {
                return Err(UNAVAILABLE.into());
            }
            Ok(Some(InspectReply::Previous(report)))
        })
        .await
        .map_err(|_| UNAVAILABLE)?
    }
}

#[cfg(test)]
#[path = "previous_tests.rs"]
mod tests;
