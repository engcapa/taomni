//! A single in-memory selection, authorization or result. The session can
//! be revoked without waiting for SQLite or a running plugin host.
use super::{
    Result, account::Catalog, authority::Permission, denied, projection::Search, unavailable,
};
use crate::{
    orchestration::store::now_ms,
    plugin::{PluginRegistry, agent_mail::Reader},
};
use std::{
    sync::{Arc, Mutex, OnceLock, Weak},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub(super) enum Intent {
    Search(Search),
    Text(Search),
    Attachments(Search),
    Calendar(super::calendar::Window),
    Draft(super::draft::Plan),
    Device(super::device::Decision),
}
impl Intent {
    pub fn action(&self) -> super::Action {
        match self {
            Self::Search(search) | Self::Text(search) => search.action,
            Self::Attachments(_) => super::Action::AttachmentHeaders,
            Self::Calendar(_) => super::Action::Calendar,
            Self::Draft(_) => super::Action::Draft,
            Self::Device(decision) => decision.action(),
        }
    }
}
pub(super) struct Plan {
    pub account_ref: String,
    pub reader: Arc<Reader>,
    pub permission: Permission,
    pub intent: Intent,
    pub review: String,
    pub deadline: Instant,
}
impl Plan {
    pub fn search(&self) -> Result<&Search> {
        if let Intent::Search(search) | Intent::Text(search) = &self.intent {
            Ok(search)
        } else {
            Err(denied())
        }
    }
    pub fn check_time(&self) -> Result<()> {
        if self.deadline <= Instant::now() || self.permission.grant.expires_at_ms <= now_ms() {
            return Err(denied());
        }
        Ok(())
    }
}

pub(super) enum Phase {
    Opening,
    Accounts(Arc<Catalog>),
    Reviewing,
    Review(Arc<Catalog>, Arc<Plan>),
    Running,
    Device(Arc<Catalog>, Arc<super::device::Book>),
    AvailabilityResult(Arc<Catalog>, Arc<Plan>),
    TextSelection(Arc<Catalog>, Arc<super::message::text::List>),
    AttachmentSelection(Arc<Catalog>, Arc<super::message::attachments::List>),
    AttachmentResult(Arc<Catalog>, Arc<Plan>),
    Shown(
        Arc<Catalog>,
        Arc<Reader>,
        Option<Arc<super::message::Choices>>,
    ),
}

pub(super) struct Session {
    pub epoch: u64,
    pub id: String,
    pub request_id: String,
    pub stop: CancellationToken,
    pub expires_at: i64,
    pub mail_version: OnceLock<String>,
    pub device_host: OnceLock<Arc<Reader>>,
    deadline: Instant,
    registry: Weak<PluginRegistry>,
    phase: Mutex<Phase>,
}
impl Session {
    pub fn registry(&self) -> Result<Arc<PluginRegistry>> {
        self.registry.upgrade().ok_or_else(unavailable)
    }
    fn cancel(&self) {
        self.stop.cancel();
        if let Some(registry) = self.registry.upgrade() {
            registry.cancel_request(taomni_mail_api::SLUG, &self.request_id);
        }
    }
    pub(super) fn expire_review(&self, id: &str) {
        let mut phase = self.phase.lock().unwrap_or_else(|e| e.into_inner());
        if let Phase::Review(catalog, plan) = &*phase {
            if matches!(plan.intent, Intent::Draft(_) | Intent::Device(_)) && plan.review == id {
                *phase = Phase::Accounts(catalog.clone());
            }
        }
    }
    pub fn live(&self) -> bool {
        !self.stop.is_cancelled() && self.deadline > Instant::now() && self.expires_at > now_ms()
    }
    pub fn access<T>(&self, apply: impl FnOnce(&mut Phase) -> Result<T>) -> Result<T> {
        let mut phase = self.phase.lock().map_err(|_| denied())?;
        if !self.live() {
            return Err(denied());
        }
        apply(&mut phase)
    }
    pub fn consume(&self, id: &str, confirmed: bool) -> Result<(Arc<Catalog>, Arc<Plan>)> {
        self.access(|phase| {
            let Phase::Review(catalog, plan) = phase else {
                return Err(denied());
            };
            if !confirmed || plan.review != id {
                return Err(denied());
            }
            plan.check_time()?;
            let result = (catalog.clone(), plan.clone());
            *phase = Phase::Running;
            Ok(result)
        })
    }
}

#[derive(Default)]
pub(crate) struct Manager(Mutex<Option<Arc<Session>>>, pub(super) Mutex<()>);
impl Manager {
    pub(super) fn open(
        &self,
        id: String,
        epoch: u64,
        registry: Weak<PluginRegistry>,
    ) -> Result<Arc<Session>> {
        if !Uuid::parse_str(&id).is_ok_and(|v| v.get_version_num() == 4 && v.to_string() == id) {
            return Err(denied());
        }
        let session = Arc::new(Session {
            epoch,
            id,
            registry,
            request_id: Uuid::new_v4().to_string(),
            stop: CancellationToken::new(),
            expires_at: now_ms() + 180_000,
            mail_version: OnceLock::new(),
            device_host: OnceLock::new(),
            deadline: Instant::now() + Duration::from_secs(180),
            phase: Mutex::new(Phase::Opening),
        });
        let old = {
            let mut slot = self.0.lock().map_err(|_| denied())?;
            if slot.as_ref().is_some_and(|live| live.id == session.id) {
                return Err(denied());
            }
            slot.replace(session.clone())
        };
        if let Some(old) = old {
            old.cancel();
        }
        Ok(session)
    }
    pub(super) fn get(&self, id: &str, epoch: u64) -> Result<Arc<Session>> {
        self.0
            .lock()
            .map_err(|_| denied())?
            .as_ref()
            .filter(|s| s.id == id && s.epoch == epoch && s.live())
            .cloned()
            .ok_or_else(denied)
    }
    pub(super) fn clear(&self, id: &str) {
        self.remove(|live| live.id == id)
    }
    pub(super) fn retire(&self, session: &Arc<Session>) {
        self.remove(|live| Arc::ptr_eq(live, session))
    }
    pub(in crate::orchestration) fn revoke(&self) {
        self.remove(|_| true)
    }
    fn remove(&self, when: impl FnOnce(&Arc<Session>) -> bool) {
        let old = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take_if(|s| when(s));
        if let Some(session) = old {
            session.cancel();
        }
    }
}
