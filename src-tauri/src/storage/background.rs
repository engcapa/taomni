//! One native worker per running profile. The renderer can request an early
//! pass, but cannot supply credentials, paths, approvals or conflict choices.
mod scheduler;
use super::{Settings, StorageJobs, connection, control, datasets, files};
pub(super) use scheduler::Hint;
use scheduler::{Scheduler, Scope, Source, Visibility};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use taomni_storage::Activity;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{Notify, RwLock, RwLockReadGuard};
use tokio::time::Instant;
use uuid::Uuid;

#[derive(Default, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Metrics {
    passes: u64,
    requests: u64,
    retries: u64,
    header_wait_ms: u64,
    queued_ms: u64,
    elapsed_ms: u64,
}

fn timestamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Default, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Health {
    pub pending: usize,
    pub conflicts: usize,
    pub error: Option<String>,
    // Only version IDs, never names or contents, cross the status boundary.
    pub heads: Vec<Uuid>,
    pub checked_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_synced_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linked: Option<usize>,
    #[serde(skip)]
    pub catalog_read: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    metrics: Option<Metrics>,
    pub link_errors: BTreeMap<Uuid, String>,
}

// Associate each save with the dataset that owns it. Only a successful pass
// begun after that save can acknowledge it. A later save, an unrelated space,
// a failed connection or a UI reload must not erase the waiting indicator.
#[derive(Default)]
struct Reports {
    latest: BTreeMap<Uuid, Health>,
    dirty: BTreeMap<Uuid, Uuid>,
    scheduler: Scheduler,
}

impl Reports {
    fn reconcile(&mut self, settings: &Settings) {
        let mut sources = BTreeMap::new();
        for space in &settings.spaces {
            sources.insert(
                space.id,
                Source {
                    scope: Scope::Files,
                    automatic: settings.automatic_files.contains(&space.id),
                },
            );
        }
        for dataset in &settings.datasets {
            sources.insert(
                dataset.space.id,
                Source {
                    scope: dataset.kind.into(),
                    automatic: dataset.confirmed && dataset.automatic && !dataset.creating,
                },
            );
        }
        self.latest.retain(|id, _| sources.contains_key(id));
        self.dirty
            .retain(|id, _| sources.get(id).is_some_and(|s| s.automatic));
        self.scheduler.reconcile(&sources, Instant::now());
    }

    fn changed(&mut self, id: Uuid) {
        self.dirty.insert(id, Uuid::new_v4());
    }

    fn snapshot(&self) -> BTreeMap<Uuid, Health> {
        let mut health = self.latest.clone();
        for id in self.dirty.keys() {
            let entry = health.entry(*id).or_default();
            entry.pending = entry.pending.max(1);
        }
        health
    }

    fn finish(&mut self, id: Uuid, observed: Option<Uuid>, mut health: Health) {
        if let Some(old) = self.latest.get(&id) {
            health.last_synced_at = old.last_synced_at;
            health.linked = health.linked.or(old.linked);
            // Losing access does not mean a document or a link disappeared.
            if !health.catalog_read && old.catalog_read {
                health.heads.clone_from(&old.heads);
                health.catalog_read = true;
                health.conflicts = old.conflicts;
                for (key, error) in &old.link_errors {
                    health
                        .link_errors
                        .entry(*key)
                        .or_insert_with(|| error.clone());
                }
            } else if old.catalog_read && health.heads != old.heads {
                self.scheduler.change(id, Instant::now());
            }
            health.metrics = old.metrics.clone();
        }
        self.scheduler
            .finish(id, Instant::now(), health.error.as_deref());
        if health.error.is_none() && observed.is_some() && self.dirty.get(&id) == observed.as_ref()
        {
            self.dirty.remove(&id);
        }
        self.latest.insert(id, health);
    }
}

#[derive(Default)]
pub(super) struct Worker {
    // Only the worker takes the exclusive side. Foreground requests can
    // wait briefly for a probe, then compete for the usual profile lease.
    // The worker never queues ahead of a user operation.
    admission: RwLock<()>,
    started: AtomicBool,
    wake: Notify,
    reports: Mutex<Reports>,
}

impl Worker {
    pub(super) async fn sync_now(&self, app: &AppHandle, id: Uuid) -> Result<(), String> {
        let settings = Settings::load(app)?;
        self.reports
            .lock()
            .map_err(|_| "LOCAL_IO")?
            .reconcile(&settings);
        let result = self.pass(app, id, true).await;
        self.wake.notify_one();
        result
    }

