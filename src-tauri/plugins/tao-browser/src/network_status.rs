//! A route revision belongs to one identity. Editing a bookmark or the
//! machine-wide prompt must not invalidate other identities' live ports.
mod independent;
use crate::{
    Change, Session,
    local_policy::{Risk, fingerprint, stale},
    pages::effective_network,
    profile::Edit,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use taomni_browser_routing::portable::Network;
use taomni_plugin_api::{ErrorCode, RpcError};
use uuid::Uuid;

#[derive(Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Application {
    pub network: Network,
    pub revision: String,
    #[serde(default)]
    pub authenticated: bool,
    #[serde(default)]
    independent: std::collections::BTreeMap<Uuid, independent::Bound>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Query {
    pub app_snapshot: Option<Application>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Review {
    policy_revision: u64,
    route_revision: u64,
    application_revision: String,
    tabs: usize,
    downloads: usize,
}

#[derive(Default)]
pub(super) struct Routes {
    pub app: Option<Application>,
    revisions: HashMap<String, u64>,
    reviews: HashMap<Uuid, Pending>,
}

struct Pending {
    window: Uuid,
    identity: String,
    address: String,
    binding: String,
    policy: u64,
    revision: u64,
    tabs: usize,
    downloads: usize,
    expires: Instant,
}

impl Routes {
    pub fn revision(&self, id: &str) -> u64 {
        self.revisions.get(id).copied().unwrap_or_default()
    }

    pub fn app_revision(&self) -> &str {
        self.app.as_ref().map_or("", |a| &a.revision)
    }

    pub fn route<'a>(&'a self, selected: &'a Network) -> &'a Network {
        effective_network(selected, self.app.as_ref().map(|a| &a.network))
    }

    pub fn binding(&self, selected: &Network) -> String {
        fingerprint(selected, self.route(selected), self.app_revision())
    }

    pub fn advance(&mut self, id: &str) {
        *self.revisions.entry(id.to_string()).or_default() += 1;
        self.reviews.retain(|_, item| item.identity != id);
    }
}

impl Session {
    // Apply even a failed resolution. Retaining the last successful value
    // here would let a broken proxy silently reuse a previous direct engine.
    pub fn observe_application(&mut self, snapshot: Option<Application>) -> Result<(), RpcError> {
        let Some(snapshot) = snapshot else {
            return Ok(());
        };
        if !snapshot.valid() {
            return Err(stale());
        }
        if let Some(old) = self.routes.app.take().filter(|old| old != &snapshot) {
            self.launches.clear();
            for item in &self.settings.profile.identities {
                if old.changed(
                    &snapshot,
                    &self.settings,
                    &item.id,
                    &item.preferences.network,
                ) {
                    self.pages.revoke_identity(&item.id);
                    self.routes.advance(&item.id);
                }
            }
        }
        self.routes.app = Some(snapshot);
        Ok(())
    }

    pub fn network_status(&self) -> Value {
        let mut identities = serde_json::Map::new();
        let capabilities = self.pages.capabilities();
        for item in &self.settings.profile.identities {
            let id = &item.id;
            let selected = &item.preferences.network;
            let network = self.routes.route_for(&self.settings, id, selected);
            let risk = Risk::for_network(network);
            let review = risk.is_some_and(|class| {
                !self.local.accepted(
                    id,
                    class,
                    &self.routes.binding_for(&self.settings, id, selected),
                )
            });
            let issue = self.pages.identity_blocked(id);
            let route = if !item.enabled || risk.is_none() || issue.is_some() {
                "blocked"
            } else {
                self.pages.route(network).unwrap_or("blocked")
            };
            let reason = if !item.enabled {
                Some("identity-disabled")
            } else if issue.is_some() {
                issue
            } else if risk.is_none() {
                Some(if *selected == Network::Application {
                    "application-proxy-unavailable"
                } else if self.settings.bindings.contains_key(id) {
                    "independent-proxy-unavailable"
                } else {
                    "custom-proxy-missing"
                })
            } else if !self.pages.ready() {
                Some("G-CEF-01")
            } else if route == "blocked" {
                Some(
                    capabilities["observation"]["reason"]
                        .as_str()
                        .filter(|&reason| reason != "awaiting-engine-receipts")
                        .unwrap_or("route-unavailable"),
                )
            } else {
                self.pages.last_failure(id)
            };
            let diagnostic = if self.routes.authenticated(&self.settings, id, selected) {
                Some("authenticated-route")
            } else if route == "blocked" {
                Some("route-unavailable")
            } else {
                self.pages.diagnostic_reason(network)
            };
            identities.insert(
                id.clone(),
                json!({
                    "routeRevision":self.routes.revision(id), "effectiveRoute":self.pages.actual_route(id),
                    "resolvedRoute":route,
                    "reviewRequired":review, "tabs":self.pages.count(id),
                    "downloads":self.pages.active_downloads(id), "reason":reason,
                    "independent":self.routes.independent(&self.settings, id),
                    "denials":self.denials.summary(id),
                    "resume":self.recovery.status(id),
                    "transfers":self.pages.downloads.snapshot(id),
                    "actualSandbox":self.pages.sandbox(id), "diagnosticBlocked":diagnostic,
                }),
            );
        }
        json!({
            "policyRevision":self.local.revision(),
            "repairRequired":self.local.repair_required,
            "sandboxPreference":self.local.prompt(),
            "diagnostics":self.pages.diagnostics(self.store.data_path()),
            "retirements": self.pages.retirements(),
            "diagnosticAvailable":capabilities["sandboxDiagnostic"]["state"] == "available",
            "applicationRevision":self.routes.app_revision(),
            "applicationRoute":self.routes.app.as_ref().and_then(|a| Risk::for_network(&a.network)),
            "transportPolicy":self.pages.transport(),
            "capabilities":capabilities, "identities":identities,
        })
    }

    pub fn preview_review(
        &mut self,
        id: &str,
        address: &str,
        window: Option<Uuid>,
        selected: &Network,
    ) -> Result<Option<Value>, RpcError> {
        let Some(window) = window.filter(|id| !id.is_nil()) else {
            return Ok(None);
        };
        let Some(risk) = Risk::for_network(self.routes.route_for(&self.settings, id, selected))
        else {
            return Ok(None);
        };
        let binding = self.routes.binding_for(&self.settings, id, selected);
        if self.local.accepted(id, risk, &binding) {
            return Ok(None);
        }
        let now = Instant::now();
        self.routes
            .reviews
            .retain(|_, review| review.window != window && review.expires > now);
        if self.routes.reviews.len() >= 64 {
            return Err(stale());
        }
        let key = Uuid::new_v4();
        let tabs = self.pages.count(id);
        let downloads = self.pages.active_downloads(id);
        self.routes.reviews.insert(
            key,
            Pending {
                window,
                identity: id.into(),
                address: address.into(),
                binding,
                revision: self.revision,
                policy: self.local.revision(),
                tabs,
                downloads,
                expires: now + Duration::from_secs(120),
            },
        );
        Ok(Some(json!({
            "id":key.to_string(), "previous":selected.mode_label(), "next":risk,
            "tabs":tabs, "downloads":downloads,
            "policyRevision":self.local.revision(),
        })))
    }

    pub fn consume_review(
        &mut self,
        id: &str,
        address: &str,
        window: Uuid,
        key: Option<Uuid>,
        selected: &Network,
    ) -> Result<(), RpcError> {
        let binding = self.routes.binding_for(&self.settings, id, selected);
        let risk = Risk::for_network(self.routes.route_for(&self.settings, id, selected))
            .ok_or_else(stale)?;
        if key.is_none() && self.local.accepted(id, risk, &binding) {
            return Ok(());
        }
        let review = key
            .and_then(|key| self.routes.reviews.remove(&key))
            .ok_or_else(stale)?;
        if review.window != window
            || review.identity != id
            || review.address != address
            || review.binding != binding
            || review.revision != self.revision
            || review.policy != self.local.revision()
            || review.expires <= Instant::now()
            || review.tabs != self.pages.count(id)
            || review.downloads != self.pages.active_downloads(id)
        {
            return Err(stale());
        }
        if id != "private" {
            self.store.save(&self.settings, || Ok(()))?;
            self.local.accept(&self.store, id, risk, binding)?;
        }
        Ok(())
    }

    pub fn edit(
        &mut self,
        change: Change,
        check: impl FnOnce() -> Result<(), RpcError>,
    ) -> Result<Value, RpcError> {
        self.current(&change.host_instance, change.revision)?;
        self.observe_application(change.app_snapshot)?;
        let id = &change.identity_id;
        let before = &self
            .settings
            .profile
            .identities
            .iter()
            .find(|i| i.id == *id)
            .ok_or_else(stale)?
            .preferences
            .network;
        if let Edit::DiscardRecovery { id: entry } = change.edit {
            if change.review.is_some() {
                return Err(stale());
            }
            check()?;
            self.recovery.discard(id, entry)?;
            return Ok(self.state());
        }
        if let Edit::ForgetDenial { id: rule } = change.edit {
            if change.review.is_some() {
                return Err(stale());
            }
            self.denials.clear(id, rule, check)?;
            return Ok(self.state());
        }
        if matches!(
            change.edit,
            Edit::StopDiagnostic { .. } | Edit::RetryCleanup
        ) {
            if change.review.is_some() {
                return Err(stale());
            }
            check()?;
            if let Edit::StopDiagnostic { id } = change.edit {
                self.pages.stop_diagnostic(id).map_err(|_| stale())?;
            } else {
                self.pages.cleanup(self.store.data_path()).map_err(|_| {
                    RpcError::new(ErrorCode::InvalidState, "browser-cleanup-pending")
                })?;
            }
            return Ok(self.state());
        }
        if let Edit::SetSandboxPrompt {
            value,
            policy_revision,
        } = change.edit
        {
            if change.review.is_some() {
                return Err(stale());
            }
            self.local
                .set_prompt(&self.store, policy_revision, value, check)?;
            self.launches.clear();
            self.routes.reviews.clear();
            return Ok(self.state());
        }
        let binding = matches!(change.edit, Edit::BindProxy { .. });
        let reviewing_current =
            change.review.is_some() && matches!(change.edit, Edit::Network { .. });
        let removing = matches!(change.edit, Edit::Remove);
        let disabling = matches!(change.edit, Edit::Enable { enabled: false });
        let mut next = self.settings.clone();
        next.edit(id, change.edit)
            .map_err(|reason| RpcError::new(ErrorCode::InvalidParams, reason))?;
        let after = next
            .profile
            .identities
            .iter()
            .find(|i| i.id == *id)
            .map(|i| &i.preferences.network);
        let switching = after.is_some_and(|route| {
            route != before
                || (*route == Network::Reconfigure
                    && self.settings.bindings.get(id) != next.bindings.get(id))
        });
        if binding
            && (!switching
                || change.review.is_none()
                || !matches!(
                    self.routes.route_for(&next, id, &Network::Reconfigure),
                    Network::Manual { .. }
                ))
        {
            return Err(stale());
        }
        let mut accepted = None;
        if let Some(review) = change.review {
            let proposed = after
                .filter(|_| switching || reviewing_current)
                .ok_or_else(stale)?;
            if !switching
                && (!self.pages.ready()
                    || !self
                        .settings
                        .profile
                        .identities
                        .iter()
                        .any(|item| item.id == *id && item.enabled)
                    || Risk::for_network(self.routes.route_for(&next, id, proposed)).is_none_or(
                        |risk| {
                            self.local.accepted(
                                id,
                                risk,
                                &self.routes.binding_for(&next, id, proposed),
                            )
                        },
                    ))
            {
                return Err(stale());
            }
            if review.policy_revision != self.local.revision()
                || review.route_revision != self.routes.revision(id)
                || review.application_revision != self.routes.app_revision()
                || review.tabs != self.pages.count(id)
                || review.downloads != self.pages.active_downloads(id)
                || self.local.repair_required
            {
                return Err(stale());
            }
            if self.pages.ready() {
                accepted = Risk::for_network(self.routes.route_for(&next, id, proposed))
                    .map(|risk| (risk, self.routes.binding_for(&next, id, proposed)));
            }
        } else if switching && self.pages.ready() {
            return Err(RpcError::new(
                ErrorCode::InvalidState,
                "browser-review-required",
            ));
        }
        let retiring = self.settings.bindings.contains_key(id)
            && next.bindings.get(id) != self.settings.bindings.get(id);
        // An interrupted replacement must never resurrect a previously
        // configured credential. Retire its local lease before publishing
        // portable Reconfigure. Do not admit pages on either write failure.
        if removing || retiring {
            self.local.forget(&self.store, id)?;
            if self.settings.bindings.remove(id).is_some() {
                self.pages.revoke_identity(id);
                self.routes.advance(id);
                self.launches.clear();
                self.routes.reviews.clear();
            }
        }
        if self.settings.profile.startup != next.profile.startup {
            self.recovery
                .set_mode(next.profile.startup, || self.store.save(&next, check))?;
        } else {
            self.store.save(&next, check)?;
        }
        if !retiring && (removing || switching || disabling) {
            self.pages.revoke_identity(id);
            self.routes.advance(id);
        }
        if removing {
            self.pages.downloads.forget(id);
        }
        self.settings = next;
        self.revision += 1;
        self.launches.clear();
        self.routes.reviews.clear();
        if binding {
            let key = self.settings.bindings.remove(id).ok_or_else(stale)?;
            self.local.bind(&self.store, id, key)?;
            self.settings.bindings.insert(id.into(), key);
        }
        if removing || disabling {
            self.recovery.forget(id)?;
        }
        if let Some((risk, binding)) = accepted {
            self.local.accept(&self.store, id, risk, binding)?;
        }
        Ok(self.state())
    }
}

trait ModeLabel {
    fn mode_label(&self) -> &'static str;
}
impl ModeLabel for Network {
    fn mode_label(&self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Manual { .. } => "proxy",
            Self::Application => "application",
            Self::Reconfigure => "blocked",
        }
    }
}
