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
#[cfg(test)]
mod csv_tests;
mod format;
mod pair;
pub(super) mod public_archive;
use format::Format;
pub(super) mod public_projection;
mod source;
mod ticket;
#[cfg(test)]
mod word_tests;
pub(super) use ticket::Manager;
use ticket::{Decision, Grid, Job, OwnerDecision, Ticket};
#[cfg(test)]
mod tests;

pub(super) fn supports_pair() -> bool {
    cfg!(any(target_os = "linux", target_os = "macos", windows))
}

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
    #[serde(default)]
    kind: Format,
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
    ChoosePair {},
    ReviewPair {
        review: String,
    },
    ComparePair {
        review: String,
        decision: String,
        confirmed: bool,
        private_only: bool,
    },
    RevealPair {
        review: String,
        decision: String,
    },
    CheckPair {
        review: String,
        decision: Option<String>,
        visible: bool,
    },
    Review {
        review: String,
        sheet: u32,
        range: String,
    },
    ReviewTable {
        review: String,
        table: u32,
        range: String,
    },
    ReviewCsv {
        review: String,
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
        let item =
            source::Source::choose_kind(self.profile()?, input, t.epoch, &|| t.live(), t.kind)?;
        item.read(self.profile()?, &|| t.live())?;
        t.source.set(item).map_err(|_| denied())?;
        self.publish(|| {
            let file = t.file()?;
            t.transition(PICKER, CHOICE)?;
            let mut metadata = json!({
                "context":t.context,"review":t.id,"expiresAtMs":t.expires(),
                "name":file.name,"bytes":file.size(),"digest":file.digest
            });
            match t.kind {
                Format::Workbook => metadata["sheets"] = json!(file.sheets),
                Format::WordTable => metadata["tables"] = json!(file.tables),
                Format::Csv => metadata["layout"] = json!(file.layout.ok_or_else(denied)?),
                Format::FilePair => return Err(denied()),
            }
            Ok(metadata)
        })
    }
    fn review(&self, index: u32, range: String) -> Result<Value> {
        let t = &self.ticket;
        t.expect(CHOICE)?;
        let target = t.file()?.owner_range(index, range)?;
        self.verify_source()?;
        self.publish(|| {
            t.decision.set(target).map_err(|_| denied())?;
            let selected = t.decision.get().ok_or_else(denied)?;
            t.transition(CHOICE, REVIEW)?;
            Ok(selected.describe(json!({
                "context":t.context,"review":t.id,"expiresAtMs":t.expires(),
                "decision":selected.id,"range":selected.reference,
                "width":selected.area.width(),"height":selected.area.height()
            })))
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
        let result = choice.project(&bytes, &|| t.live())?;
        drop(bytes);
        t.kind.check_output(&result, t.epoch)?;
        self.verify_source()?;
        self.policy()?;
        t.file()?.same_object()?;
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
        t.file()?.same_object()?;
        self.publish(|| {
            t.transition(READY, VISIBLE)?;
            let records = t
                .output
                .lock()
                .map_err(|_| denied())?
                .take()
                .ok_or_else(denied)?;
            Ok(choice.describe(json!({
                "context":t.context,"review":t.id,"decision":choice.id,"expiresAtMs":t.expires(),
                "range":choice.reference,"cells":records
            })))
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
        t.file()?.same_object()?;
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
    kind: Format,
    active: bool,
    identifier: &str,
    cache: impl FnOnce() -> Option<PathBuf>,
) -> Option<Selection> {
    if !active || identifier != crate::QA_APP_ID {
        return None;
    }
    let path = cache()?.join(match kind {
        Format::Workbook => "agent-owner-workbook/quarterly.xlsx",
        Format::WordTable => "agent-owner-word-table/planning-notes.docx",
        Format::Csv => "agent-owner-csv/orchard.csv",
        Format::FilePair => return None,
    });
    path.is_file().then_some(Selection::Sample(path))
}

fn select(window: &tauri::WebviewWindow, kind: Format) -> Result<Option<Selection>> {
    use tauri::Manager as _;
    use tauri_plugin_dialog::DialogExt;
    if let Some(staged) = qa_sample(
        kind,
        crate::qa_profile_active(),
        &window.app_handle().config().identifier,
        crate::resolved_cache_dir,
    ) {
        return Ok(Some(staged));
    }
    if kind == Format::FilePair {
        return Err(denied());
    }
    let ext = kind.extension().trim_start_matches('.');
    window
        .dialog()
        .file()
        .set_parent(window)
        .add_filter(ext.to_ascii_uppercase(), &[ext])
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
        kind,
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
    kind.accepts(&command)?;
    if let Command::Clear { review } = &command {
        if review.as_ref().is_some_and(|r| !uuid(r)) {
            return Err(denied());
        }
        owner
            .local_workbook
            .clear(&sub, &context, review.as_deref(), kind);
        return Ok(kind.mark(json!({"context":context,"cleared":true})));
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
        if matches!(command, Command::Choose {} | Command::ChoosePair {}) {
            let _picker = manager.picker.try_lock().map_err(|_| denied())?;
            let job = Job::begin(client, epoch, sub, context, kind)?;
            let reply = if kind == Format::FilePair {
                job.pair_chosen(|| pair::select(&window))
            } else {
                job.chosen(|| select(&window, kind))
            };
            if !reply.as_ref().is_ok_and(|v| v.get("review").is_some()) {
                job.discard();
            }
            return reply.map(|v| kind.mark(v));
        }
        let id = match &command {
            Command::Review { review, .. }
            | Command::ReviewTable { review, .. }
            | Command::ReviewCsv { review, .. }
            | Command::ReviewPair { review }
            | Command::ComparePair { review, .. }
            | Command::RevealPair { review, .. }
            | Command::CheckPair { review, .. }
            | Command::Read { review, .. }
            | Command::Reveal { review, .. }
            | Command::Check { review } => review,
            _ => return Err(denied()),
        };
        let ticket = manager.get(&sub, &context, id, epoch, renderer)?;
        ticket.confirm_format(kind)?;
        let job = Job { client, ticket };
        let _single = manager.reading.try_lock().map_err(|_| denied())?;
        let reply = match command {
            Command::Review { sheet, range, .. } => job.review(sheet, range),
            Command::ReviewTable { table, range, .. } => job.review(table, range),
            Command::ReviewCsv { range, .. } => job.review(1, range),
            Command::ReviewPair { .. } => job.review_pair(),
            Command::ComparePair {
                decision,
                confirmed,
                private_only,
                ..
            } => job.compare_pair(&decision, confirmed, private_only),
            Command::RevealPair { decision, .. } => job.reveal_pair(&decision),
            Command::CheckPair {
                decision, visible, ..
            } => job.check_pair(decision.as_deref(), visible),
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
        reply.map(|v| kind.mark(v))
    })
    .await
    .map_err(|_| denied())?
}