    pub(super) fn activity(&self, id: Uuid, event: Activity, background: bool) {
        let Ok(mut reports) = self.reports.lock() else {
            return;
        };
        let now = Instant::now();
        match event {
            Activity::Request { retry, header_wait } if background && cfg!(debug_assertions) => {
                let metrics = reports
                    .latest
                    .entry(id)
                    .or_default()
                    .metrics
                    .get_or_insert_default();
                metrics.requests += 1;
                metrics.retries += u64::from(retry);
                metrics.header_wait_ms += header_wait.as_millis() as u64;
            }
            Activity::Throttled(delay) => {
                if let Some(at) = now.checked_add(delay) {
                    reports.scheduler.defer(id, at);
                }
            }
            Activity::Observed | Activity::Committed => {
                reports.scheduler.change(id, now);
                if matches!(event, Activity::Committed) {
                    reports.latest.entry(id).or_default().last_synced_at = Some(timestamp());
                }
                if !background {
                    self.wake.notify_one();
                }
            }
            _ => {}
        }
    }

    async fn pass(&self, app: &AppHandle, id: Uuid, once: bool) -> Result<(), String> {
        let started = Instant::now();
        let observed = {
            let mut reports = self.reports.lock().map_err(|_| "LOCAL_IO")?;
            if once && reports.scheduler.rate_limited(id, started) {
                return Err("RATE_LIMITED".into());
            }
            let queued = reports.scheduler.queued(id, started);
            if !reports.scheduler.begin(id, started, once) {
                return Ok(());
            }
            if !once && cfg!(debug_assertions) {
                reports
                    .latest
                    .entry(id)
                    .or_default()
                    .metrics
                    .get_or_insert_default()
                    .queued_ms = queued.as_millis() as u64;
            }
            reports.dirty.get(&id).copied()
        };
        let mut health = Health::default();
        let result = process(app, id, &mut health, once).await;
        if result.as_ref().is_err_and(|code| code == "STORAGE_BUSY") {
            self.busy(id);
            return result;
        }
        health.checked_at = timestamp();
        health.error = result.as_ref().err().cloned();
        {
            let mut reports = self.reports.lock().map_err(|_| "LOCAL_IO")?;
            if !once && cfg!(debug_assertions) {
                let metrics = reports
                    .latest
                    .entry(id)
                    .or_default()
                    .metrics
                    .get_or_insert_default();
                metrics.passes += 1;
                metrics.elapsed_ms = started.elapsed().as_millis() as u64;
            }
            reports.finish(id, observed, health);
        }
        signal(app);
        result
    }

    fn busy(&self, id: Uuid) {
        if let Ok(mut reports) = self.reports.lock() {
            reports.scheduler.busy(id, Instant::now());
        }
    }

