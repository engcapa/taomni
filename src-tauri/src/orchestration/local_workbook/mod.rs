//! Desktop-only workbook broker. This is not a worker operation, a grant
//! to read a directory or authorization to transfer text to an agent.
use super::{
    command_authority::verify_live_mutation,
    contract::{ErrorCode, OrchestrationError},
    service::OrchestrationService,
    store::now_ms,
};
use crate::{plugin::PluginRegistry, viewer::workbook_projection as viewer};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

mod access;
pub(super) mod public_projection;
mod source;
mod ticket;
pub(super) use ticket::Manager;
use ticket::{Decision, Job, Ticket};
#[cfg(test)]
mod tests;

pub(super) fn advertised(owner: &OrchestrationService) -> bool {
    access::registry(owner).is_ok()
}

const TTL: Duration = Duration::from_secs(120);
const COMMAND: &str = "orchestration_local_workbook";
const PICKER: u8 = 0;
const CHOICE: u8 = 1;
const REVIEW: u8 = 2;
const READING: u8 = 3;
const READY: u8 = 4;
const VISIBLE: u8 = 5;
type Result<T> = std::result::Result<T, OrchestrationError>;
fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.workbookUnavailable",
    )
}
fn fresh() -> String {
    Uuid::new_v4().to_string()
}
fn uuid(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|u| u.get_version_num() == 4 && u.to_string() == id)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    subscription_id: String,
    context: String,
    command: Command,
}

#[derive(Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type",
    deny_unknown_fields
)]
enum Command {
    Choose {},
    Review {
        review: String,
        sheet: u32,
        range: String,
    },
    Read {
        review: String,
        decision: String,
        confirmed: bool,
        private_only: bool,
    },
    Reveal {
        review: String,
        decision: String,
    },
    Check {
        review: String,
    },
    Clear {
        review: Option<String>,
    },
}

struct Client {
    owner: Arc<OrchestrationService>,
    app: tauri::AppHandle,
    renderer: u64,
}

impl Job {
    fn chosen(&self, picker: impl FnOnce() -> Result<Option<Selection>>) -> Result<Value> {
        self.live()?;
        let Some(input) = picker()? else {
            return Ok(json!({"context":self.ticket.context,"cancelled":true}));
        };
        self.live()?;
        let t = &self.ticket;
        let item = source::Source::choose(self.profile()?, input, t.epoch, &|| t.live())?;
        item.read(self.profile()?, &|| t.live())?;
        t.source.set(item).map_err(|_| denied())?;
        self.publish(|| {
            let file = t.file()?;
            t.transition(PICKER, CHOICE)?;
            Ok(json!({
                "context":t.context,"review":t.id,"expiresAtMs":t.expires(),
                "name":file.name,"bytes":file.size(),"digest":file.digest,"sheets":file.sheets
            }))
        })
    }
    fn review(&self, sheet: u32, range: String) -> Result<Value> {
        let t = &self.ticket;
        t.expect(CHOICE)?;
        let target = t.file()?.range(sheet, range)?;
        self.verify_source()?;
        self.publish(|| {
            t.decision.set(target).map_err(|_| denied())?;
            let selected = t.decision.get().ok_or_else(denied)?;
            t.transition(CHOICE, REVIEW)?;
            Ok(json!({
                "context":t.context,"review":t.id,"expiresAtMs":t.expires(),
                "decision":selected.id,"sheet":selected.sheet,"range":selected.reference,
                "width":selected.area.width(),"height":selected.area.height()
            }))
        })
    }
    fn verify_source(&self) -> Result<()> {
        self.live()?;
        let t = &self.ticket;
        t.file()?.read(self.profile()?, &|| t.live())?;
        Ok(())
    }
    fn read(&self, decision: &str, confirmed: bool, private: bool) -> Result<Value> {
        let t = &self.ticket;
        let choice = t.permitted(decision, confirmed, private)?;
        t.transition(REVIEW, READING)?;
        let bytes = t.file()?.read(self.profile()?, &|| t.live())?;
        self.authorize()?;
        let result = viewer::project(&bytes, &choice.sheet, choice.area, &|| t.live())
            .map_err(|_| denied())?;
        drop(bytes);
        if result
            .iter()
            .any(|cell| !source::permitted(&cell.value, t.epoch))
        {
            return Err(denied());
        }
        self.verify_source()?;
        self.policy()?;
        self.publish(|| {
            t.transition(READING, READY)?;
            *t.output.lock().map_err(|_| denied())? = Some(result);
            Ok(json!({
                "context":t.context,"review":t.id,"decision":choice.id,"ready":true,"expiresAtMs":t.expires()
            }))
        })
    }
    fn release(&self, id: &str) -> Result<Value> {
        let t = &self.ticket;
        t.expect(READY)?;
        let choice = t.target(id)?;
        self.verify_source()?;
        self.policy()?;
        self.publish(|| {
            t.transition(READY, VISIBLE)?;
            let records = t
                .output
                .lock()
                .map_err(|_| denied())?
                .take()
                .ok_or_else(denied)?;
            Ok(json!({
                "context":t.context,"review":t.id,"decision":choice.id,"expiresAtMs":t.expires(),
                "sheet":choice.sheet,"range":choice.reference,"cells":records
            }))
        })
    }
    fn check(&self) -> Result<Value> {
        self.verify_source()?;
        let t = &self.ticket;
        let phase = t.phase.load(Ordering::Acquire);
        if phase == VISIBLE {
            self.policy()?;
        }
        if !matches!(phase, CHOICE | REVIEW | VISIBLE) {
            return Err(denied());
        }
        self.publish(|| {
            t.expect(phase)?;
            Ok(json!({
                "context":t.context,"review":t.id,"expiresAtMs":t.expires(),
                "decision":t.decision.get().map(|v|&v.id),"visible":phase==VISIBLE
            }))
        })
    }
}

