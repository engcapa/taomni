//! Short-lived, single-use web link decisions. One resource table belongs
//! to one native WebView. Labels and renderer-supplied request IDs are not
//! authority and cannot revive a decision in a replacement window.
use crate::viewer::local_html_policy::{Link, link_choice::Preference};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{ResourceId, ResourceTable};

const LIFETIME: Duration = Duration::from_secs(120);
const REPLAY: Duration = Duration::from_millis(1500);
const MAX_PENDING: usize = 64;
pub(super) const STALE: &str = "LINK_STALE";
pub(super) const DENIED: &str = "LINK_DENIED";

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Target {
    Default,
    System,
    #[serde(alias = "internal")]
    Plugin,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Action {
    Cancel,
    Copy,
    #[serde(skip)]
    Plugin,
    System,
    Manage,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Offer {
    pub token: String,
    pub href: String,
    pub target: Link,
    pub warning: bool,
}

pub(super) struct Admission {
    pub label: String,
    pub generation: String,
    pub module_id: Option<String>,
    pub activation: Option<Arc<dyn Send + Sync>>,
    pub tab: Option<Arc<super::detached::LinkTab>>,
}

impl Admission {
    pub fn matches(&self, current: &Self) -> bool {
        self.label == current.label
            && self.generation == current.generation
            && self.module_id == current.module_id
            && match (&self.tab, &current.tab) {
                (None, None) => true,
                (Some(first), Some(second)) => Arc::ptr_eq(first, second),
                _ => false,
            }
            && match (&self.activation, &current.activation) {
                (None, None) => self.module_id.is_none(),
                (Some(first), Some(second)) => {
                    self.module_id.is_some() && Arc::ptr_eq(first, second)
                }
                _ => false,
            }
    }
}

pub(super) struct Ticket {
    pub target: Link,
    pub caller: Admission,
    pub request_id: String,
    pub href: String,
    pub source: String,
    pub preference: Option<Preference>,
    expires_at: Instant,
}

impl Ticket {
    pub fn authorize(
        &self,
        caller: &Admission,
        current: Option<&Preference>,
        now: Instant,
    ) -> Result<(), &'static str> {
        if self.expires_at <= now
            || !self.caller.matches(caller)
            || self.preference.as_ref() != current
        {
            return Err(STALE);
        }
        Ok(())
    }
}

#[derive(Default)]
struct State {
    page_window: Option<uuid::Uuid>,
    #[cfg(target_os = "linux")]
    preedit: Arc<std::sync::atomic::AtomicU64>,
    pending: HashMap<String, Ticket>,
    used: HashMap<String, Option<Instant>>,
}

impl State {
    fn expire(&mut self, now: Instant) {
        self.pending.retain(|_, ticket| ticket.expires_at > now);
        self.used
            .retain(|_, until| until.is_none_or(|expiry| expiry > now));
    }
}

#[derive(Default)]
pub(super) struct Ledger(
    Mutex<State>,
    pub(super) super::page::Launches,
    pub(super) std::sync::OnceLock<uuid::Uuid>,
);
impl tauri::Resource for Ledger {}

/// Kept inside the WebView's own table, including when several windows are
/// open in the same application profile. No resource ID leaves native code.
pub(super) struct WindowLease {
    id: ResourceId,
    pub ledger: Arc<Ledger>,
    pub tab: Option<Arc<super::detached::LinkTab>>,
}

impl WindowLease {
    #[cfg(target_os = "linux")]
    pub fn preedit_epoch(
        &self,
        window: uuid::Uuid,
    ) -> Result<Arc<std::sync::atomic::AtomicU64>, &'static str> {
        let state = self.ledger.0.lock().map_err(|_| DENIED)?;
        if state.page_window != Some(window) {
            return Err(DENIED);
        }
        Ok(Arc::clone(&state.preedit))
    }

    pub fn page_window(&self) -> Result<uuid::Uuid, &'static str> {
        let mut state = self.ledger.0.lock().map_err(|_| DENIED)?;
        Ok(*state.page_window.get_or_insert_with(uuid::Uuid::new_v4))
    }

    pub fn acquire(table: &mut ResourceTable) -> Self {
        let tab = super::detached::binding(table);
        for (id, _) in table.names() {
            if let Ok(ledger) = table.get::<Ledger>(id) {
                return Self { id, ledger, tab };
            }
        }
        let ledger = Arc::new(Ledger::default());
        Self {
            id: table.add_arc(ledger.clone()),
            ledger,
            tab,
        }
    }

    pub fn live(&self, table: &ResourceTable) -> bool {
        match (&self.tab, super::detached::binding(table)) {
            (Some(previous), Some(current)) if Arc::ptr_eq(previous, &current) => {}
            (None, None) => {}
            _ => return false,
        }
        table
            .get::<Ledger>(self.id)
            .is_ok_and(|entry| Arc::ptr_eq(&self.ledger, &entry))
    }
}

