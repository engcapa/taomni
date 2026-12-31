//! One original Worker, one explicitly public selection. These commands
//! share no review, content, authorization or polling state with the
//! main window's private workbook reader.
use super::*;
use crate::orchestration::local_workbook::public_projection::{PublicFile, Rectangle};
use serde::Deserialize;
use std::{path::PathBuf, sync::OnceLock, time::Instant};

mod archive;
mod control;
mod differences;
mod input;
mod pending;
mod word;
pub(super) use input::{Input, read};
pub(super) use pending::Slot;
use pending::{Offer, Pending, Preview};

#[derive(Deserialize, Default, Clone, Copy)]
#[serde(try_from = "String")]
enum Purpose {
    #[default]
    Cells,
    Differences,
    WordTable,
    ArchiveMembers,
}
impl TryFrom<String> for Purpose {
    type Error = &'static str;
    fn try_from(value: String) -> std::result::Result<Self, Self::Error> {
        if value == "differences" {
            Ok(Self::Differences)
        } else if value == "publicArchive" {
            Ok(Self::ArchiveMembers)
        } else if value == "publicWordTable" {
            Ok(Self::WordTable)
        } else {
            Err("unsupported workbook operation")
        }
    }
}
impl Purpose {
    fn scope(self) -> Scope {
        match self {
            Self::Cells => Scope::Workbook,
            Self::Differences => Scope::WorkbookDifferences,
            Self::WordTable => Scope::WordTable,
            Self::ArchiveMembers => Scope::ArchiveMembers,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    #[serde(default)]
    purpose: Purpose,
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
    ReviewArchiveMembers {
        review: String,
        member_numbers: Vec<u32>,
    },
    StartArchiveMembers {
        review: String,
        proposal: String,
        projection_digest: String,
        confirmed: bool,
        acknowledge_public_names: bool,
        acknowledge_recipient: bool,
    },
    ReviewPublicTable {
        review: String,
        table: u32,
        range: String,
    },
    StartPublicTable {
        review: String,
        proposal: String,
        projection_digest: String,
        confirmed: bool,
        acknowledge_public_table: bool,
        acknowledge_recipient: bool,
    },
    Compare {
        review: String,
        baseline: u32,
        candidate: u32,
        range: String,
    },
    StartComparison {
        review: String,
        proposal: String,
        projection_digest: String,
        confirmed: bool,
        acknowledge_baseline: bool,
        acknowledge_candidate: bool,
        acknowledge_differences: bool,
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
    let word = matches!(request.purpose, Purpose::WordTable);
    let archive = matches!(request.purpose, Purpose::ArchiveMembers);
    tokio::task::spawn_blocking(move || {
        request.apply(&owner, vault, renderer, || {
            // No application-supplied path and no private-picker fixture.
            let picker = window.dialog().file().set_parent(&window);
            let picker = if archive {
                picker.add_filter("ZIP", &["zip"])
            } else if word {
                picker.add_filter("DOCX", &["docx"])
            } else {
                picker.add_filter("XLSX", &["xlsx"])
            };
            picker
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
        if matches!(self.purpose, Purpose::Cells) {
            return self.proceed(owner, vault, renderer, choose);
        }
        let purpose = self.purpose;
        let is_dismiss = matches!(&self.command, Command::Dismiss { .. });
        let sub = self.subscription_id.clone();
        let mut reply = self.proceed(owner, vault, renderer.clone(), choose)?;
        if !is_dismiss {
            let _auth = owner.authority_guard(WORKBOOK, vault)?;
            owner.with_owner_subscription(&sub, || Ok(()))?;
            if !renderer.live() {
                return Err(denied());
            }
        }
        reply["purpose"] = json!(match purpose {
            Purpose::Differences => "differences",
            Purpose::WordTable => "publicWordTable",
            Purpose::ArchiveMembers => "publicArchive",
            Purpose::Cells => return Err(denied()),
        });
        reply["subscriptionId"] = json!(sub);
        Ok(reply)
    }

    fn proceed(
        self,
        owner: &Arc<OrchestrationService>,
        vault: u64,
        renderer: Renderer,
        choose: impl FnOnce() -> Result<Option<PathBuf>>,
    ) -> Result<Value> {
        let scope = self.purpose.scope();
        let dispatch = self.dispatch_id.as_deref().unwrap_or_default();
        let slot = &owner.worker_sessions.workbook;
        if let Command::Dismiss { review } = &self.command {
            if review.as_ref().is_some_and(|id| !uuid(id)) {
                return Err(denied());
            }
            slot.dismiss(
                scope,
                &self.subscription_id,
                &self.context,
                &self.task_id,
                dispatch,
                review.as_deref(),
            );
            if matches!(
                scope,
                Scope::WorkbookDifferences | Scope::WordTable | Scope::ArchiveMembers
            ) {
                return Ok(
                    json!({"status":"dismissed","context":self.context,"generation":self.generation,
                    "taskId":self.task_id,"dispatchId":self.dispatch_id,"review":review}),
                );
            }
            return Ok(json!({"status":"dismissed","context":self.context}));
        }
        {
            let _auth = owner.authority_guard(WORKBOOK, vault)?;
            owner.with_owner_subscription(&self.subscription_id, || Ok(()))?;
        }
        if matches!(&self.command, Command::Cancel { .. } | Command::History {}) {
            let cancel = if let Command::Cancel { operation_id } = &self.command {
                if !uuid(operation_id) || dispatch.is_empty() {
                    return Err(denied());
                }
                Some(operation_id.clone())
            } else {
                None
            };
            if matches!(
                scope,
                Scope::WorkbookDifferences | Scope::WordTable | Scope::ArchiveMembers
            ) {
                let mut result = control::control(owner, &self, vault, cancel.as_deref())?;
                result["generation"] = json!(self.generation);
                result["context"] = json!(self.context);
                result["taskId"] = json!(self.task_id);
                result["dispatchId"] = json!(self.dispatch_id);
                return Ok(result);
            }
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
            if access.scope != scope {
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
                | Command::Compare { review, .. }
                | Command::StartComparison { review, .. }
                | Command::ReviewPublicTable { review, .. }
                | Command::ReviewArchiveMembers { review, .. }
                | Command::StartArchiveMembers { review, .. }
                | Command::StartPublicTable { review, .. }
                | Command::Start { review, .. } => review,
                _ => return Err(denied()),
            };
            let item = slot.find(&access, &self.subscription_id, &self.context, id)?;
            let _stage = item.gate.try_lock().map_err(|_| denied())?;
            let result = match self.command {
                Command::Review { sheet, range, .. } if scope == Scope::Workbook => {
                    item.review(owner, sheet, range)
                }
                Command::ReviewArchiveMembers { member_numbers, .. }
                    if scope == Scope::ArchiveMembers =>
                {
                    item.review_archive(owner, member_numbers)
                }
                Command::StartArchiveMembers {
                    proposal,
                    projection_digest,
                    confirmed: true,
                    acknowledge_public_names: true,
                    acknowledge_recipient: true,
                    ..
                } if scope == Scope::ArchiveMembers => {
                    item.start(owner, &proposal, &projection_digest)
                }
                Command::ReviewPublicTable { table, range, .. } if scope == Scope::WordTable => {
                    item.review_table(owner, table, range)
                }
                Command::StartPublicTable {
                    proposal,
                    projection_digest,
                    confirmed: true,
                    acknowledge_public_table: true,
                    acknowledge_recipient: true,
                    ..
                } if scope == Scope::WordTable => item.start(owner, &proposal, &projection_digest),
                Command::Compare {
                    baseline,
                    candidate,
                    range,
                    ..
                } if scope == Scope::WorkbookDifferences => {
                    item.compare(owner, baseline, candidate, range)
                }
                Command::StartComparison {
                    proposal,
                    projection_digest,
                    confirmed: true,
                    acknowledge_baseline: true,
                    acknowledge_candidate: true,
                    acknowledge_differences: true,
                    ..
                } if scope == Scope::WorkbookDifferences => {
                    item.start(owner, &proposal, &projection_digest)
                }
                Command::Check { proposal, .. } => item.check(owner, proposal.as_deref()),
                Command::Start {
                    proposal,
                    projection_digest,
                    confirmed: true,
                    acknowledge_public_workbook: true,
                    ..
                } if scope == Scope::Workbook => item.start(owner, &proposal, &projection_digest),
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
