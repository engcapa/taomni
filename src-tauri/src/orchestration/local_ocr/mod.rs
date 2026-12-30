//! Only an unlocked main window may review one local PNG or explicitly
//! capture a region. OCR requires a separate decision for that image.
//! This endpoint accepts no path, image bytes, model choice or OCR text.
use super::{
    command_authority::verify_live_mutation,
    contract::{ErrorCode, OrchestrationError},
    domain_auth::authorize_domain_action,
    policy::{GrantScope, SensitivityLabel},
    service::OrchestrationService,
    store::now_ms,
};
use crate::plugin::{FrontendPin, LifecycleState, ModuleManifest, PluginRegistry};
use base64::{Engine, engine::general_purpose::STANDARD};
use image_input::Choice;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};
use taomni_plugin_services::OperationKind;
use taomni_screenshot_api::SLUG;
use uuid::Uuid;

mod image_input;
mod region;

pub(super) use region::available as region_available;
#[cfg(test)]
mod tests;

const COMMAND: &str = "orchestration_local_ocr";
const ACTION: &str = "ocr.recognize";
const VERSION: &str = "0.1.6";
const TTL: u64 = 120;
const ISSUED: u8 = 0;
const LOADING: u8 = 1;
const DELIVERED: u8 = 2;
const VISIBLE: u8 = 3;
const ASSETS: &[&str] = &[
    "frontend/index.js",
    "frontend/screenshot-ocr/worker.min.js",
    "frontend/screenshot-ocr/eng.traineddata.gz",
    "frontend/screenshot-ocr/chi_sim.traineddata.gz",
    "frontend/screenshot-ocr/tesseract-core-lstm.wasm.js",
    "frontend/screenshot-ocr/tesseract-core-simd-lstm.wasm.js",
    "frontend/screenshot-ocr/tesseract-core-lstm.wasm",
    "frontend/screenshot-ocr/tesseract-core-simd-lstm.wasm",
];
type Result<T> = std::result::Result<T, OrchestrationError>;

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.localOcrUnavailable",
    )
}

fn supports(m: &ModuleManifest) -> bool {
    m.slug == SLUG
        && m.id == "taomni-plugin-screenshot"
        && m.version == VERSION
        && m.core_api_version == "1"
        && m.entry.frontend.as_deref() == Some(ASSETS[0])
        && m.entry.host.as_deref() == Some("taomni-plugin-screenshot")
        && m.entry.protocol == 1
        && m.permissions.is_empty()
        && m.vault_fixed_keys.is_empty()
        && m.commands.contains(taomni_screenshot_api::RECOGNIZE)
}

fn registry(owner: &OrchestrationService) -> Result<Arc<PluginRegistry>> {
    let registry = owner.live_plugin_registry().ok_or_else(denied)?;
    let record = registry.get(SLUG).ok_or_else(denied)?;
    if !owner.is_primary_writer()
        || owner.is_vault_locked()
        || record.state != LifecycleState::Enabled
        || !supports(&record.manifest)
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
    registry(owner).is_ok()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    context: String,
    command: Command,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Command {
    Choose {},
    Screens {
        subscription: String,
    },
    Capture {
        review: String,
        display: String,
        region: region::Rect,
        confirmed: bool,
    },
    RecognizeRegion {
        review: String,
        digest: String,
        confirmed: bool,
    },
    Pixels {
        review: String,
        confirmed: bool,
    },
    Check {
        review: String,
    },
    Reveal {
        review: String,
    },
    Clear {},
}

fn valid_id(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|v| v.get_version_num() == 4 && v.to_string() == id)
}

struct Review {
    context: String,
    review: String,
    epoch: u64,
    expires: i64,
    until: Instant,
    pin: FrontendPin,
    registry: Weak<PluginRegistry>,
    file: OnceLock<Choice>,
    region: Option<region::Ticket>,
    phase: AtomicU8,
}

impl Review {
    fn live(&self) -> bool {
        self.until > Instant::now() && self.expires > now_ms()
    }
    fn transition(&self, from: u8, to: u8) -> Result<()> {
        self.phase
            .compare_exchange(from, to, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| denied())
    }
    // Check the installed package and authority at the release point. No
    // writer, file access, native dialog or recognition under these guards.
    fn publish(
        &self,
        owner: &OrchestrationService,
        reply: impl FnOnce() -> Result<Value>,
    ) -> Result<Value> {
        let registry = registry(owner)?;
        if !self
            .registry
            .upgrade()
            .is_some_and(|r| Arc::ptr_eq(&r, &registry))
        {
            return Err(denied());
        }
        let permit = registry
            .admit_core_operation(
                OperationKind::ReadData,
                self.until.min(Instant::now() + Duration::from_secs(3)),
            )
            .map_err(|_| denied())?;
        registry
            .with_pinned_frontend(&self.pin, SLUG, VERSION, || {
                let _gate = owner.authority_guard(COMMAND, self.epoch)?;
                let publish = || {
                    let current = owner.local_ocr.active.lock().map_err(|_| denied())?;
                    if !current
                        .as_ref()
                        .is_some_and(|r| std::ptr::eq(r.as_ref(), self))
                        || !self.live()
                        || !owner.is_primary_writer()
                    {
                        return Err(denied());
                    }
                    permit.with_current(reply).map_err(|_| denied())?
                };
                match &self.region {
                    Some(ticket) => owner.with_owner_subscription(&ticket.subscription, publish),
                    None => publish(),
                }
            })
            .map_err(|_| denied())?
    }
    fn verify(&self, owner: &OrchestrationService) -> Result<()> {
        self.publish(owner, || Ok(Value::Null)).map(|_| ())
    }
}

