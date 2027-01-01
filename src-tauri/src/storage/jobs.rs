use super::connection::root;
use serde::Serialize;
use std::sync::{Arc, Mutex};
use taomni_storage::Context;
use tauri::{AppHandle, Manager};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Serialize, Clone)]
pub(super) struct Progress {
    id: Uuid,
    phase: &'static str,
    task: Option<Uuid>,
    done: u64,
    total: Option<u64>,
}

struct Active {
    progress: Progress,
    cancel: CancellationToken,
}

#[derive(Default, Clone)]
pub(crate) struct StorageJobs(Arc<Mutex<Option<Active>>>, Arc<super::background::Worker>);

pub(super) struct Lease {
    jobs: StorageJobs,
    _lock: std::fs::File,
    pub ctx: Context,
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.ctx.cancel.cancel();
        if let Ok(mut state) = self.jobs.0.lock() {
            *state = None
        }
    }
}

impl StorageJobs {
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
    pub(super) fn acquire(app: &AppHandle) -> Result<Lease, String> {
        Self::acquire_for(app, None)
    }
    pub(super) fn acquire_for(app: &AppHandle, task: Option<Uuid>) -> Result<Lease, String> {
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
                    task,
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
                a.progress = Progress {
                    id,
                    phase,
                    task,
                    done,
                    total,
                };
            }
        });
        Ok(Lease {
            jobs,
            ctx,
            _lock: lock,
        })
    }
}
