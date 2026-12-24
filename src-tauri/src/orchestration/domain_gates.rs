//! Domain qualification gates: DB read-only session checks, Core plugin command allowlist, IM/MCP/SSH guards (§6.4, §10 / TASK-16, 17, 22, 23, 24).

use super::contract::{ErrorCode, OrchestrationError, PrincipalRole};
use super::policy::CapabilityLevel;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseQualification {
    pub engine: String,
    pub version: String,
    pub read_only_account_verified: bool,
    pub server_side_ro_enforced: bool,
    pub cancel_supported: bool,
    pub freeform_query_allowed: bool,
}

impl DatabaseQualification {
    /// Only allow freeform read-only queries when server-side read-only enforcement is proven (AC-11).
    pub fn evaluate(
        engine: impl Into<String>,
        version: impl Into<String>,
        read_only_account_verified: bool,
        server_side_ro_enforced: bool,
        cancel_supported: bool,
    ) -> Self {
        let freeform_query_allowed =
            read_only_account_verified && server_side_ro_enforced && cancel_supported;
        Self {
            engine: engine.into(),
            version: version.into(),
            read_only_account_verified,
            server_side_ro_enforced,
            cancel_supported,
            freeform_query_allowed,
        }
    }
}

/// Core-owned signed plugin command permission mapping (DEC-06 / AC-15 / TASK-23).
/// Never alters shared module.schema.json; enforces minimum permission floor and hides disabled plugins.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PluginCommandMapping {
    pub plugin_slug: String,
    pub min_plugin_version: String,
    pub command: String,
    pub required_permission: String,
    pub requires_native_host: bool,
}

#[derive(Debug, Default)]
pub struct CorePluginCommandRegistry {
    enabled_plugins: BTreeSet<String>,
    mappings: HashMap<(String, String), PluginCommandMapping>,
}

impl CorePluginCommandRegistry {
    pub fn set_plugin_enabled(&mut self, slug: &str, enabled: bool) {
        if enabled {
            self.enabled_plugins.insert(slug.to_string());
        } else {
            self.enabled_plugins.remove(slug);
        }
    }

    pub fn register(&mut self, mapping: PluginCommandMapping) {
        self.mappings.insert(
            (mapping.plugin_slug.clone(), mapping.command.clone()),
            mapping,
        );
    }

    pub fn authorize_plugin_command(
        &self,
        plugin_slug: &str,
        command: &str,
        caller_permissions: &BTreeSet<String>,
        has_native_host: bool,
    ) -> Result<&PluginCommandMapping, OrchestrationError> {
        if !self.enabled_plugins.contains(plugin_slug) {
            return Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.pluginDisabled",
            ));
        }
        let Some(entry) = self
            .mappings
            .get(&(plugin_slug.to_string(), command.to_string()))
        else {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.pluginCommandNotAllowlisted",
            ));
        };
        if entry.requires_native_host && !has_native_host {
            return Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.frontendPluginNoHost",
            ));
        }
        if !caller_permissions.contains(&entry.required_permission) {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.pluginPermissionFloorDenied",
            ));
        }
        Ok(entry)
    }
}

/// External channel (IM bot / external MCP) admission check (AC-16 / TASK-24).
pub fn check_external_channel_action(
    role: PrincipalRole,
    sender_allowlisted: bool,
    token_expired: bool,
    person_only: bool,
    is_internal_control: bool,
) -> Result<(), OrchestrationError> {
    if token_expired {
        return Err(OrchestrationError::new(
            ErrorCode::Expired,
            false,
            "orch.error.externalTokenExpired",
        ));
    }
    if !sender_allowlisted {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.externalSenderNotAllowlisted",
        ));
    }
    if person_only && role != PrincipalRole::Human {
        return Err(OrchestrationError::new(
            ErrorCode::HumanRequired,
            false,
            "orch.error.humanRequired",
        ));
    }
    if is_internal_control && matches!(role, PrincipalRole::ImBot | PrincipalRole::ExternalMcp) {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.externalCannotControlInternal",
        ));
    }
    Ok(())
}

/// Remote SSH environment status when disconnected (AC-16 / TASK-24a).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteEnvStatus {
    Connected,
    Unverifiable,
}

pub fn remote_env_capability(status: RemoteEnvStatus) -> CapabilityLevel {
    match status {
        RemoteEnvStatus::Connected => CapabilityLevel::Supported,
        RemoteEnvStatus::Unverifiable => CapabilityLevel::Unverified,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_qualification_disables_freeform_without_server_ro_proof() {
        let q = DatabaseQualification::evaluate("postgres", "16.4", true, false, true);
        assert!(!q.freeform_query_allowed);
        let q_ok = DatabaseQualification::evaluate("postgres", "16.4", true, true, true);
        assert!(q_ok.freeform_query_allowed);
    }

    #[test]
    fn plugin_mapping_blocks_disabled_frontend_only_and_missing_permission() {
        let mut reg = CorePluginCommandRegistry::default();
        reg.register(PluginCommandMapping {
            plugin_slug: "mail".into(),
            min_plugin_version: "0.2.0".into(),
            command: "mail.search".into(),
            required_permission: "mail:read".into(),
            requires_native_host: true,
        });
        let perms: BTreeSet<String> = ["mail:read".into()].into_iter().collect();
        // Disabled plugin -> ToolUnavailable.
        assert_eq!(
            reg.authorize_plugin_command("mail", "mail.search", &perms, true)
                .unwrap_err()
                .code,
            ErrorCode::ToolUnavailable
        );
        reg.set_plugin_enabled("mail", true);
        // Frontend-only without native host -> ToolUnavailable.
        assert_eq!(
            reg.authorize_plugin_command("mail", "mail.search", &perms, false)
                .unwrap_err()
                .code,
            ErrorCode::ToolUnavailable
        );
        // Missing permission -> ScopeDenied.
        assert_eq!(
            reg.authorize_plugin_command("mail", "mail.search", &BTreeSet::new(), true)
                .unwrap_err()
                .code,
            ErrorCode::ScopeDenied
        );
        assert!(
            reg.authorize_plugin_command("mail", "mail.search", &perms, true)
                .is_ok()
        );
    }

    #[test]
    fn external_channel_rejects_unlisted_expired_person_only_and_internal_control() {
        assert_eq!(
            check_external_channel_action(PrincipalRole::ImBot, false, false, false, false)
                .unwrap_err()
                .code,
            ErrorCode::Unauthorized
        );
        assert_eq!(
            check_external_channel_action(PrincipalRole::ExternalMcp, true, true, false, false)
                .unwrap_err()
                .code,
            ErrorCode::Expired
        );
        assert_eq!(
            check_external_channel_action(PrincipalRole::ImBot, true, false, true, false)
                .unwrap_err()
                .code,
            ErrorCode::HumanRequired
        );
        assert_eq!(
            check_external_channel_action(PrincipalRole::ExternalMcp, true, false, false, true)
                .unwrap_err()
                .code,
            ErrorCode::ScopeDenied
        );
        assert_eq!(
            remote_env_capability(RemoteEnvStatus::Unverifiable),
            CapabilityLevel::Unverified
        );
    }
}
