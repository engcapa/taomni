//! Pure logical identity models shared by platform adapters.
//!
//! Native object addresses are never persistent identities: a bounded
//! address-to-logical-id table keeps recent objects alive through the
//! adapter's retention map, and logical ids are monotonic and never reused.

use std::collections::{HashMap, VecDeque};

pub(crate) const MAX_TRACKED_NAVIGATIONS: usize = 16;
const MAX_AMBIGUOUS_RESPONSES: usize = 8;
const MAX_POLICY_INTENTS: usize = 32;

/// Bound origin of one native intake. `view_id` and `navigation_id` are
/// logical identities, never raw native object addresses. `navigation_id` is
/// `None` only on platforms that expose no per-navigation identifier (Linux);
/// callers still require the exact logical view instance and view epoch.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct ViewOrigin {
    pub view_id: u64,
    pub epoch: u64,
    pub navigation_id: Option<u64>,
    binding: Option<crate::browser::download::origin::NativeDownloadBinding>,
}

impl ViewOrigin {
    pub(crate) fn new(view_id: u64, epoch: u64, navigation_id: Option<u64>) -> Self {
        Self {
            view_id,
            epoch,
            navigation_id,
            binding: None,
        }
    }

    /// A native operation proves a physical view, not a current document.
    pub(crate) fn download(
        binding: crate::browser::download::origin::NativeDownloadBinding,
    ) -> Self {
        Self {
            view_id: binding.view_id(),
            epoch: 0,
            navigation_id: None,
            binding: Some(binding),
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn download_live(&self) -> bool {
        self.binding.as_ref().is_some_and(|held| held.is_live())
    }

    pub(crate) fn matches_download(
        &self,
        binding: Option<crate::browser::download::origin::NativeDownloadBinding>,
    ) -> bool {
        self.binding
            .as_ref()
            .is_some_and(|held| held.is_live() && binding.as_ref() == Some(held))
    }

    pub(crate) fn wrap_download(
        &self,
        event: crate::browser::driver::DriverEvent,
    ) -> crate::browser::driver::DriverEvent {
        crate::browser::driver::DriverEvent::NativeDownload {
            binding: self.binding.clone(),
            event: Box::new(event),
        }
    }

    pub(crate) fn matches(
        &self,
        view_id: Option<u64>,
        live: bool,
        current_epoch: Option<u64>,
        identity: Option<(u64, u64)>,
    ) -> bool {
        if !live || view_id != Some(self.view_id) || current_epoch != Some(self.epoch) {
            return false;
        }
        match self.navigation_id {
            Some(navigation_id) => identity == Some((self.epoch, navigation_id)),
            None => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NavigationRegistrationKind {
    Existing,
    New,
    Retired,
    Saturated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NavigationRegistration {
    pub id: Option<u64>,
    pub kind: NavigationRegistrationKind,
}

#[derive(Debug, Clone)]
struct NavigationBinding {
    address: u64,
    id: u64,
    retired: bool,
}

/// Bounded native-address to monotonic logical navigation id mapping.
///
/// Bindings are never evicted while the view exists: retaining the native
/// object plus its address tombstone prevents a still-alive old WKNavigation
/// from being re-registered under a new logical id. When the bound is reached
/// without a provably safe release, the table enters sticky saturation and
/// rejects new attribution until a controlled physical-view rebuild creates a
/// fresh table. Logical ids are monotonic and never reused.
#[derive(Debug, Default)]
pub(crate) struct NavigationIdTable {
    next_id: u64,
    bindings: VecDeque<NavigationBinding>,
    saturated: bool,
}

impl NavigationIdTable {
    pub(crate) fn register(&mut self, address: u64) -> NavigationRegistration {
        if let Some(binding) = self.bindings.iter().find(|known| known.address == address) {
            return NavigationRegistration {
                id: Some(binding.id),
                kind: if binding.retired {
                    NavigationRegistrationKind::Retired
                } else {
                    NavigationRegistrationKind::Existing
                },
            };
        }
        if self.saturated || self.bindings.len() >= MAX_TRACKED_NAVIGATIONS {
            self.saturated = true;
            return NavigationRegistration {
                id: None,
                kind: NavigationRegistrationKind::Saturated,
            };
        }
        self.next_id = self.next_id.saturating_add(1).max(1);
        let id = self.next_id;
        self.bindings.push_back(NavigationBinding {
            address,
            id,
            retired: false,
        });
        NavigationRegistration {
            id: Some(id),
            kind: NavigationRegistrationKind::New,
        }
    }

    pub(crate) fn resolve(&self, address: u64) -> Option<u64> {
        self.bindings
            .iter()
            .find(|known| known.address == address)
            .map(|known| known.id)
    }

    pub(crate) fn retire(&mut self, id: u64) {
        if let Some(binding) = self.bindings.iter_mut().find(|known| known.id == id) {
            binding.retired = true;
        }
    }

    pub(crate) fn unretire(&mut self, id: u64) {
        if let Some(binding) = self.bindings.iter_mut().find(|known| known.id == id) {
            binding.retired = false;
        }
    }

    pub(crate) fn is_saturated(&self) -> bool {
        self.saturated
    }

    /// Check before issuing a new native load, not after it has started.
    pub(crate) fn can_register_new(&self) -> bool {
        !self.saturated && self.bindings.len() < MAX_TRACKED_NAVIGATIONS
    }

    pub(crate) fn len(&self) -> usize {
        self.bindings.len()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PolicyIntent {
    pub tab_id: String,
    pub origin: ViewOrigin,
    pub request_key: String,
    pub created_at_ms: u64,
}

/// Bounded policy-time intake evidence keyed by a native callback object
/// address. The adapter retains the action/response object while an intent is
/// present so the address cannot be reused underneath the key.
#[derive(Debug, Default)]
pub(crate) struct PolicyIntentTable {
    entries: HashMap<u64, PolicyIntent>,
    order: VecDeque<u64>,
}

impl PolicyIntentTable {
    pub(crate) fn record(&mut self, key: u64, intent: PolicyIntent) -> Vec<u64> {
        let mut evicted = Vec::new();
        if self.entries.contains_key(&key) {
            self.order.retain(|known| *known != key);
        }
        self.entries.insert(key, intent);
        self.order.push_back(key);
        while self.order.len() > MAX_POLICY_INTENTS {
            if let Some(old) = self.order.pop_front() {
                self.entries.remove(&old);
                evicted.push(old);
            }
        }
        evicted
    }

    pub(crate) fn take_valid(
        &mut self,
        key: u64,
        tab_id: &str,
        request_key: &str,
        valid: impl Fn(&ViewOrigin) -> bool,
    ) -> Option<ViewOrigin> {
        self.order.retain(|known| *known != key);
        let intent = self.entries.remove(&key)?;
        (intent.tab_id == tab_id && intent.request_key == request_key && valid(&intent.origin))
            .then_some(intent.origin)
    }

    pub(crate) fn prune(
        &mut self,
        now_ms: u64,
        ttl_ms: u64,
        keep: impl Fn(&PolicyIntent) -> bool,
    ) -> Vec<u64> {
        let mut removed = Vec::new();
        self.entries.retain(|key, intent| {
            let fresh = now_ms.saturating_sub(intent.created_at_ms) <= ttl_ms;
            let keep_it = fresh && keep(intent);
            if !keep_it {
                removed.push(*key);
            }
            keep_it
        });
        self.order.retain(|key| self.entries.contains_key(key));
        removed
    }

    pub(crate) fn forget_tab(&mut self, tab_id: &str) -> Vec<u64> {
        let mut removed = Vec::new();
        self.entries.retain(|key, intent| {
            let keep = intent.tab_id != tab_id;
            if !keep {
                removed.push(*key);
            }
            keep
        });
        self.order.retain(|key| self.entries.contains_key(key));
        removed
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResponseExpectation {
    pub origin: ViewOrigin,
}

/// Tracks admitted main-frame navigations that have not had their response
/// policy decision resolved. A provisional navigation retired before its
/// response policy decision leaves a bounded ambiguity marker: until its
/// terminal failure callback clears that marker, response-policy download
/// intake is rejected rather than attributed to a successor by current-view
/// snapshot or URL equality.
#[derive(Debug, Default)]
pub(crate) struct ResponseExpectationTable {
    pending: VecDeque<ResponseExpectation>,
    ambiguous: VecDeque<u64>,
    /// Sticky saturation: when ambiguity capacity is exhausted, no later
    /// pop_front/TTL may treat an untracked old navigation as resolved.
    saturated: bool,
}

impl ResponseExpectationTable {
    pub(crate) fn expect(&mut self, origin: ViewOrigin) {
        let Some(navigation_id) = origin.navigation_id else {
            return;
        };
        if !self
            .pending
            .iter()
            .any(|entry| entry.origin.navigation_id == Some(navigation_id))
        {
            self.pending.push_back(ResponseExpectation { origin });
        }
    }

    pub(crate) fn retire(&mut self, navigation_id: Option<u64>, committed: bool) {
        let Some(navigation_id) = navigation_id else {
            return;
        };
        if let Some(position) = self
            .pending
            .iter()
            .position(|entry| entry.origin.navigation_id == Some(navigation_id))
        {
            self.pending.remove(position);
            if !committed && !self.ambiguous.contains(&navigation_id) {
                if self.ambiguous.len() < MAX_AMBIGUOUS_RESPONSES {
                    self.ambiguous.push_back(navigation_id);
                } else {
                    self.saturated = true;
                }
            }
        }
    }

    fn sole_active(&self, active_id: Option<u64>) -> Option<&ResponseExpectation> {
        if self.saturated || !self.ambiguous.is_empty() {
            return None;
        }
        let active_id = active_id?;
        if self.pending.len() != 1 {
            return None;
        }
        let entry = self.pending.front()?;
        (entry.origin.navigation_id == Some(active_id)).then_some(entry)
    }

    pub(crate) fn peek_response(&self, active_id: Option<u64>) -> Option<ViewOrigin> {
        self.sole_active(active_id)
            .map(|entry| entry.origin.clone())
    }

    pub(crate) fn take_response(&mut self, active_id: Option<u64>) -> Option<ViewOrigin> {
        if self.sole_active(active_id).is_none() {
            return None;
        }
        self.pending.pop_front().map(|entry| entry.origin)
    }

    /// Terminal failure/commit/finish of a navigation removes its pending
    /// expectation and any retired-provisional ambiguity marker.
    pub(crate) fn finish_navigation(&mut self, navigation_id: u64) {
        self.pending
            .retain(|entry| entry.origin.navigation_id != Some(navigation_id));
        self.ambiguous.retain(|known| *known != navigation_id);
    }

    pub(crate) fn tracked_ids(&self) -> Vec<u64> {
        self.pending
            .iter()
            .filter_map(|entry| entry.origin.navigation_id)
            .chain(self.ambiguous.iter().copied())
            .collect()
    }

    pub(crate) fn is_ambiguous(&self) -> bool {
        self.saturated || !self.ambiguous.is_empty()
    }

    pub(crate) fn is_saturated(&self) -> bool {
        self.saturated
    }

    pub(crate) fn clear(&mut self) {
        self.pending.clear();
        self.ambiguous.clear();
        self.saturated = false;
    }
}
