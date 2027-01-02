use super::background::signal;
use super::connection::root;
use serde::Serialize;
use std::sync::{Arc, Mutex};
use taomni_storage::{Activity, Context};
use tauri::{AppHandle, Manager};
use tokio::sync::{Mutex as AsyncMutex, MutexGuard};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Purpose {
    Foreground,
    Probe,
    Sync,
    Transfer,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(super) struct Progress {
    id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_id: Option<Uuid>,
    purpose: Purpose,
    phase: &'static str,
    task: Option<Uuid>,
    background: bool,
    done: u64,
    total: Option<u64>,
}

impl Progress {
    fn promote(&mut self, event: Activity) -> bool {
        let purpose = match event {
            Activity::Transfer => Purpose::Transfer,
            Activity::Sync if self.background => Purpose::Sync,
            _ => return false,
        };
        if self.purpose == purpose {
            return false;
        }
        self.purpose = purpose;
        true
    }

    fn update(&mut self, phase: &'static str, done: u64, total: Option<u64>) {
        if self.purpose == Purpose::Probe {
            return;
        }
        self.phase = phase;
        if phase != "retrying" {
            self.done = done;
            self.total = total;
        }
    }
}

struct Active {
    progress: Progress,
    cancel: CancellationToken,
}

#[derive(Default, Clone)]
pub(crate) struct StorageJobs(
    Arc<Mutex<Option<Active>>>,
    Arc<super::background::Worker>,
    Arc<AsyncMutex<()>>,
    Arc<std::sync::atomic::AtomicU64>,
);

pub(super) struct Lease {
    jobs: StorageJobs,
    app: AppHandle,
    background: bool,
    _lock: std::fs::File,
    pub ctx: Context,
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.ctx.cancel.cancel();
        if let Ok(mut state) = self.jobs.0.lock() {
            *state = None
        }
        if !self.background {
            signal(&self.app);
        }
    }
}

impl StorageJobs {
    pub(super) fn running(&self, id: Uuid) -> bool {
        self.progress()
            .is_some_and(|p| p.source_id == Some(id) && p.purpose != Purpose::Probe)
    }
    pub(crate) fn invalidate_prompts(&self) {
        self.3.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }
    pub(super) fn prompt_epoch(&self) -> u64 {
        self.3.load(std::sync::atomic::Ordering::Acquire)
    }
    // A peer refresh uses the same foreground IPC as a user opening a
    // document. Let a save wait for a read already in progress, before it
    // acquires the profile lease or stages anything. Never replay a command.
    pub(super) async fn editor_turn(&self) -> Result<MutexGuard<'_, ()>, String> {
        tokio::time::timeout(std::time::Duration::from_secs(30), self.2.lock())
            .await
            .map_err(|_| "STORAGE_BUSY".into())
    }
    pub(super) fn worker(&self) -> &Arc<super::background::Worker> {
        &self.1
    }
    pub(super) fn progress(&self) -> Option<Progress> {
        self.0.lock().ok()?.as_ref().map(|a| a.progress.clone())
    }
    pub(super) fn cancel(&self, id: Uuid) -> Result<(), String> {
        if let Some(task) = self
            .0
            .lock()
            .map_err(|_| "LOCAL_IO")?
            .as_ref()
            .filter(|j| j.progress.id == id)
        {
            task.cancel.cancel();
            return Ok(());
        }
        Err("STALE_BASE".into())
    }
    pub(super) fn lock_profile(app: &AppHandle) -> Result<std::fs::File, String> {
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(root(app)?.join("task.lock"))
            .map_err(|_| "LOCAL_IO")?;
        lock.try_lock().map_err(|_| "STORAGE_BUSY")?;
        Ok(lock)
    }
    pub(super) fn acquire_for(
        app: &AppHandle,
        task: Option<Uuid>,
        source_id: Option<Uuid>,
        background: bool,
    ) -> Result<Lease, String> {
        let lock = Self::lock_profile(app)?;
        let jobs = app.state::<StorageJobs>().inner().clone();
        let id = Uuid::new_v4();
        let cancel = CancellationToken::new();
        {
            let mut active = jobs.0.lock().map_err(|_| "LOCAL_IO")?;
            if active.is_some() {
                return Err("STORAGE_BUSY".into());
            }
            *active = Some(Active {
                progress: Progress {
                    id,
                    phase: "connecting",
                    source_id,
                    purpose: if background {
                        Purpose::Probe
                    } else {
                        Purpose::Foreground
                    },
                    task,
                    background,
                    done: 0,
                    total: None,
                },
                cancel: cancel.clone(),
            });
        }
        let state = jobs.clone();
        let ctx = Context::new(cancel, move |phase, done, total| {
            if let Ok(mut slot) = state.0.lock()
                && let Some(a) = slot.as_mut().filter(|a| a.progress.id == id)
            {
                a.progress.update(phase, done, total);
            }
        });
        let state = jobs.clone();
        let handle = app.clone();
        let ctx = ctx.with_activity(move |event| {
            let promoted = {
                let Ok(mut slot) = state.0.lock() else { return };
                let Some(active) = slot.as_mut().filter(|a| a.progress.id == id) else {
                    return;
                };
                active.progress.promote(event)
            };
            if let Some(source) = source_id {
                state.worker().activity(source, event, background);
            }
            if promoted {
                signal(&handle);
            }
        });
        let ctx = if background {
            ctx.with_retry_wait_limit(std::time::Duration::from_secs(2))
        } else {
            ctx
        };
        signal(app);
        Ok(Lease {
            jobs,
            app: app.clone(),
            background,
            _lock: lock,
            ctx,
        })
    }
}

#[tokio::test]
async fn save_waits_for_peer_read_before_taking_the_profile_lease() {
    let jobs = StorageJobs::default();
    let other = jobs.clone();
    let probe = jobs.editor_turn().await.unwrap();
    let save = other.editor_turn();
    tokio::pin!(save);
    tokio::select! {
        biased;
        _ = &mut save => panic!("save raced a running peer read"),
        _ = tokio::task::yield_now() => {}
    }
    drop(probe);
    let writing = save.await.unwrap();
    assert!(jobs.2.try_lock().is_err());
    drop(writing);
    assert!(jobs.2.try_lock().is_ok());
}

#[test]
fn metadata_reads_do_not_promote_a_probe_or_hide_a_real_zero_byte_transfer() {
    let mut job = Progress {
        id: Uuid::new_v4(),
        source_id: Some(Uuid::new_v4()),
        task: None,
        phase: "connecting",
        background: true,
        purpose: Purpose::Probe,
        done: 0,
        total: None,
    };
    job.update("downloading", 1536, Some(1536));
    assert_eq!(job.purpose, Purpose::Probe);
    assert_eq!(job.done, 0);
    assert!(job.promote(Activity::Sync));
    assert!(!job.promote(Activity::Sync));
    assert!(job.promote(Activity::Transfer));
    job.update("downloading", 0, Some(0));
    let wire = serde_json::to_value(&job).unwrap();
    assert_eq!(wire["purpose"], "transfer");
    assert_eq!(wire["sourceId"], job.source_id.unwrap().to_string());
    assert_eq!(wire["total"], 0);
    job.update("uploading", 10, None);
    job.update("retrying", 0, None);
    assert_eq!(job.done, 10);
}
