//! Fixed status from one confirmed settlement. Review tokens are held only
//! by the original main renderer. They cannot authorize background work.
use super::*;
use crate::orchestration::{
    command_authority::verify_live_mutation,
    store::{OrchestrationStore, now_ms},
};
use proof::Source;
use receipt::{Attempt, Outcome, Status};
use serde::Serialize;
use serde_json::json;
use std::time::{Duration, Instant};
use uuid::Uuid;

mod lifecycle;
mod proof;
mod receipt;
mod transport;

const COMMAND: &str = "orchestration_local_notice";
const TTL: i64 = 30_000;

fn fresh() -> String {
    Uuid::new_v4().to_string()
}
fn uuid(s: &str) -> bool {
    Uuid::parse_str(s).is_ok_and(|v| v.get_version_num() == 4 && v.to_string() == s)
}
fn id(s: &str, prefix: &str) -> bool {
    s.strip_prefix(prefix).is_some_and(|part| {
        Uuid::parse_str(part)
            .is_ok_and(|v| v.get_version_num() == 4 && v.simple().to_string() == part)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum StatusKind {
    Completed,
    Failed,
}
impl StatusKind {
    fn wire(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Language {
    #[serde(rename = "en")]
    English,
    #[serde(rename = "zh-CN")]
    Chinese,
}
impl Language {
    fn body(self, status: StatusKind) -> &'static str {
        match (self, status) {
            (Self::English, StatusKind::Completed) => "A task completed.",
            (Self::English, StatusKind::Failed) => "A task failed.",
            (Self::Chinese, StatusKind::Completed) => "一项任务已完成。",
            (Self::Chinese, StatusKind::Failed) => "一项任务失败。",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Target {
    run_id: String,
    task_id: String,
    revision: String,
    attempt: u32,
    updated_at_ms: i64,
    state: StatusKind,
}
impl Target {
    fn check(&self) -> Result<()> {
        if !id(&self.run_id, "run-")
            || !id(&self.task_id, "task-")
            || self.attempt == 0
            || !self
                .revision
                .parse::<i64>()
                .is_ok_and(|v| v > 0 && v.to_string() == self.revision)
            || self.updated_at_ms <= 0
            || self.updated_at_ms >= 8_640_000_000_000_000
        {
            return Err(denied());
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Binding {
    generation: String,
    subscription_id: String,
    context: String,
    target: Target,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    binding: Binding,
    command: Command,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Command {
    Status {},
    Review {
        language: Language,
    },
    Cancel {
        review: String,
    },
    Submit {
        review: String,
        language: Language,
        confirmed: bool,
    },
}

#[derive(Clone, PartialEq, Eq)]
struct Owner {
    binding: Binding,
    renderer: u64,
    epoch: u64,
}

impl Owner {
    fn capture(
        service: &OrchestrationService,
        window: &str,
        renderer: u64,
        binding: Binding,
    ) -> Result<Self> {
        if window != "main"
            || !service.is_primary_writer()
            || service.is_read_only()
            || binding.generation != service.generation()
            || !id(&binding.subscription_id, "sub-")
            || !uuid(&binding.context)
        {
            return Err(denied());
        }
        binding.target.check()?;
        let epoch = service.capture_request_epoch(COMMAND)?;
        service.with_owner_subscription(&binding.subscription_id, || Ok(()))?;
        Ok(Self {
            binding,
            epoch,
            renderer,
        })
    }
}

struct Ticket {
    owner: Owner,
    language: Language,
    source: Source,
    endpoint: transport::Endpoint,
    token: String,
    started: i64,
    timer: Instant,
}
impl Ticket {
    fn expires(&self) -> i64 {
        self.started.saturating_add(TTL)
    }
    fn live(&self, now: i64) -> bool {
        (self.started..self.expires()).contains(&now)
            && self.timer.elapsed() < Duration::from_millis(TTL as u64)
    }
    fn view(&self) -> Value {
        json!({"status":"review","review":self.token,"language":self.language,
            "title":"Taomni","body":self.language.body(self.owner.binding.target.state),"expiresAtMs":self.expires()})
    }
}

pub(super) struct Pending {
    ticket: Arc<Ticket>,
    claimed: bool,
}
impl Pending {
    pub(super) fn subscription(&self) -> &str {
        &self.ticket.owner.binding.subscription_id
    }
}

impl Manager {
    fn stage(&self, ticket: Ticket) -> Result<Value> {
        let mut guard = self.pending.lock().map_err(|_| denied())?;
        let now = now_ms();
        if guard.as_ref().is_some_and(|v| v.ticket.live(now)) || !ticket.live(now) {
            return Err(denied());
        }
        let reply = ticket.view();
        *guard = Some(Pending {
            ticket: Arc::new(ticket),
            claimed: false,
        });
        Ok(reply)
    }
    fn cancel(&self, owner: &Owner, review: &str) -> Result<Value> {
        let mut guard = self.pending.lock().map_err(|_| denied())?;
        if !guard
            .as_ref()
            .is_some_and(|p| p.ticket.owner == *owner && p.ticket.token == review)
        {
            return Err(denied());
        }
        guard.take();
        Ok(json!({"status":"cancelled","review":review}))
    }
    fn claim(&self, owner: &Owner, review: &str, language: Language) -> Result<Arc<Ticket>> {
        let mut guard = self.pending.lock().map_err(|_| denied())?;
        let pending = guard.as_mut().ok_or_else(denied)?;
        let t = &pending.ticket;
        if pending.claimed
            || t.token != review
            || t.owner != *owner
            || t.language != language
            || !t.live(now_ms())
        {
            return Err(denied());
        }
        pending.claimed = true;
        Ok(Arc::clone(t))
    }
    fn guarded<T>(
        &self,
        t: &Arc<Ticket>,
        take: bool,
        authorize: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let mut guard = self.pending.lock().map_err(|_| denied())?;
        if !guard
            .as_ref()
            .is_some_and(|p| p.claimed && Arc::ptr_eq(&p.ticket, t))
            || !t.live(now_ms())
        {
            return Err(denied());
        }
        if take {
            guard.take();
        }
        authorize()
    }
    fn finish(&self, t: &Arc<Ticket>) {
        if let Ok(mut guard) = self.pending.lock()
            && guard.as_ref().is_some_and(|p| Arc::ptr_eq(&p.ticket, t))
        {
            guard.take();
        }
    }
}

fn shell_document(url: &tauri::Url, development: bool) -> bool {
    url.username().is_empty()
        && url.password().is_none()
        && url.host_str() == Some("localhost")
        && matches!(url.path(), "/" | "/index.html")
        && ((url.scheme() == "tauri" && url.port().is_none())
            || (development && url.scheme() == "http" && url.port() == Some(1980)))
}

enum Window {
    Main(tauri::AppHandle),
    #[cfg(test)]
    Fixture(std::sync::atomic::AtomicU64),
}

impl Window {
    // Resolve the document before taking a writer or admission gate. A
    // window label alone is not proof of a trusted desktop document.
    fn local(&self) -> bool {
        use tauri::Manager as _;
        match self {
            Self::Main(app) => app
                .get_webview_window("main")
                .and_then(|w| w.url().ok())
                .is_some_and(|url| shell_document(&url, tauri::is_dev())),
            #[cfg(test)]
            Self::Fixture(_) => true,
        }
    }

    fn current(&self, generation: u64) -> bool {
        match self {
            Self::Main(app) => {
                crate::webview_recovery::renderer_is_current(app, "main", Some(generation))
            }
            #[cfg(test)]
            Self::Fixture(v) => v.load(std::sync::atomic::Ordering::Acquire) == generation,
        }
    }
    fn enqueue(&self, generation: u64, submit: impl FnOnce() -> bool) -> Result<bool> {
        match self {
            Self::Main(app) => {
                let mut submitted = None;
                crate::webview_recovery::register_output(app, "main", Some(generation), || {
                    submitted = Some(submit());
                    Ok(())
                })
                .map_err(|_| denied())?;
                submitted.ok_or_else(denied)
            }
            #[cfg(test)]
            Self::Fixture(_) if self.current(generation) => Ok(submit()),
            #[cfg(test)]
            Self::Fixture(_) => Err(denied()),
        }
    }
}

struct Client {
    service: Arc<OrchestrationService>,
    window: Window,
    original: Owner,
}

pub(super) async fn execute(
    service: Arc<OrchestrationService>,
    window: tauri::WebviewWindow,
    vault: Arc<crate::vault::Vault>,
    request: Request,
) -> Result<Value> {
    use tauri::Manager as _;
    if window.label() != "main"
        || !window
            .url()
            .is_ok_and(|u| shell_document(&u, tauri::is_dev()))
    {
        return Err(denied());
    }
    let app = window.app_handle().clone();
    let renderer = crate::webview_recovery::output_generation(&app, "main").ok_or_else(denied)?;
    let original = Owner::capture(&service, window.label(), renderer, request.binding)?;
    let unlocked = tokio::task::spawn_blocking(move || {
        vault
            .status()
            .is_ok_and(|v| v.state == crate::vault::VaultStateKind::Unlocked)
    })
    .await
    .map_err(|_| denied())?;
    if !unlocked {
        return Err(denied());
    }
    Client {
        service,
        window: Window::Main(app),
        original,
    }
    .run(request.command)
    .await
}

#[cfg(test)]
mod hosted;
#[cfg(test)]
mod tests;
