//! Native download tasks owned by the signed host. A page worker only
//! receives instructions from its own account and surface. The WebView
//! cannot manufacture a CEF download, a replay URL or a staging location.
use super::{Manager, Original, Phase, Progress, Result, Transfer, origin};
use crate::runtime::Owner;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak, mpsc},
    thread,
};
use uuid::Uuid;

mod events;
mod replay;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(crate) struct Registry(HashMap<Uuid, Arc<Mutex<Account>>>);

struct Account {
    identity: Uuid,
    data: PathBuf,
    manager: Manager,
    pages: BTreeMap<Uuid, mpsc::SyncSender<Vec<u8>>>,
    tasks: BTreeMap<Uuid, Task>,
    next_request: u32,
}

pub(crate) struct Connection {
    account: Arc<Mutex<Account>>,
    surface: Uuid,
    pending: mpsc::Receiver<Vec<u8>>,
    outbound: Option<mpsc::SyncSender<Vec<u8>>>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Binding {
    surface: Uuid,
    native: u32,
}

struct Task {
    binding: Option<Binding>,
    revision: u64,
    progress: Progress,
    source: replay::Source,
    original: Option<Original>,
    ready: Option<Transfer>,
    range: Option<Transfer>,
    saved: u64,
    sent: Option<Action>,
    restart: bool,
}

#[derive(Copy, Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Action {
    Pause,
    Resume,
    Cancel,
    Restart,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Operation {
    pub host_instance: Uuid,
    pub identity_id: Uuid,
    pub id: Uuid,
    pub revision: u64,
    pub operation: Action,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Publish {
    pub host_instance: Uuid,
    pub identity_id: Uuid,
    pub id: Uuid,
    pub revision: u64,
    pub destination: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "intent")]
pub(crate) enum Service {
    DownloadControl(Operation),
    PublishDownload(Publish),
}

impl Service {
    pub(crate) fn owner(&self) -> (Uuid, Uuid) {
        match self {
            Self::DownloadControl(op) => (op.host_instance, op.identity_id),
            Self::PublishDownload(op) => (op.host_instance, op.identity_id),
        }
    }
}

fn inactive() -> io::Error {
    io::Error::other("browser-download-closed")
}

fn command(action: u8, id: u32) -> Vec<u8> {
    let mut payload = vec![b'D', action];
    payload.extend_from_slice(&id.to_le_bytes());
    payload
}

impl Registry {
    pub(crate) fn attach(&mut self, data: &Path, owner: &Owner) -> Connection {
        let account = self
            .0
            .entry(owner.identity)
            .or_insert_with(|| {
                Arc::new(Mutex::new(Account {
                    data: data.to_owned(),
                    identity: owner.identity,
                    manager: Manager::default(),
                    pages: BTreeMap::new(),
                    tasks: BTreeMap::new(),
                    next_request: 0,
                }))
            })
            .clone();
        let (tx, pending) = mpsc::sync_channel(16);
        Connection {
            account,
            outbound: Some(tx),
            surface: owner.surface,
            pending,
        }
    }

    pub(crate) fn forget(&mut self, id: &str) {
        if let Ok(identity) = Uuid::parse_str(id) {
            self.0.remove(&identity);
        }
    }

    fn account(&self, id: &str) -> Option<std::sync::MutexGuard<'_, Account>> {
        self.0.get(&Uuid::parse_str(id).ok()?)?.lock().ok()
    }

    pub(crate) fn snapshot(&self, id: &str) -> Value {
        let Some(account) = self.account(id) else {
            return json!([]);
        };
        Value::Array(
            account
                .tasks
                .iter()
                .map(|(id, task)| task.snapshot(id, !account.pages.is_empty()))
                .collect(),
        )
    }

    pub(crate) fn active_count(&self, id: &str) -> usize {
        self.account(id).map_or(0, |account| {
            account
                .tasks
                .values()
                .filter(|task| task.binding.is_some() && task.progress.phase != Phase::Paused)
                .count()
        })
    }

    pub(crate) fn control(&self, op: Operation) -> Result<()> {
        let account = self.0.get(&op.identity_id).ok_or("download-owner")?;
        let mut account = account.lock().map_err(|_| "download-owner")?;
        let task = account
            .tasks
            .get(&op.id)
            .filter(|t| t.revision == op.revision && t.sent.is_none())
            .ok_or("download-stale")?;
        if op.operation == Action::Restart && task.restart {
            // A restart discards only the identified checkpoint. Returning to
            // the original site is required to obtain a new response.
            account.discard(op.id)?;
            return Ok(());
        }
        if op.operation == Action::Resume && task.can_rebind() {
            return account.resume(op.id);
        }
        if matches!(task.progress.phase, Phase::Published | Phase::Verifying) {
            return Err("download-stale");
        }
        if op.operation == Action::Cancel && task.binding.is_none() {
            return account.discard(op.id);
        }
        let route = task.binding.ok_or("download-stale")?;
        let action = match (op.operation, task.progress.phase) {
            (Action::Pause, Phase::Receiving) => b'P',
            (Action::Resume, Phase::Paused) => b'R',
            (Action::Cancel, _) => b'C',
            _ => return Err("download-stale"),
        };
        account.send(route.surface, command(action, route.native))?;
        let task = account.tasks.get_mut(&op.id).ok_or("download-stale")?;
        task.sent = Some(op.operation);
        task.revision += 1;
        Ok(())
    }

