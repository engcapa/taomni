//! Trusted native session state. Nothing in this module is deserializable from
//! renderer JSON. A new host instance starts without surfaces or grants.
use crate::profile::web;
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};
use url::Url;
use uuid::Uuid;

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Owner {
    pub host: Uuid,
    pub generation: Uuid,
    pub window: Uuid,
    pub surface: Uuid,
    pub identity: Uuid,
    pub route_revision: u64,
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Document {
    pub owner: Owner,
    pub frame: String,
    pub top_origin: String,
    pub frame_origin: String,
    pub navigation: u64,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Action {
    Popup,
    ClipboardRead,
    ClipboardWrite,
    FileSelection,
    Camera,
    Microphone,
    Fullscreen,
    Observe,
    Screenshot,
    Fill,
    Submit,
    Download,
}
impl Action {
    fn agent(self) -> bool {
        matches!(
            self,
            Self::Observe | Self::Screenshot | Self::Fill | Self::Submit | Self::Download
        )
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Request {
    document: Document,
    action: Action,
    task: Option<Uuid>,
    expires: Instant,
    approved: bool,
}
struct Transfer {
    id: Uuid,
    to: Uuid,
    deadline: Instant,
}
#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub enum Phase {
    Active,
    CloseRequested,
    Closing,
    Closed,
    Revoked,
}

pub struct Surface {
    owner: Owner,
    phase: Phase,
    sequence: u64,
    navigation: u64,
    pending: Option<(Uuid, Url)>,
    committed: Option<Url>,
    transfer: Option<Transfer>,
    requests: HashMap<Uuid, Request>,
    agent: Option<(Uuid, Instant, u8)>,
    audit: VecDeque<(Uuid, Action)>,
    hidden: bool,
}
impl Surface {
    pub fn new(owner: Owner) -> Self {
        Self {
            owner,
            phase: Phase::Active,
            sequence: 0,
            navigation: 0,
            pending: None,
            committed: None,
            transfer: None,
            requests: HashMap::new(),
            agent: None,
            audit: VecDeque::new(),
            hidden: true,
        }
    }
    pub fn owner(&self) -> &Owner {
        &self.owner
    }
    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn visible(&mut self, owner: &Owner, visible: bool) -> bool {
        if owner != &self.owner || self.phase != Phase::Active {
            return false;
        }
        self.hidden = !visible;
        if self.hidden {
            self.revoke_actions();
        }
        true
    }
    pub fn input(&mut self, owner: &Owner, sequence: u64) -> bool {
        if !self.live(owner) || self.sequence.checked_add(1) != Some(sequence) {
            return false;
        }
        self.sequence = sequence;
        true
    }
    fn live(&self, owner: &Owner) -> bool {
        &self.owner == owner && self.phase == Phase::Active && !self.hidden
    }
    pub fn prepare_transfer(&mut self, owner: &Owner, to: Uuid, now: Instant) -> Option<Uuid> {
        if !self.live(owner)
            || to == owner.window
            || to.is_nil()
            || self.pending.is_some()
            || self.transfer.as_ref().is_some_and(|t| t.deadline > now)
        {
            return None;
        }
        let id = Uuid::new_v4();
        self.transfer = Some(Transfer {
            id,
            to,
            deadline: now + Duration::from_secs(10),
        });
        Some(id)
    }
    pub fn destination_ready(&mut self, id: Uuid, window: Uuid, now: Instant) -> bool {
        let Some(t) = &self.transfer else {
            return false;
        };
        if id != t.id
            || t.to != window
            || now >= t.deadline
            || self.phase != Phase::Active
            || self.pending.is_some()
            || self.hidden
        {
            return false;
        }
        self.transfer = None;
        self.revoke_actions();
        self.owner.window = window;
        self.owner.surface = Uuid::new_v4();
        self.sequence = 0;
        true
    }
    pub fn begin(&mut self, owner: &Owner, address: &str) -> Option<Uuid> {
        if !self.live(owner) {
            return None;
        }
        let url = web(address).ok()?;
        let id = Uuid::new_v4();
        self.navigation = self.navigation.checked_add(1)?;
        self.transfer = None;
        self.revoke_actions();
        self.committed = None;
        self.pending = Some((id, url));
        Some(id)
    }
    /// Every redirected main-frame destination goes through the same policy.
    pub fn redirect(&mut self, id: Uuid, address: &str) -> bool {
        let Some((op, target)) = &mut self.pending else {
            return false;
        };
        if *op != id || self.phase != Phase::Active {
            return false;
        }
        let Ok(url) = web(address) else {
            self.pending = None;
            return false;
        };
        *target = url;
        true
    }
    pub fn stop(&mut self, id: Uuid) -> bool {
        if self.pending.as_ref().is_none_or(|(op, _)| *op != id) {
            return false;
        }
        self.pending = None;
        true
    }
    pub fn commit(&mut self, id: Uuid, final_url: &str) -> bool {
        if self.phase != Phase::Active
            || self
                .pending
                .as_ref()
                .is_none_or(|(op, url)| *op != id || web(final_url).as_ref() != Ok(url))
        {
            return false;
        }
        self.committed = self.pending.take().map(|(_, url)| url);
        true
    }
    pub fn document(&self, frame: &str, url: &str) -> Option<Document> {
        if frame.is_empty() || frame.len() > 256 || !self.live(&self.owner) {
            return None;
        }
        Some(Document {
            owner: self.owner.clone(),
            frame: frame.to_owned(),
            navigation: self.navigation,
            top_origin: self.committed.as_ref()?.origin().ascii_serialization(),
            frame_origin: web(url).ok()?.origin().ascii_serialization(),
        })
    }
    fn matches(&self, doc: &Document) -> bool {
        self.live(&doc.owner)
            && doc.navigation == self.navigation
            && self
                .committed
                .as_ref()
                .is_some_and(|url| url.origin().ascii_serialization() == doc.top_origin)
            && doc.frame_origin == doc.top_origin
            && doc.top_origin.starts_with("https://")
    }
    /// Only the native approval path may create a task binding. No IPC method
    /// registers this service while the Agent contract is disabled.
    pub fn bind_task(&mut self, doc: &Document, task: Uuid, budget: u8, now: Instant) -> bool {
        if !self.matches(doc) || task.is_nil() || !(1..=16).contains(&budget) {
            return false;
        }
        self.revoke_actions();
        self.agent = Some((task, now + Duration::from_secs(120), budget));
        true
    }
    fn task_valid(&self, task: Option<Uuid>, action: Action, now: Instant) -> bool {
        if !action.agent() {
            return task.is_none();
        }
        self.agent
            .is_some_and(|(id, deadline, n)| Some(id) == task && deadline > now && n > 0)
    }
    pub fn request(
        &mut self,
        doc: &Document,
        action: Action,
        task: Option<Uuid>,
        now: Instant,
    ) -> Option<Uuid> {
        self.requests.retain(|_, r| r.expires > now);
        if self.requests.len() >= 32 || !self.matches(doc) || !self.task_valid(task, action, now) {
            return None;
        }
        let id = Uuid::new_v4();
        self.requests.insert(
            id,
            Request {
                document: doc.clone(),
                action,
                task,
                expires: now + Duration::from_secs(30),
                approved: false,
            },
        );
        Some(id)
    }
    pub fn decide(&mut self, id: Uuid, current: &Document, approve: bool, now: Instant) -> bool {
        let Some(mut r) = self.requests.remove(&id) else {
            return false;
        };
        if !approve
            || r.approved
            || !self.matches(current)
            || r.document != *current
            || r.expires <= now
            || !self.task_valid(r.task, r.action, now)
        {
            return false;
        }
        r.approved = true;
        self.requests.insert(id, r);
        true
    }
    pub fn consume(
        &mut self,
        id: Uuid,
        current: &Document,
        action: Action,
        task: Option<Uuid>,
        now: Instant,
    ) -> bool {
        let Some(r) = self.requests.remove(&id) else {
            return false;
        };
        if !r.approved
            || r.document != *current
            || !self.matches(current)
            || r.task != task
            || r.action != action
            || r.expires <= now
            || !self.task_valid(task, action, now)
        {
            return false;
        }
        if let Some(task) = task {
            if let Some((_, _, remaining)) = &mut self.agent {
                *remaining -= 1;
            }
            if self.audit.len() >= 128 {
                self.audit.pop_front();
            }
            self.audit.push_back((task, action));
        }
        true
    }
    pub fn issued(&self, task: Uuid) -> impl Iterator<Item = Action> + '_ {
        self.audit
            .iter()
            .filter(move |(id, _)| *id == task)
            .map(|(_, action)| *action)
    }
    pub fn revoke_actions(&mut self) {
        self.agent = None;
        self.requests.clear();
    }
    pub fn request_close(&mut self, owner: &Owner) -> bool {
        if owner != &self.owner || self.phase != Phase::Active {
            return false;
        }
        self.phase = Phase::CloseRequested;
        self.transfer = None;
        self.revoke_actions();
        true
    }
    pub fn before_unload(&mut self, allow: bool) -> bool {
        if self.phase != Phase::CloseRequested {
            return false;
        }
        self.phase = if allow { Phase::Closing } else { Phase::Active };
        if allow {
            self.pending = None;
            self.hidden = true;
        }
        true
    }
    pub fn revoke(&mut self) {
        if self.phase == Phase::Closed {
            return;
        }
        self.phase = Phase::Revoked;
        self.hidden = true;
        self.transfer = None;
        self.pending = None;
        self.committed = None;
        self.revoke_actions();
    }
    pub fn closed(&mut self, owner: &Owner) -> bool {
        if owner != &self.owner || !matches!(self.phase, Phase::Closing | Phase::Revoked) {
            return false;
        }
        self.phase = Phase::Closed;
        true
    }
}
