//! One original Worker, one explicitly public selection. These commands
//! share no review, content, authorization or polling state with the
//! main window's private workbook reader.
use super::*;
use crate::orchestration::local_workbook::public_projection::{PublicFile, Rectangle};
use serde::Deserialize;
use std::{path::PathBuf, sync::OnceLock, time::Instant};

mod input;
mod pending;
pub(super) use input::{Input, read};
pub(super) use pending::Slot;
use pending::{Offer, Pending};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    task_id: String,
    dispatch_id: Option<String>,
    subscription_id: String,
    context: String,
    command: Command,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Command {
    History {},
    Cancel {
        operation_id: String,
    },
    Choose {},
    Review {
        review: String,
        sheet: u32,
        range: String,
    },
    Check {
        review: String,
        proposal: Option<String>,
    },
    Dismiss {
        review: Option<String>,
    },
    Start {
        review: String,
        proposal: String,
        projection_digest: String,
        confirmed: bool,
        acknowledge_public_workbook: bool,
    },
}

#[derive(Clone)]
pub(super) enum Renderer {
    Main(tauri::AppHandle, u64),
    #[cfg(test)]
    Fixture,
}
impl Renderer {
    fn live(&self) -> bool {
        match self {
            Self::Main(app, epoch) => {
                crate::webview_recovery::renderer_is_current(app, "main", Some(*epoch))
            }
            #[cfg(test)]
            Self::Fixture => true,
        }
    }
}

fn uuid(text: &str) -> bool {
    Uuid::parse_str(text).is_ok_and(|v| v.get_version_num() == 4 && v.to_string() == text)
}
fn fresh() -> String {
    Uuid::new_v4().to_string()
}

pub(crate) async fn execute(
    owner: Arc<OrchestrationService>,
    window: tauri::WebviewWindow,
    request: Request,
) -> Result<Value> {
    use tauri::Manager as _;
    use tauri_plugin_dialog::DialogExt;
    if !cfg!(target_os = "linux") || window.label() != "main" {
        return Err(denied());
    }
    let app = window.app_handle().clone();
    let version = crate::webview_recovery::output_generation(&app, "main").ok_or_else(denied)?;
    let renderer = Renderer::Main(app, version);
    let vault = owner.capture_request_epoch(WORKBOOK)?;
    tokio::task::spawn_blocking(move || {
        request.apply(&owner, vault, renderer, || {
            // No application-supplied path and no private-picker fixture.
            window
                .dialog()
                .file()
                .set_parent(&window)
                .add_filter("XLSX", &["xlsx"])
                .blocking_pick_file()
                .map(|p| p.into_path().map_err(|_| denied()))
                .transpose()
        })
    })
    .await
    .map_err(|_| unavailable())?
}

impl Request {
    pub(super) fn apply(
        self,
        owner: &Arc<OrchestrationService>,
        vault: u64,
        renderer: Renderer,
        choose: impl FnOnce() -> Result<Option<PathBuf>>,
    ) -> Result<Value> {
        if !cfg!(target_os = "linux")
            || self.generation != owner.generation()
            || !owner.is_primary_writer()
            || owner.is_read_only()
            || !renderer.live()
            || self.task_id.is_empty()
            || self.task_id.len() > 128
            || !uuid(&self.context)
            || self.subscription_id.is_empty()
            || self.subscription_id.len() > 128
        {
            return Err(denied());
        }
        let dispatch = self.dispatch_id.as_deref().unwrap_or_default();
        let slot = &owner.worker_sessions.workbook;
        if let Command::Dismiss { review } = &self.command {
            if review.as_ref().is_some_and(|id| !uuid(id)) {
                return Err(denied());
            }
            slot.dismiss(
                &self.subscription_id,
                &self.context,
                &self.task_id,
                dispatch,
                review.as_deref(),
            );
            return Ok(json!({"status":"dismissed","context":self.context}));
        }
        {
            let _auth = owner.authority_guard(WORKBOOK, vault)?;
            owner.with_owner_subscription(&self.subscription_id, || Ok(()))?;
        }
        if matches!(&self.command, Command::Cancel { .. } | Command::History {}) {
            let cancel = if let Command::Cancel { operation_id } = self.command {
                if !uuid(&operation_id) || dispatch.is_empty() {
                    return Err(denied());
                }
                Some(operation_id)
            } else {
                None
            };
            let result = super::Request::workbook_control(
                self.generation,
                self.task_id,
                self.dispatch_id,
                cancel,
            )
            .apply_for(owner, vault, WORKBOOK)?;
            if !renderer.live() {
                return Err(denied());
            }
            return Ok(result);
        }
        let access = {
            let store = owner.store_guard()?;
            let access = Access::load(owner, &store, &self.task_id, dispatch, vault)?;
            if access.scope != Scope::Workbook {
                return Err(denied());
            }
            access
        };
        let mut reply = if matches!(&self.command, Command::Choose {}) {
            let _picker = slot.picker.try_lock().map_err(|_| denied())?;
            let item = Pending::issue(
                owner,
                access,
                renderer,
                self.subscription_id,
                self.context.clone(),
            )?;
            let result = item.choose(owner, choose);
            if !result.as_ref().is_ok_and(|v| v["status"] == "chosen") {
                slot.withdraw(&item);
            }
            result?
        } else {
            let id = match &self.command {
                Command::Check { review, .. }
                | Command::Review { review, .. }
                | Command::Start { review, .. } => review,
                _ => return Err(denied()),
            };
            let item = slot.find(&access, &self.subscription_id, &self.context, id)?;
            let _stage = item.gate.try_lock().map_err(|_| denied())?;
            let result = match self.command {
                Command::Review { sheet, range, .. } => item.review(owner, sheet, range),
                Command::Check { proposal, .. } => item.check(owner, proposal.as_deref()),
                Command::Start {
                    proposal,
                    projection_digest,
                    confirmed: true,
                    acknowledge_public_workbook: true,
                    ..
                } => item.start(owner, &proposal, &projection_digest),
                _ => Err(denied()),
            };
            if result.is_err() {
                slot.withdraw(&item);
            }
            result?
        };
        reply["context"] = json!(self.context);
        reply["generation"] = json!(self.generation);
        reply["taskId"] = json!(self.task_id);
        reply["dispatchId"] = json!(self.dispatch_id);
        Ok(reply)
    }
}
