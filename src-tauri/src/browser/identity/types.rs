//! Shared browser identity, access and capability wire contracts (DEC-01).
//!
//! All fields serialize as camelCase on the wire; the frontend mirrors these
//! types in `src/lib/ipc/browserIdentity.ts`. New optional fields are skipped
//! when absent so older clients that only parse the existing operation fields
//! keep working.

use super::super::model::BrowserSnapshot;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const IDENTITY_SCHEMA: u32 = 1;
pub const MAX_IDENTITY_NAME_CHARS: usize = 64;
pub const MAX_REQUEST_ID_LEN: usize = 128;

/// Environment class owned by Core. `Regular` always carries a stable
/// `identityId`; `Private` and `Remote` have their own context ids.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum BrowserContextKind {
    Regular,
    Private,
    Remote,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserContext {
    pub kind: BrowserContextKind,
    pub context_id: String,
    pub generation: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_id: Option<String>,
}

impl BrowserContext {
    pub fn regular(identity_id: impl Into<String>, generation: impl Into<String>) -> Self {
        let identity_id = identity_id.into();
        Self {
            kind: BrowserContextKind::Regular,
            context_id: format!("regular-{identity_id}"),
            generation: generation.into(),
            identity_id: Some(identity_id),
        }
    }

    #[allow(dead_code)] // Reserved for private-context handling in a later phase.
    pub fn private(generation: impl Into<String>) -> Self {
        Self {
            kind: BrowserContextKind::Private,
            context_id: super::new_id("priv"),
            generation: generation.into(),
            identity_id: None,
        }
    }

    #[allow(dead_code)] // Reserved for remote-context handling in a later phase.
    pub fn remote(generation: impl Into<String>) -> Self {
        Self {
            kind: BrowserContextKind::Remote,
            context_id: super::new_id("remote"),
            generation: generation.into(),
            identity_id: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum IdentityState {
    Active,
    Disabled,
}

/// Public summary only. Never includes site data, logins, download paths or
/// proxy credentials.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IdentitySummary {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub state: IdentityState,
    pub is_default: bool,
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IdentityDirectorySnapshot {
    #[serde(default)]
    pub startup: taomni_browser_routing::startup::StartupMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cleanup_pending: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<super::routes::RouteRule>,
    pub identities: Vec<IdentitySummary>,
    pub default_id: String,
    pub revision: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct IdentityCopySelection {
    pub search: bool,
    pub proxy: bool,
    pub bookmarks: bool,
    pub downloads: bool,
    pub html: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum IdentityAction {
    SetStartup {
        mode: taomni_browser_routing::startup::StartupMode,
    },
    CreateFromCurrent {
        name: String,
        copy: IdentityCopySelection,
    },
    PutRule {
        #[serde(default)]
        rule_id: Option<String>,
        selector: super::routes::RouteSelector,
        identity_id: String,
    },
    RemoveRule {
        rule_id: String,
    },
    Create {
        name: String,
        #[serde(default)]
        avatar_ref: Option<String>,
        #[serde(default)]
        color: Option<String>,
    },
    Edit {
        identity_id: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        avatar_ref: Option<String>,
        #[serde(default)]
        color: Option<String>,
    },
    SetDefault {
        identity_id: String,
    },
    Disable {
        identity_id: String,
    },
    Enable {
        identity_id: String,
    },
    Delete {
        identity_id: String,
        #[serde(default)]
        replacement_default_id: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IdentityApplyResult {
    pub accepted: bool,
    pub conflict: bool,
    pub request_id: String,
    pub directory: IdentityDirectorySnapshot,
}

/// Binds the existing mount/lease/epoch to one window, context, group and
/// profile generation. Replacing the binding (e.g. an identity switch in the
/// same window) rotates the lease so requests from the old binding are stale.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserBinding {
    pub mount_id: String,
    pub lease_id: String,
    pub epoch: u64,
    pub window_label: String,
    pub group_id: String,
    pub generation: String,
    pub context: BrowserContext,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct IdentityActivateResult {
    pub request_id: String,
    pub binding: BrowserBinding,
    pub snapshot: BrowserSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct IdentityChangeEvent {
    pub revision: u64,
}

// ── Permissions and access decisions ─────────────────────────────────────

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum AccessSubjectKind {
    Site,
    Plugin,
}

/// A permission subject. `id` is the normalized site origin for `site` or the
/// Core-registered module identity for `plugin`. The two kinds are distinct
/// and never converted into one another.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct AccessSubject {
    pub kind: AccessSubjectKind,
    pub id: String,
}

impl AccessSubject {
    #[allow(dead_code)] // Used by permission flows in a later phase.
    pub fn site(origin: impl Into<String>) -> Self {
        Self {
            kind: AccessSubjectKind::Site,
            id: origin.into(),
        }
    }

    #[allow(dead_code)] // Used by plugin permission flows in a later phase.
    pub fn plugin(module_id: impl Into<String>) -> Self {
        Self {
            kind: AccessSubjectKind::Plugin,
            id: module_id.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DecisionScope {
    Once,
    Session,
    Persistent,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DecisionChoice {
    Allow,
    Deny,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AccessDecisionValue {
    Allow,
    Deny,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AccessDecision {
    pub request_id: String,
    pub window: String,
    pub subject: AccessSubject,
    pub capability: String,
    pub identity_ids: Vec<String>,
    pub scope: DecisionScope,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
    pub decision: AccessDecisionValue,
}

/// A pending decision issued by Core. Only Core-created entries can be
/// resolved; resolution binds the original window, subject, capability,
/// identity set and expiry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PendingDecision {
    pub request_id: String,
    pub window: String,
    pub subject: AccessSubject,
    pub capability: String,
    pub identity_ids: Vec<String>,
    pub expires_at: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DecisionResolveStatus {
    Resolved,
    Discarded,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DecisionResolveResult {
    pub request_id: String,
    pub status: DecisionResolveStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<AccessDecision>,
    /// Translatable reason detail id when a pending decision was discarded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Suggested recovery entry when a pending decision was discarded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_entry: Option<String>,
}

// ── Capability projection ────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CapabilityStatus {
    Available,
    Limited,
    Unavailable,
    Unknown,
}

/// Extended capability state over the existing `BrowserCaps`/`limitations`.
/// `effective_value` records what actually took effect; unprobed capabilities
/// stay `unknown` instead of reporting success.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityState {
    pub capability: String,
    pub state: CapabilityStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_value: Option<Value>,
    pub requires_rebuild: bool,
}

/// Validate a client request id shared by identity and decision commands.
pub(crate) fn validate_request_id(
    request_id: &str,
) -> Result<String, super::super::model::BrowserError> {
    let trimmed = request_id.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_REQUEST_ID_LEN
        || trimmed.chars().any(char::is_control)
    {
        return Err(super::super::model::BrowserError::new(
            super::super::model::ErrorCode::PolicyDenied,
            false,
        )
        .detail("request-id"));
    }
    Ok(trimmed.to_string())
}