pub(super) struct Proposal {
    pub href: String,
    pub request_id: String,
    pub source: String,
    pub target: Target,
}

impl Ledger {
    pub fn prepare(
        &self,
        proposal: Proposal,
        caller: Admission,
        preference: Option<Preference>,
        now: Instant,
    ) -> Result<Offer, &'static str> {
        let Proposal {
            href,
            request_id,
            source,
            target,
        } = proposal;
        if request_id.is_empty()
            || request_id.len() > 128
            || request_id.trim() != request_id
            || request_id.chars().any(char::is_control)
            || source.is_empty()
            || source.len() > 80
            || source.chars().any(char::is_control)
            // Offline documents always need their dedicated visible consent.
            // A profile default must never silently authorize an external URL.
            || (source == "browser-local" && target == Target::Default)
            || !href.split_once("://").is_some_and(|(scheme, _)| {
                scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
            })
        {
            return Err(DENIED);
        }
        let url = super::validate_web_url(&href).map_err(|_| DENIED)?;
        let href = url.to_string();
        if href.len() > super::MAX_URL_LENGTH {
            return Err(DENIED);
        }
        let (target, warning) = match (target, preference.as_ref()) {
            (Target::Default, Some(value)) => (value.target, value.warning),
            (Target::System, None) => (Link::System, false),
            (Target::Plugin, None) => (Link::Plugin, false),
            _ => return Err(DENIED),
        };
        let mut state = self.0.lock().map_err(|_| DENIED)?;
        state.expire(now);
        if state.pending.len() >= MAX_PENDING
            || state.used.len() >= MAX_PENDING
            || state.used.contains_key(&request_id)
            || state
                .pending
                .values()
                .any(|item| item.request_id == request_id)
        {
            return Err(STALE);
        }
        let token = uuid::Uuid::new_v4().simple().to_string();
        state.pending.insert(
            token.clone(),
            Ticket {
                target,
                caller,
                source,
                request_id,
                href: href.clone(),
                preference,
                expires_at: now + LIFETIME,
            },
        );
        Ok(Offer {
            token,
            href,
            target,
            warning,
        })
    }

    /// Consume first. Failed admission, cancellation and repeated decisions
    /// can never release the old token to a second caller.
    pub fn take(&self, token: &str, now: Instant) -> Result<Ticket, &'static str> {
        let mut state = self.0.lock().map_err(|_| DENIED)?;
        state.expire(now);
        let ticket = state.pending.remove(token).ok_or(STALE)?;
        state.used.insert(ticket.request_id.clone(), None);
        Ok(ticket)
    }

    /// A failed or cancelled attempt permits an explicit retry with the same
    /// gesture ID. The original bearer was already consumed.
    pub fn finish(&self, id: &str, accepted: bool, now: Instant) {
        if let Ok(mut state) = self.0.lock() {
            if accepted {
                state.used.insert(id.to_owned(), Some(now + REPLAY));
            } else {
                state.used.remove(id);
            }
        }
    }
}

#[cfg(test)]
mod tests;
