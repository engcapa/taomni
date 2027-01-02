//! All times are supplied by the caller. Only the per-profile worker dequeues
//! work; a window can report facts but cannot choose an interval or approve I/O.
use serde::Deserialize;
use std::{collections::BTreeMap, time::Duration};
use tokio::time::Instant;
use uuid::Uuid;

const fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}
const BATCH: Duration = Duration::from_millis(1200);
const DEDUP: Duration = seconds(2);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Scope {
    Notes,
    Totp,
    Files,
}

impl From<taomni_sync::Kind> for Scope {
    fn from(value: taomni_sync::Kind) -> Self {
        match value {
            taomni_sync::Kind::Notes => Self::Notes,
            taomni_sync::Kind::Totp => Self::Totp,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Reason {
    Startup,
    Saved,
    Module,
    Activity,
    Window,
    Online,
    Offline,
    Unlock,
    Config,
    Retry,
    Resume,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Visibility {
    Hidden,
    Visible,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Hint {
    changed: Option<taomni_sync::Kind>,
    reason: Option<Reason>,
    pub source_id: Option<Uuid>,
    pub visibility: Option<Visibility>,
    scope: Option<Scope>,
}

impl Hint {
    fn reason(&self) -> Reason {
        self.reason.unwrap_or(if self.changed.is_some() {
            Reason::Saved
        } else {
            Reason::Retry
        })
    }

    pub(super) fn scope(&self) -> Option<Scope> {
        self.scope.or_else(|| self.changed.map(Into::into))
    }

    pub(in crate::storage) fn detached(&self, label: &str) -> bool {
        let owner = match label {
            "plugin-mfa" => Scope::Totp,
            _ if label.starts_with("notes-") => Scope::Notes,
            _ => return false,
        };
        self.scope() == Some(owner)
            && self.source_id.is_none()
            && matches!(
                self.reason(),
                Reason::Activity | Reason::Module | Reason::Window | Reason::Saved
            )
    }

    pub(super) fn saved_files(&self) -> bool {
        self.reason() == Reason::Saved && self.scope().is_none_or(|s| s == Scope::Files)
    }

    fn validate(&self) -> Result<(), String> {
        if self
            .changed
            .is_some_and(|kind| self.scope() != Some(kind.into()) || self.reason() != Reason::Saved)
            || (matches!(self.reason(), Reason::Saved | Reason::Module)
                && self.scope().is_none()
                && self.source_id.is_none())
        {
            return Err("INVALID_INPUT".into());
        }
        Ok(())
    }
}

#[derive(Default)]
struct Window {
    visibility: Option<Visibility>,
    used: Option<(Scope, Option<Uuid>, Instant)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Source {
    pub scope: Scope,
    pub automatic: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Block {
    Transient,
    Locked,
    Access,
    Busy,
    Review,
}

#[derive(Default)]
struct Slot {
    completed: Option<Instant>,
    first_success: Option<Instant>,
    change: Option<Instant>,
    batch: Option<Instant>,
    immediate: Option<Instant>,
    last_event: Option<Instant>,
    block: Option<(Block, Instant)>,
    server_floor: Option<Instant>,
    failures: u8,
}

impl Slot {
    fn quick(&self, now: Instant) -> bool {
        self.change
            .is_some_and(|at| now.duration_since(at) < seconds(30))
    }

    fn interval(&self, now: Instant, automatic: bool, hidden: bool, active: bool) -> Duration {
        seconds(if !automatic {
            90
        } else if self.quick(now) {
            5
        } else if hidden {
            120
        } else if active {
            15
        } else if self
            .change
            .or(self.first_success)
            .is_some_and(|at| now.duration_since(at) >= seconds(300))
        {
            60
        } else {
            30
        })
    }

    fn deadline(&self, now: Instant, interval: Duration) -> Instant {
        let next = if let Some((_, until)) = self.block {
            until.max(self.batch.unwrap_or(until))
        } else if let Some(at) = self.immediate.or(self.batch) {
            at
        } else {
            self.completed.map_or(now, |last| last + interval)
        };
        self.server_floor.map_or(next, |floor| next.max(floor))
    }

    fn request(&mut self, now: Instant, reason: Reason) {
        let blocked = self.block.map(|(kind, _)| kind);
        match reason {
            Reason::Online if blocked == Some(Block::Transient) => self.block = None,
            Reason::Unlock if blocked == Some(Block::Locked) => self.block = None,
            Reason::Retry => self.block = None,
            Reason::Unlock => return,
            _ if blocked.is_some() => return,
            _ if self
                .last_event
                .is_some_and(|last| now.duration_since(last) < DEDUP) =>
            {
                return;
            }
            _ => {}
        }
        self.last_event = Some(now);
        self.immediate.get_or_insert(now);
    }

    fn finish(&mut self, now: Instant, error: Option<&str>) {
        self.completed = Some(now);
        self.block = match error {
            Some(
                "NETWORK" | "TIMEOUT" | "SYNC_PENDING" | "RESULT_UNKNOWN" | "RATE_LIMITED"
                | "PROXY",
            ) => {
                let delay = (10_u64 << self.failures.min(3)).min(60);
                self.failures = self.failures.saturating_add(1);
                Some((Block::Transient, now + seconds(delay)))
            }
            Some("SYNC_AGAIN" | "STALE_REVIEW") => Some((Block::Review, now + seconds(2))),
            Some("VAULT_LOCKED" | "VAULT_EMPTY" | "KEY_REQUIRED") => {
                Some((Block::Locked, now + seconds(90)))
            }
            Some(
                "AUTH_REQUIRED"
                | "IDENTITY_CHANGED"
                | "ACCESS_REVOKED"
                | "RECOVERY_MISSING"
                | "PERMISSION"
                | "PROVIDER_UNAVAILABLE"
                | "PROVIDER_MISMATCH",
            ) => Some((Block::Access, now + seconds(90))),
            _ => {
                if error.is_none() {
                    self.first_success.get_or_insert(now);
                }
                self.failures = 0;
                None
            }
        };
    }
}

#[derive(Default)]
pub(super) struct Scheduler {
    slots: BTreeMap<Uuid, (Source, Slot)>,
    windows: BTreeMap<String, Window>,
    offline: bool,
}

impl Scheduler {
    pub(super) fn reconcile(&mut self, sources: &BTreeMap<Uuid, Source>, now: Instant) {
        self.slots.retain(|id, _| sources.contains_key(id));
        for (&id, &source) in sources {
            let (old, slot) = self
                .slots
                .entry(id)
                .or_insert_with(|| (source, Slot::default()));
            if *old != source {
                *old = source;
                if source.automatic {
                    slot.request(now, Reason::Retry);
                } else {
                    slot.immediate = None;
                    slot.batch = None;
                }
            }
        }
    }

    pub(super) fn registered(&self, label: &str) -> bool {
        self.windows.contains_key(label)
    }

    pub(super) fn forget(&mut self, label: &str) {
        self.windows.remove(label);
    }

    /// Returns exactly the saved sources whose dirty generations must advance.
    pub(super) fn hint(
        &mut self,
        now: Instant,
        label: &str,
        hint: Hint,
        linked: impl Fn(Uuid) -> bool,
    ) -> Result<Vec<Uuid>, String> {
        hint.validate()?;
        let reason = hint.reason();
        let mut scope = hint.scope();
        if let Some(id) = hint.source_id {
            let (source, _) = self.slots.get(&id).ok_or("NOT_FOUND")?;
            if scope.is_some_and(|s| s != source.scope) {
                return Err("INVALID_INPUT".into());
            }
            scope = Some(source.scope);
        }
        let window = self.windows.entry(label.to_owned()).or_default();
        if hint.visibility.is_some() {
            window.visibility = hint.visibility;
        }
        let reconnected = reason == Reason::Online && self.offline;
        match reason {
            Reason::Offline => self.offline = true,
            Reason::Online | Reason::Startup => self.offline = false,
            Reason::Module | Reason::Activity => {
                window.used = scope.map(|s| (s, hint.source_id, now));
            }
            _ => {}
        }
        let mut dirty = Vec::new();
        for (&id, (source, slot)) in &mut self.slots {
            if hint.source_id.is_some_and(|uid| uid != id)
                || scope.is_some_and(|s| s != source.scope)
            {
                continue;
            }
            match reason {
                Reason::Saved if source.automatic => {
                    if source.scope == Scope::Files && !linked(id) {
                        continue;
                    }
                    slot.change = Some(now);
                    slot.batch.get_or_insert(now + BATCH);
                    dirty.push(id);
                }
                Reason::Retry | Reason::Unlock => slot.request(now, reason),
                Reason::Online
                    if source.automatic || slot.block.is_some() || slot.batch.is_some() =>
                {
                    if reconnected {
                        slot.last_event = None;
                    }
                    slot.request(now, reason)
                }
                Reason::Startup | Reason::Module | Reason::Resume if source.automatic => {
                    slot.request(now, reason)
                }
                _ => {}
            }
        }
        Ok(dirty)
    }

    fn deadline(&self, id: Uuid, now: Instant) -> Option<Instant> {
        if self.offline {
            return None;
        }
        let (source, slot) = self.slots.get(&id)?;
        let mut hidden = !self.windows.is_empty();
        let mut active = false;
        for window in self.windows.values() {
            if window.visibility == Some(Visibility::Hidden) {
                continue;
            }
            hidden = false;
            active |= window.used.is_some_and(|(scope, target, at)| {
                scope == source.scope
                    && target.is_none_or(|target| target == id)
                    && now.duration_since(at) < seconds(60)
            });
        }
        Some(slot.deadline(now, slot.interval(now, source.automatic, hidden, active)))
    }

    pub(super) fn wait(&self, now: Instant) -> Option<Duration> {
        self.slots
            .keys()
            .filter_map(|id| self.deadline(*id, now))
            .min()
            .map(|at| at.saturating_duration_since(now))
    }

    /// Bound each round to one pass per source, even if it changes again
    /// while running. Oldest deadlines break ties within each priority.
    pub(super) fn due(&self, now: Instant) -> Vec<Uuid> {
        let mut due = Vec::new();
        for (&id, (_, slot)) in &self.slots {
            if let Some(at) = self.deadline(id, now).filter(|at| *at <= now) {
                due.push((slot.batch.is_none(), at, id));
            }
        }
        due.sort_unstable();
        due.into_iter().map(|(_, _, id)| id).collect()
    }

    pub(super) fn queued(&self, id: Uuid, now: Instant) -> Duration {
        self.deadline(id, now)
            .map_or(Duration::ZERO, |at| now.saturating_duration_since(at))
    }

    pub(super) fn rate_limited(&self, id: Uuid, now: Instant) -> bool {
        self.slots
            .get(&id)
            .and_then(|(_, s)| s.server_floor)
            .is_some_and(|until| until > now)
    }

    pub(super) fn begin(&mut self, id: Uuid, now: Instant, explicit: bool) -> bool {
        if !explicit && self.deadline(id, now).is_none_or(|at| at > now) {
            return false;
        }
        if let Some((_, slot)) = self.slots.get_mut(&id) {
            slot.immediate = None;
            slot.batch = None;
            slot.block = None;
        }
        true
    }

    pub(super) fn busy(&mut self, id: Uuid, now: Instant) {
        if let Some((_, slot)) = self.slots.get_mut(&id)
            && !slot.block.is_some_and(|(_, until)| until > now)
        {
            slot.block = Some((Block::Busy, now + seconds(1)));
        }
    }

    pub(super) fn finish(&mut self, id: Uuid, now: Instant, error: Option<&str>) {
        if let Some((_, slot)) = self.slots.get_mut(&id) {
            slot.finish(now, error);
        }
    }

    pub(super) fn change(&mut self, id: Uuid, now: Instant) {
        if let Some((_, slot)) = self.slots.get_mut(&id) {
            slot.change = Some(now);
        }
    }

    pub(super) fn defer(&mut self, id: Uuid, until: Instant) {
        if let Some((_, slot)) = self.slots.get_mut(&id) {
            slot.server_floor = Some(slot.server_floor.map_or(until, |old| old.max(until)));
        }
    }

    pub(super) fn approved(&mut self, id: Uuid, now: Instant) {
        if let Some((_, slot)) = self.slots.get_mut(&id) {
            slot.batch.get_or_insert(now + BATCH);
        }
    }
}

#[cfg(test)]
mod tests;
