//! One native worker per running profile. The renderer can request an early
//! pass, but cannot supply credentials, paths, approvals or conflict choices.
use super::{Settings, StorageJobs, connection, control, datasets, files};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{Notify, RwLock, RwLockReadGuard};
use tokio::time::Instant;
use uuid::Uuid;

#[derive(Default, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Health {
    pub pending: usize,
    pub conflicts: usize,
    pub error: Option<String>,
    // Only version IDs, never names or contents, cross the status boundary.
    pub heads: Vec<Uuid>,
    pub checked_at: u64,
    pub link_errors: BTreeMap<Uuid, String>,
}

// Associate each save with the dataset that owns it. Only a successful pass
// begun after that save can acknowledge it. A later save, an unrelated space,
// a failed connection or a UI reload must not erase the waiting indicator.
#[derive(Default)]
struct Reports {
    latest: BTreeMap<Uuid, Health>,
    dirty: BTreeMap<Uuid, Uuid>,
}

impl Reports {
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

    fn finish(&mut self, id: Uuid, observed: Option<Uuid>, health: Health) {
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
        let observed = self
            .reports
            .lock()
            .map_err(|_| "LOCAL_IO")?
            .dirty
            .get(&id)
            .copied();
        let mut health = Health::default();
        let result = process(app, id, &mut health, true).await;
        if result.as_ref().err().map(String::as_str) == Some("STORAGE_BUSY") {
            return result;
        }
        health.error = result.as_ref().err().cloned();
        self.record(app, id, observed, health);
        result
    }

    fn record(&self, app: &AppHandle, id: Uuid, observed: Option<Uuid>, mut health: Health) {
        health.checked_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        if let Ok(mut reports) = self.reports.lock() {
            reports.finish(id, observed, health);
        }
        signal(app);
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

    pub(super) fn wake(
        self: &Arc<Self>,
        app: &AppHandle,
        changed: Option<taomni_sync::Kind>,
    ) -> Result<(), String> {
        if let Some(kind) = changed {
            let settings = Settings::load(app)?;
            let mut reports = self.reports.lock().map_err(|_| "LOCAL_IO")?;
            for d in settings
                .datasets
                .iter()
                .filter(|d| d.kind == kind && d.automatic)
            {
                reports.changed(d.space.id);
            }
            drop(reports);
            signal(app);
        }
        if !self.started.swap(true, Ordering::AcqRel) {
            let worker = self.clone();
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                worker.run(app).await;
            });
        }
        self.wake.notify_one();
        Ok(())
    }

    async fn run(&self, app: AppHandle) {
        let mut delay = Duration::from_secs(IDLE);
        let mut schedule = BTreeMap::<Uuid, (Instant, u64)>::new();
        loop {
            let early = tokio::select! {
                _ = self.wake.notified()=> {
                    // Coalesce save bursts, but never postpone a sync forever.
                    tokio::time::sleep(Duration::from_millis(1200)).await;
                    true
                },
                _ = tokio::time::sleep(delay) => false
            };
            if app.webview_windows().is_empty() {
                self.started.store(false, Ordering::Release);
                break;
            }
            let settings = match Settings::load(&app) {
                Ok(s) => s,
                Err(_) => {
                    delay = Duration::from_secs(30);
                    continue;
                }
            };
            let mut ids = settings
                .spaces
                .iter()
                .map(|s| s.id)
                .chain(settings.datasets.iter().map(|d| d.space.id))
                .collect::<Vec<_>>();
            if let Ok(mut reports) = self.reports.lock() {
                reports.latest.retain(|id, _| ids.contains(id));
                reports.dirty.retain(|id, _| {
                    settings
                        .datasets
                        .iter()
                        .any(|d| d.space.id == *id && d.automatic)
                });
                ids.sort_by_key(|id| !reports.dirty.contains_key(id));
            }
            // A throttled or offline space has its own retry clock. Do not
            // slow a healthy peer or poll manual datasets at the editing rate.
            schedule.retain(|id, _| ids.contains(id));
            for id in ids {
                if !early
                    && schedule
                        .get(&id)
                        .is_some_and(|(at, _)| *at > Instant::now())
                {
                    continue;
                }
                let automatic = settings.automatic_files.contains(&id)
                    || settings
                        .datasets
                        .iter()
                        .any(|d| d.space.id == id && d.automatic);
                let observed = self
                    .reports
                    .lock()
                    .ok()
                    .and_then(|r| r.dirty.get(&id).copied());
                let mut health = Health::default();
                let result = {
                    let Ok(_pass) = self.admission.try_write() else {
                        schedule.insert(id, (Instant::now() + Duration::from_secs(1), 1));
                        continue;
                    };
                    process(&app, id, &mut health, false).await
                };
                if let Err(code) = result {
                    if code == "STORAGE_BUSY" {
                        schedule.insert(id, (Instant::now() + Duration::from_secs(1), 1));
                        continue;
                    }
                    health.error = Some(code);
                }
                let last = schedule.get(&id).map_or(IDLE, |(_, delay)| *delay);
                let interval = next_interval(automatic, last, health.error.as_deref());
                schedule.insert(
                    id,
                    (Instant::now() + Duration::from_secs(interval), interval),
                );
                self.record(&app, id, observed, health);
                // Give foreground work a turn between spaces.
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            delay = schedule
                .values()
                .map(|(at, _)| at.saturating_duration_since(Instant::now()))
                .min()
                .unwrap_or(Duration::from_secs(IDLE));
        }
    }
}