    pub(super) async fn foreground(&self) -> Result<RwLockReadGuard<'_, ()>, String> {
        tokio::time::timeout(Duration::from_secs(30), self.admission.read())
            .await
            .map_err(|_| "STORAGE_BUSY".into())
    }

    pub(super) fn snapshot(&self) -> BTreeMap<Uuid, Health> {
        self.reports
            .lock()
            .map(|m| m.snapshot())
            .unwrap_or_default()
    }

    pub(super) fn hint(
        self: &Arc<Self>,
        app: &AppHandle,
        window: &tauri::WebviewWindow,
        mut hint: Hint,
    ) -> Result<(), String> {
        let settings = Settings::load(app)?;
        let label = window.label().to_owned();
        // A native minimization can precede a WebView visibility event.
        if hint.visibility.is_some()
            && (matches!(window.is_minimized(), Ok(true))
                || matches!(window.is_visible(), Ok(false)))
        {
            hint.visibility = Some(Visibility::Hidden);
        }
        let files = if hint.saved_files() {
            Some(connection::root(app)?.join("objects"))
        } else {
            None
        };
        let (register, dirty) = {
            let mut reports = self.reports.lock().map_err(|_| "LOCAL_IO")?;
            reports.reconcile(&settings);
            let register = !reports.scheduler.registered(&label);
            let dirty = reports.scheduler.hint(Instant::now(), &label, hint, |id| {
                files.as_ref().is_some_and(|root| {
                    let dir = root.join(id.simple().to_string());
                    std::fs::read_dir(dir).is_ok_and(|mut entries| {
                        entries.any(|entry| {
                            entry.is_ok_and(|entry| {
                                entry.path().extension().is_some_and(|ext| ext == "link")
                            })
                        })
                    })
                })
            })?;
            for &id in &dirty {
                reports.changed(id);
            }
            (register, !dirty.is_empty())
        };
        if register {
            let worker = Arc::downgrade(self);
            window.on_window_event(move |event| {
                if matches!(event, tauri::WindowEvent::Destroyed)
                    && let Some(worker) = worker.upgrade()
                {
                    if let Ok(mut reports) = worker.reports.lock() {
                        reports.scheduler.forget(&label);
                    }
                    worker.wake.notify_one();
                }
            });
        }
        if dirty {
            signal(app);
        }
        self.start(app);
        Ok(())
    }

    pub(super) fn links(&self, id: Uuid, count: usize) {
        if let Ok(mut reports) = self.reports.lock() {
            reports.latest.entry(id).or_default().linked = Some(count);
        }
    }

    pub(super) fn approved(self: &Arc<Self>, app: &AppHandle, id: Uuid) {
        if let Ok(mut reports) = self.reports.lock() {
            reports.scheduler.approved(id, Instant::now());
            let health = reports.latest.entry(id).or_default();
            health.pending = health.pending.max(1);
        }
        self.start(app);
    }

    pub(super) fn start(self: &Arc<Self>, app: &AppHandle) {
        if !self.started.swap(true, Ordering::AcqRel) {
            let worker = self.clone();
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                worker.run(app).await;
            });
        }
        self.wake.notify_one();
    }

    async fn run(&self, app: AppHandle) {
        loop {
            if app.webview_windows().is_empty() {
                self.started.store(false, Ordering::Release);
                break;
            }
            let (due, wait) = match Settings::load(&app) {
                Ok(settings) => {
                    let Ok(mut reports) = self.reports.lock() else {
                        break;
                    };
                    reports.reconcile(&settings);
                    let now = Instant::now();
                    (reports.scheduler.due(now), reports.scheduler.wait(now))
                }
                Err(_) => (Vec::new(), Some(Duration::from_secs(30))),
            };
            if due.is_empty() {
                tokio::select! {
                    _=self.wake.notified()=>{}
                    _=tokio::time::sleep(wait.unwrap_or(Duration::from_secs(120)))=>{}
                }
                continue;
            }
            for id in due {
                {
                    let Ok(_pass) = self.admission.try_write() else {
                        self.busy(id);
                        continue;
                    };
                    let _ = self.pass(&app, id, false).await;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
    }
}

pub(super) fn signal(app: &AppHandle) {
    let _ = app.emit("taomni://storage-status", ());
}

async fn process(app: &AppHandle, id: Uuid, health: &mut Health, once: bool) -> Result<(), String> {
    let lease = StorageJobs::acquire_for(app, None, Some(id), !once)?;
    let ctx = &lease.ctx;
    let mut settings = Settings::load(app)?;
    let config = control::load(app)?;
    super::providers::validate(&super::Request::SyncNow { id }, None, &settings, &config)?;
    let profile = Uuid::parse_str(&config.device.id).map_err(|_| "INTEGRITY")?;
    if let Some(index) = settings.datasets.iter().position(|d| d.space.id == id) {
        let result = datasets::background(
            app,
            &mut settings,
            &config,
            profile,
            id,
            ctx,
            (&mut health.pending, once),
        )
        .await;
        if ctx.cancel.is_cancelled() {
            settings.datasets[index].automatic = false;
            settings.datasets[index].recovering = false;
            settings.save(app)?;
            return Err("CANCELLED".into());
        }
        return result;
    }
    let binding = settings
        .spaces
        .iter()
        .find(|s| s.id == id)
        .ok_or("NOT_FOUND")?;
    let conn = config
        .connections
        .iter()
        .find(|c| c.id == binding.connection && !c.account_id.is_empty())
        .ok_or("AUTH_REQUIRED")?;
    binding.check(conn)?;
    let drive = connection::drive(app, &settings.proxy, conn, &binding.folder).await?;
    let store = connection::open(app, Some(drive), binding, profile).await?;
    let automatic = settings.automatic_files.contains(&id);
    let result = files::recover_files(app, &store, ctx, health, automatic || once).await;
    if ctx.cancel.is_cancelled() {
        if settings.automatic_files.remove(&id) {
            settings.save(app)?;
        }
        return Err("CANCELLED".into());
    }
    result.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
