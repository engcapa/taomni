use super::*;
use crate::downloads::MAX_BYTES;
use serde::Deserialize;

#[derive(Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Status {
    Begin,
    Receiving,
    Paused,
    Complete,
    Interrupted,
    Cancelled,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    event: Status,
    id: u32,
    received: u64,
    total: Option<u64>,
    original: Option<String>,
    address: Option<String>,
    digest: Option<String>,
    tag: Option<String>,
}

impl Connection {
    pub(crate) fn event(&self, body: &[u8]) -> io::Result<()> {
        if body.first() == Some(&b'X') {
            return self.range_event(&body[1..]);
        }
        let event: Event = serde_json::from_slice(body).map_err(|_| inactive())?;
        if event.id == 0
            || event.id >= replay::BASE
            || event.received > MAX_BYTES
            || event
                .total
                .is_some_and(|n| n == 0 || n > MAX_BYTES || n < event.received)
        {
            return Err(inactive());
        }
        let route = Binding {
            surface: self.surface,
            native: event.id,
        };
        let mut account = self.account.lock().map_err(|_| inactive())?;
        if event.event == Status::Begin {
            if account.tasks.values().any(|t| t.binding == Some(route)) {
                return Err(inactive());
            }
            if !matches!(account.begin(route, event), Ok(true)) {
                account
                    .send(self.surface, command(b'C', route.native))
                    .map_err(|_| inactive())?;
            }
            return Ok(());
        }
        if event.original.is_some()
            || event.address.is_some()
            || event.tag.is_some()
            || event.digest.is_some()
        {
            return Err(inactive());
        }
        let Some((&id, task)) = account
            .tasks
            .iter_mut()
            .find(|(_, t)| t.binding == Some(route))
        else {
            // A cancelled reservation never became a transfer.
            return if event.event == Status::Cancelled {
                Ok(())
            } else {
                Err(inactive())
            };
        };
        if event.received < task.progress.received
            || task
                .progress
                .total
                .is_some_and(|size| event.total != Some(size))
        {
            return Err(inactive());
        }
        task.progress.received = event.received;
        task.progress.total = event.total;
        match event.event {
            Status::Begin => return Err(inactive()),
            Status::Cancelled if task.sent == Some(Action::Cancel) => {
                account.discard(id).map_err(|_| inactive())?;
            }
            Status::Interrupted | Status::Cancelled => task.disconnect(),
            Status::Complete => {
                let original = task.original.take().ok_or_else(inactive)?;
                task.sent = None;
                task.binding = None;
                task.phase(Phase::Verifying);
                self.verify(id, original, task.progress)?;
            }
            Status::Receiving | Status::Paused => {
                let paused = event.event == Status::Paused;
                if let Some(total) = event.total
                    && let Some(tag) = &task.source.tag
                    && event.received > task.saved
                    && (paused || event.received - task.saved >= 2 * 1024 * 1024)
                    && task
                        .original
                        .as_mut()
                        .ok_or_else(inactive)?
                        .preserve(event.received, total, tag)
                        .is_ok()
                {
                    task.saved = event.received;
                }
                if task.sent
                    == Some(if paused {
                        Action::Pause
                    } else {
                        Action::Resume
                    })
                {
                    task.sent = None;
                }
                task.phase(if paused {
                    Phase::Paused
                } else {
                    Phase::Receiving
                });
            }
        }
        Ok(())
    }
}

impl Account {
    fn begin(&mut self, binding: Binding, event: Event) -> Result<bool> {
        if self.tasks.len() >= 128 {
            let done = self
                .tasks
                .iter()
                .find_map(|(&id, t)| (t.progress.phase == Phase::Published).then_some(id));
            if let Some(id) = done {
                self.tasks.remove(&id);
            } else {
                return Err("download-limit");
            }
        }
        let source = replay::Source::new(
            event.original.ok_or("download-url")?,
            event.address.ok_or("download-url")?,
            event.tag,
            event.digest,
            event.total,
        )?;
        let root = self.root()?;
        let existing = self.tasks.iter().find_map(|(&id, t)| {
            (t.source.artifact == source.artifact && t.progress.phase != Phase::Published)
                .then_some(id)
        });
        if let Some(id) = existing {
            let task = self.tasks.get(&id).ok_or("download-owner")?;
            if task.progress.phase != Phase::Failed || task.restart {
                return Ok(false);
            }
            self.discard(id)?;
        }
        let mut task = Task {
            binding: Some(binding),
            revision: 1,
            source,
            ready: None,
            range: None,
            original: None,
            saved: 0,
            sent: None,
            restart: false,
            progress: Progress {
                phase: Phase::Connecting,
                received: event.received,
                total: event.total,
            },
        };
        let id = Uuid::new_v4();
        match self
            .manager
            .previous(&root, self.identity, task.source.artifact)
        {
            Ok(Some(saved))
                if saved.checksum == task.source.digest
                    && Some(&saved.tag) == task.source.tag.as_ref()
                    && saved.total == event.total =>
            {
                task.binding = None;
                task.saved = saved.received;
                task.progress.received = saved.received;
                task.phase(Phase::Paused);
                self.tasks.insert(id, task);
                return Ok(false);
            }
            Ok(None) => (),
            Err("download-busy") => return Ok(false),
            _ => {
                task.binding = None;
                task.restart = true;
                task.phase(Phase::Failed);
                self.tasks.insert(id, task);
                return Ok(false);
            }
        }
        let original = self.manager.original(
            &root,
            self.identity,
            task.source.artifact,
            task.source.digest,
            Box::new(|| {}),
        );
        let Ok(original) = original else {
            task.binding = None;
            task.restart = matches!(original, Err("download-existing-partial"));
            task.phase(Phase::Failed);
            self.tasks.insert(id, task);
            return Ok(false);
        };
        let staging = original.staging();
        let path = staging
            .to_str()
            .filter(|s| s.len() <= 32760)
            .ok_or("download-directory")?;
        let mut payload = command(b'B', binding.native);
        payload.extend_from_slice(path.as_bytes());
        self.send(binding.surface, payload)?;
        task.original = Some(original);
        self.tasks.insert(id, task);
        Ok(true)
    }
}
