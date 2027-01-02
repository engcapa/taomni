//! One private local WAV. Only the original owner can allow this file
//! to reach the signed offline decoder. The IPC never accepts a path,
//! audio bytes, model, endpoint, prompt or caller-supplied transcript.
use super::{
    command_authority::verify_live_mutation,
    contract::{ErrorCode, OrchestrationError},
    service::OrchestrationService,
    store::now_ms,
};
use crate::{
    ai::AppAiCtx,
    asr::manager::AsrManager,
    plugin::{LifecycleState, PluginRegistry, agent_voice},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};
use taomni_local_voice_api::{ModelSelection, SLUG};
use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zeroize::Zeroizing;

mod authority;
mod input;
mod model_check;
#[cfg(test)]
mod tests;
mod transport;

const COMMAND: &str = "orchestration_local_voice";
const TTL: u64 = 120;
const CHOOSING: u8 = 0;
const REVIEW: u8 = 1;
const RUNNING: u8 = 2;
const READY: u8 = 3;
const VISIBLE: u8 = 4;

type Result<T> = std::result::Result<T, OrchestrationError>;
fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.localVoiceUnavailable",
    )
}
fn uuid(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|v| v.get_version_num() == 4 && v.to_string() == value)
}
fn module(owner: &OrchestrationService) -> Result<Arc<PluginRegistry>> {
    let registry = owner.live_plugin_registry().ok_or_else(denied)?;
    let record = registry.get(SLUG).ok_or_else(denied)?;
    if !owner.is_primary_writer()
        || owner.is_read_only()
        || owner.is_vault_locked()
        || record.state != LifecycleState::Enabled
        || !agent_voice::supports(&record.manifest)
        || owner
            .data_dir()
            .ok_or_else(denied)?
            .canonicalize()
            .map_err(|_| denied())?
            != registry.data_profile().map_err(|_| denied())?.path()
    {
        return Err(denied());
    }
    Ok(registry)
}
pub(super) fn advertised(owner: &OrchestrationService) -> bool {
    module(owner).is_ok()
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
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Command {
    Choose {},
    InspectModel {
        confirmed: bool,
    },
    Transcribe {
        review: String,
        confirmed: bool,
        acknowledge_local: bool,
    },
    Reveal {
        review: String,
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
    ai: Arc<RwLock<AppAiCtx>>,
    renderer: u64,
}
struct Selected {
    file: input::Choice,
    plugin: agent_voice::Reader,
}
struct Ticket {
    epoch: u64,
    renderer: u64,
    subscription: String,
    context: String,
    id: String,
    operation: String,
    authorized_at: OnceLock<i64>,
    started: i64,
    until: Instant,
    phase: AtomicU8,
    cancel: CancellationToken,
    registry: Weak<PluginRegistry>,
    engine: Weak<AsrManager>,
    selection: ModelSelection,
    selected: OnceLock<Selected>,
    text: Mutex<Option<Zeroizing<String>>>,
}
impl Ticket {
    fn expires(&self) -> i64 {
        self.started + (TTL * 1000) as i64
    }
    fn live(&self) -> bool {
        !self.cancel.is_cancelled()
            && Instant::now() < self.until
            && (self.started..self.expires()).contains(&now_ms())
    }
    fn bound(
        &self,
        subscription: &str,
        context: &str,
        id: &str,
        epoch: u64,
        renderer: u64,
    ) -> bool {
        self.epoch == epoch
            && self.renderer == renderer
            && self.id == id
            && self.context == context
            && self.subscription == subscription
            && self.live()
    }
    fn stop(&self) {
        self.cancel.cancel();
        self.text.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
    fn transition(&self, from: u8, to: u8) -> Result<()> {
        transition(&self.phase, from, to)
    }
    fn choice(&self) -> Result<&Selected> {
        self.selected.get().ok_or_else(denied)
    }
}
fn transition(phase: &AtomicU8, from: u8, to: u8) -> Result<()> {
    if !matches!(
        (from, to),
        (CHOOSING, REVIEW) | (REVIEW, RUNNING) | (RUNNING, READY) | (READY, VISIBLE)
    ) {
        return Err(denied());
    }
    phase
        .compare_exchange(from, to, Ordering::AcqRel, Ordering::Acquire)
        .map(|_| ())
        .map_err(|_| denied())
}

#[derive(Default)]
struct Active {
    item: Option<Arc<Ticket>>,
    withdrawn: VecDeque<(String, String)>,
}
impl Active {
    fn remember(&mut self, subscription: &str, context: &str) {
        if self.withdrawn.len() >= 128 {
            self.withdrawn.pop_front();
        }
        self.withdrawn
            .push_back((subscription.into(), context.into()));
    }
    fn used(&self, subscription: &str, context: &str) -> bool {
        self.withdrawn
            .iter()
            .any(|(s, c)| s == subscription && c == context)
    }
}
#[derive(Default)]
pub(super) struct Manager {
    active: Mutex<Active>,
    picker: Mutex<()>,
}
impl Manager {
    pub(super) fn revoke(&self) {
        self.withdraw(None);
    }
    pub(super) fn unsubscribe(&self, subscription: &str) {
        self.withdraw(Some(subscription));
    }
    fn withdraw(&self, subscription: Option<&str>) {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if active
            .item
            .as_ref()
            .is_some_and(|job| subscription.is_some_and(|id| id != job.subscription))
        {
            return;
        }
        if let Some(job) = active.item.take() {
            active.remember(&job.subscription, &job.context);
            job.stop();
        }
    }
    fn clear(&self, subscription: &str, context: &str, review: Option<&str>) {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if active.item.as_ref().is_some_and(|t| {
            t.subscription == subscription
                && t.context == context
                && review.is_none_or(|id| t.id == id)
        }) {
            if let Some(item) = active.item.take() {
                item.stop();
            }
            active.remember(subscription, context);
        } else if review.is_none() && !active.used(subscription, context) {
            // Cancellation can overtake a queued chooser.
            active.remember(subscription, context);
        }
    }
    fn register(&self, ticket: Arc<Ticket>) -> Result<()> {
        let mut active = self.active.lock().map_err(|_| denied())?;
        if active.used(&ticket.subscription, &ticket.context)
            || active.item.as_ref().is_some_and(|prior| {
                prior.context == ticket.context && prior.subscription == ticket.subscription
            })
        {
            return Err(denied());
        }
        if let Some(old) = active.item.replace(ticket) {
            active.remember(&old.subscription, &old.context);
            old.stop();
        }
        Ok(())
    }
    fn get(
        &self,
        subscription: &str,
        context: &str,
        id: &str,
        epoch: u64,
        renderer: u64,
    ) -> Result<Arc<Ticket>> {
        self.active
            .lock()
            .map_err(|_| denied())?
            .item
            .as_ref()
            .filter(|t| {
                t.bound(subscription, context, id, epoch, renderer) && t.selected.get().is_some()
            })
            .cloned()
            .ok_or_else(denied)
    }
}

#[derive(Clone)]
struct Job {
    client: Arc<Client>,
    ticket: Arc<Ticket>,
}

impl Job {
    fn discard(&self) {
        self.client.owner.local_voice.clear(
            &self.ticket.subscription,
            &self.ticket.context,
            Some(&self.ticket.id),
        );
    }
    fn choose(&self, picker: impl FnOnce() -> Result<Option<PathBuf>>) -> Result<Value> {
        let t = &self.ticket;
        self.live()?;
        let Some(path) = picker()? else {
            return Ok(json!({"context":t.context,"cancelled":true}));
        };
        self.live()?;
        let file = input::Choice::capture(self.profile()?, &path, &t.selection, &|| t.live())?;
        self.live()?;
        let registry = self.registry()?;
        let record = registry.get(SLUG).ok_or_else(denied)?;
        let plugin = agent_voice::Reader::bind(&registry, &record).map_err(|_| denied())?;
        file.check(self.profile()?)?;
        t.selected
            .set(Selected { file, plugin })
            .map_err(|_| denied())?;
        self.publish(|| {
            let f = &t.choice()?.file;
            t.transition(CHOOSING, REVIEW)?;
            Ok(json!({
                "context": t.context, "review": t.id, "expiresAtMs": t.expires(),
                "name": f.name, "bytes": f.bytes(), "samples": f.count(), "digest": f.digest,
                "moduleVersion": agent_voice::VERSION,
                "model": t.selection.model_id, "language": t.selection.language
            }))
        })
    }

    fn readback(&self, reveal: bool) -> Result<Value> {
        self.live()?;
        let t = &self.ticket;
        let current = t.choice()?;
        current.file.check(self.profile()?)?;
        if reveal || t.phase.load(Ordering::Acquire) == VISIBLE {
            current.file.verify_audio(self.profile()?)?;
            self.policy()?;
        }
        if reveal {
            current
                .plugin
                .reverify(&self.registry()?)
                .map_err(|_| denied())?;
        }
        self.publish(|| {
            let mut result =
                json!({"context":t.context,"review":t.id,"expiresAtMs":t.expires(),"current":true});
            if reveal {
                t.transition(READY, VISIBLE)?;
                let text = t
                    .text
                    .lock()
                    .map_err(|_| denied())?
                    .take()
                    .ok_or_else(denied)?;
                result["text"] = json!(text.as_str());
            }
            result["visible"] = json!(t.phase.load(Ordering::Acquire) == VISIBLE);
            Ok(result)
        })
    }
}

fn qa_source(window: &tauri::WebviewWindow) -> Option<PathBuf> {
    use tauri::Manager;
    // The signed-module runner stages a single canonical WAV from the
    // pinned speech fixture. No environment-supplied audio file or IPC
    // path is accepted. All review and authorization checks still apply.
    if !crate::qa_profile_active() || window.app_handle().config().identifier != crate::QA_APP_ID {
        return None;
    }
    let path = crate::resolved_cache_dir()?.join("taomni/agent-voice-fixture/brief.wav");
    path.is_file().then_some(path)
}

pub(crate) async fn execute(
    owner: Arc<OrchestrationService>,
    window: tauri::WebviewWindow,
    ai: Arc<RwLock<AppAiCtx>>,
    req: Request,
) -> Result<Value> {
    use tauri::Manager;
    let Request {
        generation,
        subscription_id,
        context,
        command,
    } = req;
    if window.label() != "main"
        || generation != owner.generation()
        || !owner.is_primary_writer()
        || subscription_id.is_empty()
        || subscription_id.len() > 128
        || !uuid(&context)
    {
        return Err(denied());
    }
    if let Command::Clear { review } = &command {
        if review.as_ref().is_some_and(|r| !uuid(r)) {
            return Err(denied());
        }
        owner
            .local_voice
            .clear(&subscription_id, &context, review.as_deref());
        return Ok(json!({"context":context,"cleared":true}));
    }
    let epoch = owner.capture_request_epoch(COMMAND)?;
    let app = window.app_handle().clone();
    let renderer = crate::webview_recovery::output_generation(&app, "main").ok_or_else(denied)?;
    let client = Arc::new(Client {
        owner: owner.clone(),
        app,
        ai,
        renderer,
    });
    if let Command::InspectModel { confirmed } = &command {
        if !confirmed {
            return Err(denied());
        }
        return tokio::task::spawn_blocking(move || {
            let job = Job::begin(client, epoch, subscription_id, context)?;
            let _withdraw = scopeguard::guard(job.clone(), |job| job.discard());
            job.inspect_model()
        })
        .await
        .map_err(|_| denied())?;
    }
    if matches!(&command, Command::Choose {}) {
        return tokio::task::spawn_blocking(move || {
            use tauri_plugin_dialog::DialogExt;
            let _picker = owner.local_voice.picker.try_lock().map_err(|_| denied())?;
            let job = Job::begin(client, epoch, subscription_id, context)?;
            let result = job.choose(|| {
                if let Some(path) = qa_source(&window) {
                    return Ok(Some(path));
                }
                window
                    .dialog()
                    .file()
                    .set_parent(&window)
                    .add_filter("WAV", &["wav"])
                    .blocking_pick_file()
                    .map(|f| f.into_path().map_err(|_| denied()))
                    .transpose()
            });
            if !result.as_ref().is_ok_and(|v| v.get("review").is_some()) {
                job.discard();
            }
            result
        })
        .await
        .map_err(|_| denied())?;
    }
    let id = match &command {
        Command::Transcribe { review, .. }
        | Command::Check { review }
        | Command::Reveal { review } => review,
        _ => return Err(denied()),
    };
    let ticket = owner
        .local_voice
        .get(&subscription_id, &context, id, epoch, renderer)?;
    let job = Job { client, ticket };
    let result = match command {
        Command::Transcribe {
            confirmed,
            acknowledge_local,
            ..
        } => {
            if !confirmed || !acknowledge_local {
                job.discard();
                return Err(denied());
            }
            job.ticket.transition(REVIEW, RUNNING)?;
            job.transcribe().await
        }
        Command::Check { .. } | Command::Reveal { .. } => {
            let read = job.clone();
            let reveal = matches!(command, Command::Reveal { .. });
            tokio::task::spawn_blocking(move || read.readback(reveal))
                .await
                .map_err(|_| denied())?
        }
        _ => Err(denied()),
    };
    if result.is_err() {
        job.discard();
    }
    result
}