enum Selection {
    Native(PathBuf),
    Sample(PathBuf),
}

// The QA bundle can stand in for just the dialog with one pinned public
// fixture. No request field, environment filename or URL can select it.
fn qa_sample(
    active: bool,
    identifier: &str,
    cache: impl FnOnce() -> Option<PathBuf>,
) -> Option<Selection> {
    if !active || identifier != crate::QA_APP_ID {
        return None;
    }
    let path = cache()?.join("agent-owner-workbook/quarterly.xlsx");
    path.is_file().then_some(Selection::Sample(path))
}

fn select(window: &tauri::WebviewWindow) -> Result<Option<Selection>> {
    use tauri::Manager as _;
    use tauri_plugin_dialog::DialogExt;
    if let Some(staged) = qa_sample(
        crate::qa_profile_active(),
        &window.app_handle().config().identifier,
        crate::resolved_cache_dir,
    ) {
        return Ok(Some(staged));
    }
    window
        .dialog()
        .file()
        .set_parent(window)
        .add_filter("XLSX", &["xlsx"])
        .blocking_pick_file()
        .map(|f| f.into_path().map(Selection::Native).map_err(|_| denied()))
        .transpose()
}

pub(crate) async fn execute(
    owner: Arc<OrchestrationService>,
    window: tauri::WebviewWindow,
    request: Request,
) -> Result<Value> {
    use tauri::Manager as _;
    let Request {
        generation,
        subscription_id: sub,
        context,
        command,
    } = request;
    if window.label() != "main"
        || generation != owner.generation()
        || !owner.is_primary_writer()
        || !uuid(&context)
        || sub.is_empty()
        || sub.len() > 128
    {
        return Err(denied());
    }
    if let Command::Clear { review } = &command {
        if review.as_ref().is_some_and(|r| !uuid(r)) {
            return Err(denied());
        }
        owner
            .local_workbook
            .clear(&sub, &context, review.as_deref());
        return Ok(json!({"context":context,"cleared":true}));
    }
    let epoch = owner.capture_request_epoch(COMMAND)?;
    let app = window.app_handle().clone();
    let renderer = crate::webview_recovery::output_generation(&app, "main").ok_or_else(denied)?;
    let client = Arc::new(Client {
        owner: owner.clone(),
        app,
        renderer,
    });
    tokio::task::spawn_blocking(move || {
        let manager = &owner.local_workbook;
        if matches!(command, Command::Choose {}) {
            let _picker = manager.picker.try_lock().map_err(|_| denied())?;
            let job = Job::begin(client, epoch, sub, context)?;
            let reply = job.chosen(|| select(&window));
            if !reply.as_ref().is_ok_and(|v| v.get("review").is_some()) {
                job.discard();
            }
            return reply;
        }
        let id = match &command {
            Command::Review { review, .. }
            | Command::Read { review, .. }
            | Command::Reveal { review, .. }
            | Command::Check { review } => review,
            _ => return Err(denied()),
        };
        let ticket = manager.get(&sub, &context, id, epoch, renderer)?;
        let job = Job { client, ticket };
        let _single = manager.reading.try_lock().map_err(|_| denied())?;
        let reply = match command {
            Command::Review { sheet, range, .. } => job.review(sheet, range),
            Command::Read {
                decision,
                confirmed,
                private_only,
                ..
            } => job.read(&decision, confirmed, private_only),
            Command::Reveal { decision, .. } => job.release(&decision),
            Command::Check { .. } => job.check(),
            _ => Err(denied()),
        };
        if reply.is_err() {
            job.discard();
        }
        reply
    })
    .await
    .map_err(|_| denied())?
}