const IDLE: u64 = 90;
const EDITING: u64 = 5;

fn next_interval(automatic: bool, previous: u64, error: Option<&str>) -> u64 {
    match error {
        Some("NETWORK" | "TIMEOUT" | "SYNC_PENDING" | "RESULT_UNKNOWN") => backoff(previous, true),
        Some("SYNC_AGAIN" | "STALE_REVIEW") => 2,
        Some("AUTH_REQUIRED" | "KEY_REQUIRED" | "VAULT_LOCKED" | "IDENTITY_CHANGED") => IDLE,
        _ if automatic => EDITING,
        _ => backoff(previous, false),
    }
}

fn backoff(delay: u64, retry: bool) -> u64 {
    if !retry {
        IDLE
    } else if delay <= EDITING || delay >= IDLE {
        10
    } else {
        (delay * 2).min(60)
    }
}

pub(super) fn signal(app: &AppHandle) {
    let _ = app.emit("taomni://storage-status", ());
}

async fn process(app: &AppHandle, id: Uuid, health: &mut Health, once: bool) -> Result<(), String> {
    let lease = StorageJobs::acquire_for(app, None, !once)?;
    signal(app);
    let ctx = &lease.ctx;
    let mut settings = Settings::load(app)?;
    let config = control::load(app)?;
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

#[test]
fn transient_delay_is_bounded_and_clears_after_success() {
    assert_eq!(backoff(90, true), 10);
    assert_eq!(backoff(10, true), 20);
    assert_eq!(backoff(60, true), 60);
    assert_eq!(backoff(20, false), IDLE);
    assert_eq!(backoff(IDLE, true), 10);
}

#[test]
fn automatic_and_manual_schedules_recover_independently() {
    assert_eq!(next_interval(true, IDLE, None), EDITING);
    assert_eq!(next_interval(false, EDITING, None), IDLE);
    assert_eq!(next_interval(true, EDITING, Some("NETWORK")), 10);
    assert_eq!(next_interval(true, 10, Some("TIMEOUT")), 20);
    assert_eq!(next_interval(true, 20, Some("CONFLICT")), EDITING);
    assert_eq!(next_interval(true, 60, Some("SYNC_AGAIN")), 2);
    assert_eq!(next_interval(true, EDITING, Some("VAULT_LOCKED")), IDLE);
}

#[test]
fn only_successful_matching_passes_acknowledge_changes() {
    let id = Uuid::new_v4();
    let mut reports = Reports::default();
    reports.changed(id);
    let first = reports.dirty.get(&id).copied();
    reports.finish(Uuid::new_v4(), None, Health::default());
    assert_eq!(reports.snapshot()[&id].pending, 1);
    reports.finish(
        id,
        first,
        Health {
            error: Some("NETWORK".into()),
            ..Default::default()
        },
    );
    assert_eq!(reports.snapshot()[&id].pending, 1);
    reports.changed(id);
    reports.finish(id, first, Health::default());
    assert_eq!(reports.snapshot()[&id].pending, 1);
    reports.finish(id, reports.dirty.get(&id).copied(), Health::default());
    assert_eq!(reports.snapshot()[&id].pending, 0);
}

#[tokio::test]
async fn a_foreground_request_waits_for_a_short_probe_and_prevents_the_next_one() {
    let worker = Worker::default();
    let probe = worker.admission.try_write().unwrap();
    let acquire = worker.foreground();
    tokio::pin!(acquire);
    tokio::select! {
        biased;
        _ = &mut acquire => panic!("foreground must wait for the active probe"),
        _ = tokio::task::yield_now() => {}
    }
    drop(probe);
    // The waiting reader has precedence even before the next executor tick.
    assert!(worker.admission.try_write().is_err());
    let foreground = acquire.await.unwrap();
    assert!(worker.admission.try_write().is_err());
    // Other foreground commands still reach the cross-process profile lock.
    assert!(worker.admission.try_read().is_ok());
    drop(foreground);
    assert!(worker.admission.try_write().is_ok());
}
