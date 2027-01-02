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
use crate::plugin::{FrontendPin, LifecycleState, PluginRegistry};
use base64::{Engine, engine::general_purpose::STANDARD};
use image_input::Choice;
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
mod package;
use package::supports;
mod region;
mod request;
pub(crate) use request::Request;
use request::{Command, Source, valid_id};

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

struct Review {
    context: String,
    review: String,
    epoch: u64,
    expires: i64,
    until: Instant,
    pin: FrontendPin,
    registry: Weak<PluginRegistry>,
    file: OnceLock<Choice>,
    source: Source,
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
    fn with_current<T>(
        &self,
        owner: &OrchestrationService,
        action: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        self.source.with_owner(owner, self.epoch, || {
            let current = owner.local_ocr.active.lock().map_err(|_| denied())?;
            if !current
                .as_ref()
                .is_some_and(|r| std::ptr::eq(r.as_ref(), self))
                || !self.live()
                || owner.is_read_only()
                || !owner.is_primary_writer()
            {
                return Err(denied());
            }
            action()
        })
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
                self.with_current(owner, || {
                    permit.with_current(reply).map_err(|_| denied())?
                })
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
    pub(super) fn unsubscribe(&self, subscription: &str) {
        let mut slot = self.active.lock().unwrap_or_else(|e| e.into_inner());
        slot.take_if(|r| r.source.subscription() == subscription);
    }
    fn dismiss(&self, context: &str, subscription: Option<&str>) {
        let mut slot = self.active.lock().unwrap_or_else(|e| e.into_inner());
        slot.take_if(|r| r.context == context && r.source.accepts(subscription));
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
                        || r.source.region().is_some_and(region::Ticket::ready))
            })
            .cloned()
            .ok_or_else(denied)
    }
}

fn begin(
    owner: &Arc<OrchestrationService>,
    context: &str,
    epoch: u64,
    source: Source,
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
        source,
        phase: AtomicU8::new(ISSUED),
    });
    {
        let _gate = owner.authority_guard(COMMAND, epoch)?;
        item.source.with_owner(owner, epoch, || {
            let mut slot = owner.local_ocr.active.lock().map_err(|_| denied())?;
            if slot.as_ref().is_some_and(|r| r.context == context) {
                return Err(denied());
            }
            *slot = Some(item.clone());
            Ok(())
        })?;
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
    subscription: &str,
    picker: impl FnOnce() -> Result<Option<PathBuf>>,
) -> Result<Value> {
    owner.with_png_subscription(subscription, epoch, || Ok(()))?;
    let _single = owner.local_ocr.picker.try_lock().map_err(|_| denied())?;
    let item = begin(
        owner,
        context,
        epoch,
        Source::Png {
            subscription: subscription.into(),
            operation: Uuid::new_v4().to_string(),
        },
    )?;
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
    let Source::Png { operation, .. } = &item.source else {
        return Err(denied());
    };
    owner.commit_admitted(COMMAND, item.epoch, |s| {
        item.with_current(owner, || {
            region::record_png(s, operation, item.epoch, item.expires)
        })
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
        subscription,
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
        owner.local_ocr.dismiss(&context, subscription.as_deref());
        return Ok(json!({"context":context,"cleared":true}));
    }
    let epoch = epoch.ok_or_else(denied)?;
    verify_live_mutation(owner, COMMAND, epoch)?;
    let supplied = subscription.as_deref();
    let get = |id: &str| {
        let item = owner.local_ocr.get(&context, id, epoch)?;
        if !item.source.accepts(supplied) {
            return Err(denied());
        }
        Ok(item)
    };
    let mut reply = match command {
        Command::Choose {} => choose(owner, &context, epoch, supplied.ok_or_else(denied)?, picker),
        Command::Clear {} => Err(denied()),
        Command::Screens { subscription } if supplied.is_none() => {
            region::screens(owner, &context, epoch, subscription)
        }
        Command::Screens { .. } => Err(denied()),
        Command::Capture { ref review, .. } | Command::RecognizeRegion { ref review, .. } => {
            if supplied.is_some() {
                return Err(denied());
            }
            let item = get(review)?;
            let result = region::execute(owner, &item, &command);
            if result.is_err() {
                owner.local_ocr.clear(&context, Some(review));
            }
            result
        }
        Command::Pixels { review, confirmed } => {
            if supplied.is_none() {
                return Err(denied());
            }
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
    }?;
    if let Some(subscription) = supplied {
        reply["subscription"] = json!(subscription);
    }
    Ok(reply)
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
    subscription: String,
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
        subscription: Some(subscription),
        command: Command::Choose {},
    };
    let selection = run(owner, "main", req, Some(epoch), || Ok(Some(path)))?;
    Ok((folder, selection))
}
