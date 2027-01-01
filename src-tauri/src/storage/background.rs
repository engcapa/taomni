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
use taomni_storage::{Context, Error, VersionedStore};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{Notify, RwLock, RwLockReadGuard};
use uuid::Uuid;

#[derive(Default, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Health {
    pub pending: usize,
    pub conflicts: usize,
    pub error: Option<String>,
    // Only version IDs, never names or contents, cross the status boundary.
    pub heads: Vec<Uuid>,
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
    pub(super) async fn foreground(&self) -> Result<RwLockReadGuard<'_, ()>, String> {
        tokio::time::timeout(Duration::from_secs(3), self.admission.read())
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
        let mut delay = 90;
        loop {
            tokio::select! {
                _ = self.wake.notified()=> {
                    // Coalesce save bursts, but never postpone a sync forever.
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    delay=5;
                },
                _ = tokio::time::sleep(Duration::from_secs(delay))=>{}
            }
            if app.webview_windows().is_empty() {
                self.started.store(false, Ordering::Release);
                break;
            }
            let settings = match Settings::load(&app) {
                Ok(s) => s,
                Err(_) => {
                    delay = 30;
                    continue;
                }
            };
            let ids = settings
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
            }
            let mut retry = false;
            for id in ids {
                let observed = self
                    .reports
                    .lock()
                    .ok()
                    .and_then(|r| r.dirty.get(&id).copied());
                let mut health = Health::default();
                let result = {
                    let Ok(_pass) = self.admission.try_write() else {
                        retry = true;
                        continue;
                    };
                    process(&app, id, &mut health).await
                };
                if let Err(code) = result {
                    if code == "STORAGE_BUSY" {
                        retry = true;
                        continue;
                    }
                    retry |= matches!(
                        code.as_str(),
                        "NETWORK"
                            | "TIMEOUT"
                            | "SYNC_PENDING"
                            | "SYNC_AGAIN"
                            | "RESULT_UNKNOWN"
                            | "STALE_REVIEW"
                    );
                    health.error = Some(code);
                }
                if let Ok(mut reports) = self.reports.lock() {
                    reports.finish(id, observed, health);
                }
                signal(&app);
                // Give foreground work a turn between spaces.
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            delay = backoff(delay, retry);
        }
    }
}

fn backoff(delay: u64, retry: bool) -> u64 {
    if !retry {
        90
    } else if delay >= 90 {
        10
    } else {
        (delay * 2).min(60)
    }
}

pub(super) fn signal(app: &AppHandle) {
    let _ = app.emit("taomni://storage-status", ());
}

async fn process(app: &AppHandle, id: Uuid, health: &mut Health) -> Result<(), String> {
    let lease = StorageJobs::acquire(app)?;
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
            &mut health.pending,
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
    recover_files(app, &store, ctx, health)
        .await
        .map_err(|e| e.to_string())
}

async fn recover_files(
    app: &AppHandle,
    store: &VersionedStore,
    ctx: &Context,
    health: &mut Health,
) -> taomni_storage::Result<()> {
    let pending = store.pending()?;
    let downloads = store.downloads()?;
    health.pending = pending.len() + downloads.len();
    let mut problem = None;
    for v in pending {
        if !store.retry_permitted(v.id)? {
            continue;
        }
        match files::publish(store, v.id, ctx).await {
            Ok(_) => health.pending -= 1,
            Err(e @ (Error::Stale | Error::Conflict | Error::NameConflict)) => problem = Some(e),
            Err(e) => return Err(e),
        }
    }
    let catalog = store.catalog(ctx).await?;
    for object in catalog.objects() {
        let heads = catalog.heads(object);
        if heads.len() > 1 {
            health.conflicts += 1
        }
        health.heads.extend(heads);
    }
    health.heads.sort();
    for (op, job) in downloads {
        let record = catalog.get(job.object, job.version)?;
        files::download(app, store, op, record, &job.destination, ctx).await?;
        health.pending -= 1;
    }
    if let Some(e) = problem {
        return Err(e);
    }
    Ok(())
}

#[test]
fn transient_delay_is_bounded_and_clears_after_success() {
    assert_eq!(backoff(90, true), 10);
    assert_eq!(backoff(10, true), 20);
    assert_eq!(backoff(60, true), 60);
    assert_eq!(backoff(20, false), 90);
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