#[derive(Default)]
pub(super) struct Manager {
    active: Mutex<Option<Arc<Review>>>,
    picker: Mutex<()>,
    reading: Mutex<()>,
}

impl Manager {
    pub(super) fn revoke(&self) {
        self.active.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
    fn clear(&self, context: &str, id: Option<&str>) {
        let mut current = self.active.lock().unwrap_or_else(|e| e.into_inner());
        current.take_if(|r| r.context == context && id.is_none_or(|id| r.review == id));
    }
    fn get(&self, context: &str, id: &str, epoch: u64) -> Result<Arc<Review>> {
        self.active
            .lock()
            .map_err(|_| denied())?
            .as_ref()
            .filter(|r| {
                r.context == context
                    && r.review == id
                    && r.epoch == epoch
                    && r.live()
                    && (r.file.get().is_some()
                        || r.region.as_ref().is_some_and(region::Ticket::ready))
            })
            .cloned()
            .ok_or_else(denied)
    }
}

fn begin(
    owner: &Arc<OrchestrationService>,
    context: &str,
    epoch: u64,
    region: Option<region::Ticket>,
) -> Result<Arc<Review>> {
    let runtime = tokio::runtime::Handle::try_current().map_err(|_| denied())?;
    let registry = registry(owner)?;
    let pin = registry
        .pin_frontend(SLUG, VERSION, ASSETS)
        .map_err(|_| denied())?;
    let item = Arc::new(Review {
        context: context.into(),
        review: Uuid::new_v4().to_string(),
        epoch,
        expires: now_ms() + (TTL * 1000) as i64,
        until: Instant::now() + Duration::from_secs(TTL),
        pin,
        registry: Arc::downgrade(&registry),
        file: OnceLock::new(),
        region,
        phase: AtomicU8::new(ISSUED),
    });
    {
        let _gate = owner.authority_guard(COMMAND, epoch)?;
        let mut slot = owner.local_ocr.active.lock().map_err(|_| denied())?;
        if slot.as_ref().is_some_and(|r| r.context == context) {
            return Err(denied());
        }
        *slot = Some(item.clone());
    }
    let weak = Arc::downgrade(owner);
    let binding = Arc::downgrade(&item);
    runtime.spawn(async move {
        tokio::time::sleep(Duration::from_secs(TTL)).await;
        if let (Some(service), Some(r)) = (weak.upgrade(), binding.upgrade()) {
            service.local_ocr.clear(&r.context, Some(&r.review));
        }
    });
    Ok(item)
}

fn choose(
    owner: &Arc<OrchestrationService>,
    context: &str,
    epoch: u64,
    picker: impl FnOnce() -> Result<Option<PathBuf>>,
) -> Result<Value> {
    let _single = owner.local_ocr.picker.try_lock().map_err(|_| denied())?;
    let item = begin(owner, context, epoch, None)?;
    let selected = (|| {
        item.verify(owner)?;
        let Some(path) = picker()? else {
            return Ok(json!({"context":context,"cancelled":true}));
        };
        item.verify(owner)?;
        let file = Choice::review(owner.data_dir().ok_or_else(denied)?, &path)?;
        let result = json!({
            "context":context,"review":item.review,"version":VERSION,"expiresAtMs":item.expires,
            "name":file.name,"bytes":file.bytes(),"width":file.width,"height":file.height,"digest":file.digest
        });
        item.publish(owner, || {
            item.file.set(file).map_err(|_| denied())?;
            Ok(result)
        })
    })();
    if !selected.as_ref().is_ok_and(|v| v.get("review").is_some()) {
        owner.local_ocr.clear(context, Some(&item.review));
    }
    selected
}

fn pixels(owner: &OrchestrationService, item: &Review, confirmed: bool) -> Result<Value> {
    let _single = owner.local_ocr.reading.try_lock().map_err(|_| denied())?;
    if !confirmed {
        return Err(denied());
    }
    item.verify(owner)?;
    item.transition(ISSUED, LOADING)?;
    let file = item.file.get().ok_or_else(denied)?;
    let bytes = file.pixels(owner.data_dir().ok_or_else(denied)?)?;
    item.verify(owner)?;
    owner.commit_admitted(COMMAND, item.epoch, |s| {
        let grant = GrantScope {
            actions: [ACTION.into()].into_iter().collect(),
            permitted_destinations: ["local:desktop".into()].into_iter().collect(),
            permitted_labels: [SensitivityLabel::Confidential].into_iter().collect(),
            worktree_root: None,
            vault_epoch: item.epoch,
            expires_at_ms: item.expires,
        };
        let now = now_ms();
        let person = super::contract::AuthenticatedPrincipal::desktop_human("main", now);
        if super::domain_auth::dispatch_has_public_code_egress(s, &person, &grant)? {
            return Err(denied());
        }
        authorize_domain_action(
            s,
            &grant,
            ACTION,
            &[SensitivityLabel::Confidential],
            "local:desktop",
            None,
            item.epoch,
            now,
        )?;
        s.append_event(
            None,
            "ocr",
            1,
            "domain.personal.ocr",
            &json!({
                "action":ACTION,"status":"authorized","desktopOnly":true,"egress":"local_llm_only"
            }),
            now,
        )
        .map_err(|_| denied())?;
        Ok(())
    })?;
    let value = json!({"context":item.context,"review":item.review,"expiresAtMs":item.expires,
        "digest":file.digest,"width":file.width,"height":file.height,"png":STANDARD.encode(bytes.as_slice())});
    item.publish(owner, || {
        item.transition(LOADING, DELIVERED)?;
        Ok(value)
    })
}

fn run(
    owner: &Arc<OrchestrationService>,
    label: &str,
    req: Request,
    epoch: Option<u64>,
    picker: impl FnOnce() -> Result<Option<PathBuf>>,
) -> Result<Value> {
    let Request {
        generation,
        context,
        command,
    } = req;
    if label != "main"
        || generation != owner.generation()
        || !valid_id(&context)
        || !owner.is_primary_writer()
    {
        return Err(denied());
    }
    if matches!(command, Command::Clear {}) {
        owner.local_ocr.clear(&context, None);
        return Ok(json!({"context":context,"cleared":true}));
    }
    let epoch = epoch.ok_or_else(denied)?;
    verify_live_mutation(owner, COMMAND, epoch)?;
    let get = |id: &str| owner.local_ocr.get(&context, id, epoch);
    match command {
        Command::Choose {} => choose(owner, &context, epoch, picker),
        Command::Clear {} => Err(denied()),
        Command::Screens { subscription } => region::screens(owner, &context, epoch, subscription),
        Command::Capture { ref review, .. } | Command::RecognizeRegion { ref review, .. } => {
            let item = get(review)?;
            let result = region::execute(owner, &item, &command);
            if result.is_err() {
                owner.local_ocr.clear(&context, Some(review));
            }
            result
        }
        Command::Pixels { review, confirmed } => {
            let item = get(&review)?;
            let result = pixels(owner, &item, confirmed);
            if result.is_err() {
                owner.local_ocr.clear(&context, Some(&review));
            }
            result
        }
        Command::Check { ref review } | Command::Reveal { ref review } => {
            let item = get(review)?;
            let reveal = matches!(&command, Command::Reveal { .. });
            item.publish(owner,||{
                if reveal{item.transition(DELIVERED,VISIBLE)?;}
                Ok(json!({"context":context,"review":review,"current":true,"expiresAtMs":item.expires,
                    "visible":item.phase.load(Ordering::Acquire)==VISIBLE}))
            })
        }
    }
}

pub(crate) async fn execute(
    owner: Arc<OrchestrationService>,
    window: tauri::WebviewWindow,
    req: Request,
) -> Result<Value> {
    use tauri_plugin_dialog::DialogExt;
    // Capture the epoch before queueing any blocking task. A call submitted
    // while locked cannot inherit an unlock on a later thread.
    let epoch = if matches!(&req.command, Command::Clear {}) {
        None
    } else {
        Some(owner.capture_request_epoch(COMMAND)?)
    };
    tauri::async_runtime::spawn_blocking(move || {
        run(&owner, window.label(), req, epoch, || {
            window
                .dialog()
                .file()
                .set_parent(&window)
                .add_filter("PNG", &["png"])
                .blocking_pick_file()
                .map(|f| f.into_path().map_err(|_| denied()))
                .transpose()
        })
    })
    .await
    .map_err(|_| denied())?
}

/// The isolated debug scenario owns its synthetic screenshot and controls
/// only the file chooser. The same ticket must go through real main IPC.
#[cfg(debug_assertions)]
pub(crate) fn review_qa_capture(
    app: &tauri::AppHandle,
    owner: &Arc<OrchestrationService>,
    capture: PathBuf,
    epoch: u64,
) -> Result<(tempfile::TempDir, Value)> {
    if app.config().identifier != crate::QA_APP_ID {
        return Err(denied());
    }
    let folder = tempfile::tempdir().map_err(|_| denied())?;
    let path = folder
        .path()
        .canonicalize()
        .map_err(|_| denied())?
        .join("example.png");
    std::fs::copy(&capture, &path).map_err(|_| denied())?;
    let req = Request {
        generation: owner.generation().into(),
        context: Uuid::new_v4().to_string(),
        command: Command::Choose {},
    };
    let selection = run(owner, "main", req, Some(epoch), || Ok(Some(path)))?;
    Ok((folder, selection))
}