    pub(crate) fn publish(&self, op: Publish) -> Result<()> {
        let account = self.0.get(&op.identity_id).ok_or("download-owner")?;
        let mut account = account.lock().map_err(|_| "download-owner")?;
        let task = account
            .tasks
            .get_mut(&op.id)
            .filter(|task| task.revision == op.revision && task.progress.phase == Phase::Ready)
            .ok_or("download-stale")?;
        let output = task.ready.as_mut().ok_or("download-stale")?;
        let Some(destination) = op.destination else {
            return Ok(());
        };
        if !destination.is_absolute() || destination.file_name().is_none() || destination.exists() {
            return Err("download-destination");
        }
        let result = output.publish(&destination, |path| origin::mark(path, &task.source.origin));
        task.progress = output.progress();
        if result.is_ok() {
            // Only the receipt is needed after publishing. Release the
            // artifact slot before a second download of the same URL.
            task.ready.take();
        }
        task.revision += 1;
        result
    }
}

impl Account {
    fn root(&self) -> Result<PathBuf> {
        let base = crate::pages::transfer_directory(&self.data, "downloads-v1")
            .map_err(|_| "download-directory")?;
        crate::pages::transfer_directory(&base, &self.identity.to_string())
            .map_err(|_| "download-directory")
    }

    fn send(&self, surface: Uuid, data: Vec<u8>) -> Result<()> {
        self.pages
            .get(&surface)
            .ok_or("download-owner")?
            .try_send(data)
            .map_err(|_| "download-busy")
    }

    fn discard(&mut self, id: Uuid) -> Result<()> {
        let mut task = self.tasks.remove(&id).ok_or("download-stale")?;
        if let Some(ready) = task.ready.take() {
            return ready.discard();
        }
        if let Some(original) = task.original.take() {
            return original.abandon();
        }
        if let Some(transfer) = task.range.take() {
            return transfer.discard();
        }
        if task.saved != 0 || task.restart {
            self.manager
                .discard_partial(&self.root()?, self.identity, task.source.artifact)?;
        }
        Ok(())
    }
}

impl Task {
    fn phase(&mut self, value: Phase) {
        if self.progress.phase != value {
            self.progress.phase = value;
            self.revision += 1;
        }
    }

    fn can_rebind(&self) -> bool {
        self.binding.is_none()
            && self.saved > 0
            && !self.restart
            && self.progress.phase == Phase::Paused
    }

    fn disconnect(&mut self) {
        if let Some(range) = self.range.take()
            && !self.restart
            && range
                .progress()
                .total
                .is_some_and(|total| range.progress().received < total)
            && range.checkpoint().is_ok()
        {
            self.saved = range.progress().received;
        }
        self.original.take();
        self.binding = None;
        self.sent = None;
        if self.saved > 0 && !self.restart {
            self.progress.received = self.saved;
            self.phase(Phase::Paused);
        } else {
            self.phase(Phase::Failed);
        }
        self.revision += 1;
    }

    fn snapshot(&self, id: &Uuid, live: bool) -> Value {
        let phase = match self.progress.phase {
            Phase::Connecting => "connecting",
            Phase::Receiving => "receiving",
            Phase::Paused => "paused",
            Phase::Verifying => "verifying",
            Phase::Ready => "ready",
            Phase::Failed => "failed",
            Phase::Published => "published",
        };
        let mut value = json!({"id":id,"revision":self.revision,"name":self.source.origin,
            "received":self.progress.received,"phase":phase,"restartRequired":self.restart,
            "resumable":self.sent.is_none() && (self.binding.is_some() || self.can_rebind() && live),
            "waitingForPage":self.can_rebind() && !live, "pending":self.sent.is_some(),
        });
        if let Some(n) = self.progress.total {
            value["total"] = n.into();
        }
        value
    }
}

impl Connection {
    /// Only a live and attested page can accept a resumed request.
    pub(crate) fn activate(&mut self) -> io::Result<()> {
        if let Some(sender) = self.outbound.take() {
            self.account
                .lock()
                .map_err(|_| inactive())?
                .pages
                .insert(self.surface, sender);
        }
        Ok(())
    }

    pub(crate) fn deactivate(&self) -> io::Result<()> {
        self.account
            .lock()
            .map_err(|_| inactive())?
            .pages
            .remove(&self.surface);
        Ok(())
    }

    pub(crate) fn pending(&self) -> io::Result<Option<Vec<u8>>> {
        match self.pending.try_recv() {
            Ok(bytes) => Ok(Some(bytes)),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(_) => Err(inactive()),
        }
    }

    fn verify(&self, id: Uuid, original: Original, progress: Progress) -> io::Result<()> {
        let weak = Arc::downgrade(&self.account);
        thread::Builder::new()
            .name("browser-file-check".into())
            .spawn(move || {
                let result = original.complete(progress.received, progress.total);
                verified(weak, id, result);
            })?;
        Ok(())
    }
}

fn verified(account: Weak<Mutex<Account>>, id: Uuid, result: Result<Transfer>) {
    if let Some(account) = account.upgrade()
        && let Ok(mut account) = account.lock()
        && let Some(task) = account.tasks.get_mut(&id)
        && task.progress.phase == Phase::Verifying
    {
        task.saved = 0;
        task.ready = result.ok();
        task.phase(if task.ready.is_some() {
            Phase::Ready
        } else {
            Phase::Failed
        });
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let mut account = self.account.lock().unwrap_or_else(|e| e.into_inner());
        account.pages.remove(&self.surface);
        for task in account.tasks.values_mut() {
            if task
                .binding
                .is_some_and(|bound| bound.surface == self.surface)
            {
                task.disconnect();
            }
        }
    }
}
