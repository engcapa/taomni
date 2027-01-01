//! This file belongs to the local SDK writer lease, never the portable backup.
//! A prompt preference is not an engine grant. Only a successful foreground
//! review can add an identity to the current network policy.
use crate::{profile::Settings, store::Store};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use taomni_browser_routing::portable::Network;
use taomni_plugin_api::{ErrorCode, RpcError};

const FILE: &str = "local-policy-v1.json";
const NETWORK_VERSION: u32 = 1;
const MAX_REVISION: u64 = (1 << 53) - 1;

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) enum SandboxPrompt {
    #[default]
    Always,
    AskEachLaunch,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Risk {
    Direct,
    Proxy,
}

impl Risk {
    pub fn for_network(route: &Network) -> Option<Self> {
        match route {
            Network::Direct => Some(Self::Direct),
            Network::Manual { .. } => Some(Self::Proxy),
            _ => None,
        }
    }
}

// The opaque revision changes on application endpoint or credential rotation.
// No username, credential reference or secret is persisted in this file.
pub(super) fn fingerprint(selected: &Network, effective: &Network, app_revision: &str) -> String {
    let revision = if matches!(selected, Network::Application | Network::Reconfigure) {
        app_revision
    } else {
        ""
    };
    let bytes = serde_json::to_vec(&(selected, effective, revision))
        .expect("portable routes serialize without fallible map keys");
    format!("{:x}", Sha256::digest(bytes))
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Acceptance {
    accepted_network_policy_version: u32,
    accepted_risk_classes: BTreeSet<Risk>,
    route_fingerprint: String,
    #[serde(default)]
    profile_generation: uuid::Uuid,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Proxy {
    generation: uuid::Uuid,
    binding: uuid::Uuid,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Policy {
    schema: u8,
    revision: u64,
    sandbox_prompt: SandboxPrompt,
    identities: BTreeMap<String, Acceptance>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    proxies: BTreeMap<String, Proxy>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            schema: 1,
            revision: 0,
            sandbox_prompt: SandboxPrompt::Always,
            identities: BTreeMap::new(),
            proxies: BTreeMap::new(),
        }
    }
}

impl Policy {
    fn valid(&self) -> bool {
        self.schema == 1
            && self.revision < MAX_REVISION
            && self.proxies.len() <= 128
            && self
                .proxies
                .values()
                .map(|v| v.binding)
                .collect::<BTreeSet<_>>()
                .len()
                == self.proxies.len()
            && self.proxies.iter().all(|(id, proxy)| {
                uuid::Uuid::parse_str(id).is_ok_and(|v| !v.is_nil() && v.to_string() == *id)
                    && proxy.binding.get_version_num() == 4
                    && !proxy.generation.is_nil()
            })
            && self.identities.len() <= 128
            && self.identities.iter().all(|(id, item)| {
                uuid::Uuid::parse_str(id).is_ok_and(|v| !v.is_nil() && v.to_string() == *id)
                    && item.accepted_network_policy_version <= NETWORK_VERSION
                    && !item.accepted_risk_classes.is_empty()
                    && item.route_fingerprint.len() == 64
                    && item
                        .route_fingerprint
                        .bytes()
                        .all(|c| c.is_ascii_hexdigit())
            })
    }
}

pub(super) struct Local {
    saved: Policy,
    generation: uuid::Uuid,
    pub repair_required: bool,
}

pub(super) fn stale() -> RpcError {
    RpcError::new(ErrorCode::InvalidState, "browser-stale")
}

impl Local {
    pub fn read(store: &Store, settings: &mut Settings, generation: uuid::Uuid) -> Self {
        let policy = match store.read(FILE) {
            Ok(None) => Some(Policy::default()),
            Ok(Some(data)) => serde_json::from_slice::<Policy>(&data)
                .ok()
                .filter(Policy::valid),
            Err(_) => None,
        };
        let repair_required = policy.is_none();
        let mut saved = policy.unwrap_or_default();
        saved
            .proxies
            .retain(|id, entry| entry.generation == generation && settings.can_bind(id));
        settings.bindings = saved
            .proxies
            .iter()
            .map(|(id, v)| (id.clone(), v.binding))
            .collect();
        saved.identities.retain(|id, entry| {
            // Core rotates this SDK lease before a restore, including a
            // same-device restore of byte-identical preferences.
            entry.profile_generation == generation
                && !generation.is_nil()
                && settings.profile.identities.iter().any(|i| &i.id == id)
        });
        Self {
            generation,
            saved,
            repair_required,
        }
    }

    pub fn revision(&self) -> u64 {
        self.saved.revision
    }

    pub fn prompt(&self) -> SandboxPrompt {
        self.saved.sandbox_prompt
    }

    pub fn accepted(&self, identity: &str, risk: Risk, binding: &str) -> bool {
        self.saved.identities.get(identity).is_some_and(|old| {
            old.accepted_network_policy_version == NETWORK_VERSION
                && old.accepted_risk_classes.contains(&risk)
                && old.route_fingerprint == binding
        })
    }

    fn commit(
        &mut self,
        store: &Store,
        mut next: Policy,
        check: impl FnOnce() -> Result<(), RpcError>,
    ) -> Result<(), RpcError> {
        next.revision = self.revision() + 1;
        if !next.valid() {
            return Err(stale());
        }
        store.write(FILE, &next, check)?;
        self.saved = next;
        self.repair_required = false;
        Ok(())
    }

    pub fn set_prompt(
        &mut self,
        store: &Store,
        revision: u64,
        value: SandboxPrompt,
        check: impl FnOnce() -> Result<(), RpcError>,
    ) -> Result<(), RpcError> {
        if self.revision() != revision || (self.repair_required && value != SandboxPrompt::Always) {
            return Err(stale());
        }
        let mut next = self.saved.clone();
        next.sandbox_prompt = value;
        self.commit(store, next, check)
    }

    pub fn bind(&mut self, store: &Store, id: &str, binding: uuid::Uuid) -> Result<(), RpcError> {
        if self.repair_required || self.generation.is_nil() {
            return Err(stale());
        }
        let mut next = self.saved.clone();
        next.proxies.insert(
            id.into(),
            Proxy {
                generation: self.generation,
                binding,
            },
        );
        self.commit(store, next, || Ok(()))
    }

    pub fn forget(&mut self, store: &Store, id: &str) -> Result<(), RpcError> {
        let mut next = self.saved.clone();
        let unbound = next.proxies.remove(id).is_some();
        if next.identities.remove(id).is_some() || unbound {
            // Removing consent before a profile edit is conservative if that edit fails.
            self.commit(store, next, || Ok(()))?;
        }
        Ok(())
    }

    pub fn accept(
        &mut self,
        store: &Store,
        id: &str,
        risk: Risk,
        binding: String,
    ) -> Result<(), RpcError> {
        if self.repair_required {
            return Err(RpcError::new(
                ErrorCode::InvalidState,
                "browser-policy-repair",
            ));
        }
        let mut next = self.saved.clone();
        let item = next
            .identities
            .entry(id.into())
            .or_insert_with(|| Acceptance {
                accepted_network_policy_version: NETWORK_VERSION,
                accepted_risk_classes: BTreeSet::new(),
                route_fingerprint: String::new(),
                profile_generation: self.generation,
            });
        if item.accepted_network_policy_version != NETWORK_VERSION {
            item.accepted_network_policy_version = NETWORK_VERSION;
            item.accepted_risk_classes.clear();
        }
        item.accepted_risk_classes.insert(risk);
        item.route_fingerprint = binding;
        self.commit(store, next, || Ok(()))
    }
}

#[cfg(test)]
mod tests;
