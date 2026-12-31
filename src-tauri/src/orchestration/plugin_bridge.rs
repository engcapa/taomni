//! Core-owned signed plugin command mapping & lifecycle bridge (§5.4, §10.3 / AC-15, AC-17 / TASK-23).
//!
//! Bridges `CorePluginCommandRegistry` directly to `crate::plugin::PluginRegistry` without altering
//! `module.schema.json`:
//! - Verifies installed & `LifecycleState::Enabled` state and minimum plugin version
//! - Enforces real permission floors (`network.egress`, `vault.fixed-key`, `desktop.input`, etc.)
//!   — empty `manifest.permissions` NEVER infers safety!
//! - Rejects frontend-only modules (`entry.host.is_none()`) from host RPC invocations
//! - Revokes open/unconsumed plugin approvals and drains active ops on disable/upgrade while preserving `data/`.

use super::contract::{ErrorCode, OrchestrationError};
use super::domain_gates::{CorePluginCommandRegistry, PluginCommandMapping};
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use crate::plugin::{LifecycleState, PluginRecord, PluginRegistry};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PluginLifecycleDrainReport {
    pub plugin_slug: String,
    pub expired_approvals: usize,
    pub data_preserved: bool,
}

fn semver_at_least(current: &str, minimum: &str) -> bool {
    fn stable(s: &str) -> Option<(u64, u64, u64)> {
        let (core, build) = s.split_once('+').map_or((s, None), |(a, b)| (a, Some(b)));
        if build.is_some_and(|v| {
            v.split('.')
                .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        }) {
            return None;
        }
        let mut parts = core.split('.');
        let mut next = || {
            let part = parts.next()?;
            if part.is_empty()
                || (part.len() > 1 && part.starts_with('0'))
                || !part.bytes().all(|b| b.is_ascii_digit())
            {
                return None;
            }
            part.parse::<u64>().ok()
        };
        let version = (next()?, next()?, next()?);
        if parts.next().is_some() {
            return None;
        }
        Some(version)
    }
    // Permission floor is a stable contract. Pre-release or malformed version
    // strings cannot satisfy it by dropping a suffix.
    stable(current)
        .zip(stable(minimum))
        .is_some_and(|(a, b)| a >= b)
}

/// Production generic Fleet calls can consider only a reviewed binding.
/// A floor here is necessary but insufficient. The typed service checks the
/// exact ID, version, method, operation, manifest and original host again.
pub fn default_core_plugin_registry() -> CorePluginCommandRegistry {
    use crate::plugin::agent_rates;
    let mut reg = CorePluginCommandRegistry::default();
    reg.register(PluginCommandMapping {
        plugin_slug: agent_rates::SLUG.into(),
        min_plugin_version: agent_rates::VERSION.into(),
        command: agent_rates::COMMAND.into(),
        required_permission: agent_rates::PERMISSION.into(),
        requires_native_host: true,
    });
    reg
}

/// Historical synthetic permission tests use fake commands and manifests.
/// None of these aliases are compiled into the production registry.
#[cfg(test)]
fn proposed_permission_fixtures() -> CorePluginCommandRegistry {
    let mut reg = CorePluginCommandRegistry::default();
    for (slug, min_ver, cmd, perm, needs_host) in [
        ("mail", "0.1.0", "mail.search", "network.egress", true),
        ("mail", "0.1.0", "mail.draft", "vault.fixed-key", true),
        (
            "mfa",
            "0.1.0",
            "mfa.authorize_authentication",
            "vault.fixed-key",
            true,
        ),
        (
            "screenshot",
            "0.1.0",
            "capture.screenshot",
            "desktop.input",
            true,
        ),
        (
            "ai-voice-local",
            "0.1.0",
            "voice.transcribe",
            "audio.capture",
            true,
        ),
        (
            "taoffice-excel",
            "0.1.0",
            "viewer.read",
            "document.read",
            false,
        ),
    ] {
        reg.register(PluginCommandMapping {
            plugin_slug: slug.into(),
            min_plugin_version: min_ver.into(),
            command: cmd.into(),
            required_permission: perm.into(),
            requires_native_host: needs_host,
        });
    }
    reg
}

/// Synchronize Core allowlist enabled-set from the real `PluginRegistry` and authorize one command call.
pub fn authorize_installed_plugin_command(
    core_map: &mut CorePluginCommandRegistry,
    installed: &[PluginRecord],
    plugin_slug: &str,
    command: &str,
    caller_permissions: &BTreeSet<String>,
) -> Result<PluginCommandMapping, OrchestrationError> {
    let Some(record) = installed.iter().find(|r| r.manifest.slug == plugin_slug) else {
        core_map.set_plugin_enabled(plugin_slug, false);
        return Err(OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.pluginNotInstalled",
        ));
    };
    if plugin_slug == crate::plugin::agent_rates::SLUG
        && command == crate::plugin::agent_rates::COMMAND
        && (record.reason.is_some()
            || installed
                .iter()
                .filter(|r| r.manifest.slug == plugin_slug)
                .count()
                != 1
            || !crate::plugin::agent_rates::supports(&record.manifest))
    {
        core_map.set_plugin_enabled(plugin_slug, false);
        return Err(OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.pluginRatesUnavailable",
        ));
    }
    let enabled = record.state == LifecycleState::Enabled;
    core_map.set_plugin_enabled(plugin_slug, enabled);
    let has_native_host = record.manifest.entry.host.is_some();

    let mapping = core_map
        .authorize_plugin_command(plugin_slug, command, caller_permissions, has_native_host)?
        .clone();

    if !semver_at_least(&record.manifest.version, &mapping.min_plugin_version) {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.pluginVersionTooOld",
        ));
    }
    // Empty manifest.permissions NEVER infers safety for host-backed commands!
    if mapping.requires_native_host
        && !record
            .manifest
            .permissions
            .contains(&mapping.required_permission)
    {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.pluginManifestMissingPermission",
        ));
    }
    Ok(mapping)
}

/// Project actual installed registry metadata without host paths, reasons,
/// command payloads, keys, or a claim that a host RPC is bound to Fleet.
pub(super) fn project_plugin_inventory(
    records: &[PluginRecord],
) -> Result<serde_json::Value, OrchestrationError> {
    if records.len() > 128 {
        return Err(OrchestrationError::new(
            ErrorCode::OutputBlocked,
            false,
            "orch.error.outputTooLarge",
        ));
    }
    let plugins = records
        .iter()
        .map(|record| {
            json!({
                "slug":record.manifest.slug,
                "version":record.manifest.version,
                "state":record.state,
                "hasHost":record.manifest.entry.host.is_some(),
                "fleetInvocationAvailable":false
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({"plugins":plugins}))
}

/// Sync directly from a live `PluginRegistry` instance.
pub fn authorize_from_live_registry(
    core_map: &mut CorePluginCommandRegistry,
    registry: &PluginRegistry,
    plugin_slug: &str,
    command: &str,
    caller_permissions: &BTreeSet<String>,
) -> Result<PluginCommandMapping, OrchestrationError> {
    let installed = registry.list();
    authorize_installed_plugin_command(
        core_map,
        &installed,
        plugin_slug,
        command,
        caller_permissions,
    )
}

/// Disable or upgrade hook: immediately blocks new plugin work, expires open/unconsumed approvals
/// targeting the plugin, and preserves plugin `data/` (§10.3 / AC-15).
pub fn on_plugin_disable_or_upgrade(
    core_map: &mut CorePluginCommandRegistry,
    store: &mut OrchestrationStore,
    plugin_slug: &str,
    now: i64,
) -> Result<PluginLifecycleDrainReport, OrchestrationError> {
    core_map.set_plugin_enabled(plugin_slug, false);
    expire_plugin_approvals(store, plugin_slug, now)
}

pub(super) fn expire_plugin_approvals(
    store: &mut OrchestrationStore,
    plugin_slug: &str,
    now: i64,
) -> Result<PluginLifecycleDrainReport, OrchestrationError> {
    let target_prefix = format!("{plugin_slug}.");
    let expired = store
        .conn
        .execute(
            "UPDATE approvals SET state = 'expired', version = version + 1
             WHERE state IN ('open', 'allowed') AND consumed_at IS NULL
               AND (target_id = ?1 OR substr(target_id,1,length(?2)) = ?2)",
            rusqlite::params![plugin_slug, target_prefix],
        )
        .map_err(|e| store_err("expire plugin approvals", e))?;
    store
        .append_event(
            None,
            plugin_slug,
            1,
            "plugin.revoked",
            &json!({
                "pluginSlug": plugin_slug,
                "expiredApprovals": expired,
                "dataPreserved": true
            }),
            now,
        )
        .map_err(|e| super::scheduler::store_msg_err(&e))?;
    Ok(PluginLifecycleDrainReport {
        plugin_slug: plugin_slug.into(),
        expired_approvals: expired,
        data_preserved: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_permission_floor_rejects_prerelease_and_malformed_versions() {
        assert!(!semver_at_least("0.1.0-rc.1", "0.1.0"));
        assert!(!semver_at_least("0.1.0.9", "0.1.0"));
        assert!(!semver_at_least("00.1.0", "0.1.0"));
        assert!(!semver_at_least("0.1.0+", "0.1.0"));
        assert!(semver_at_least("0.1.0+signed.1", "0.1.0"));
        assert!(semver_at_least("0.2.0", "0.1.0"));
    }
    use crate::orchestration::approval::OperationPlan;
    use crate::orchestration::contract::{CreateRunParams, CreateTaskParams};
    use crate::plugin::{ModuleManifest, PluginEntry, PluginKind, PluginStatus, SnapshotMode};

    fn sample_record(
        slug: &str,
        version: &str,
        state: LifecycleState,
        host: Option<&str>,
        perms: &[&str],
    ) -> PluginRecord {
        let manifest = ModuleManifest {
            id: format!("com.taomni.{slug}"),
            slug: slug.into(),
            name: slug.into(),
            description: String::new(),
            version: version.into(),
            core_api_version: "1".into(),
            min_core_version: None,
            kind: PluginKind::Collaboration,
            document: None,
            status: PluginStatus::Stable,
            removal_candidate: false,
            platforms: ["linux-x86_64".into()].into_iter().collect(),
            entry: PluginEntry {
                host: host.map(ToOwned::to_owned),
                frontend: Some("dist/index.js".into()),
                protocol: 1,
            },
            tabs: vec![],
            commands: BTreeSet::new(),
            permissions: perms.iter().map(|s| s.to_string()).collect(),
            data_dir: "data".into(),
            data_schema_version: 1,
            backup_paths: vec![],
            legacy_tables: vec![],
            vault_fixed_keys: vec![],
            snapshot: SnapshotMode::File,
        };
        serde_json::from_value(json!({
            "manifest": manifest,
            "state": state,
            "reason": null,
            "dataRetained": true,
            "previousVersion": null
        }))
        .unwrap()
    }

    #[test]
    fn inventory_projection_never_exposes_host_paths_or_claims_rpc() {
        let mut installed = sample_record(
            "mail",
            "0.1.0",
            LifecycleState::Enabled,
            Some("host/private-path"),
            &["network.egress"],
        );
        installed.reason = Some("internal private reason".into());
        let value = project_plugin_inventory(&[installed]).unwrap();
        assert_eq!(value["plugins"][0]["slug"], "mail");
        assert_eq!(value["plugins"][0]["hasHost"], true);
        assert_eq!(value["plugins"][0]["fleetInvocationAvailable"], false);
        assert!(!value.to_string().contains("private-path"));
        assert!(!value.to_string().contains("internal private reason"));
    }

    #[test]
    fn plugin_bridge_enforces_permission_floor_rejects_frontend_host_calls_and_drains_on_disable() {
        let mut map = proposed_permission_fixtures();
        let caller: BTreeSet<String> = ["network.egress".into(), "document.read".into()]
            .into_iter()
            .collect();

        // Empty manifest.permissions NEVER infers safety!
        let mail_empty_perms = vec![sample_record(
            "mail",
            "0.2.0",
            LifecycleState::Enabled,
            Some("taomni-mail-host"),
            &[],
        )];
        assert_eq!(
            authorize_installed_plugin_command(
                &mut map,
                &mail_empty_perms,
                "mail",
                "mail.search",
                &caller
            )
            .unwrap_err()
            .code,
            ErrorCode::ScopeDenied
        );

        // Frontend-only module cannot invoke host command, CAN use Core viewer.read.
        let frontend_only = vec![
            sample_record(
                "mail",
                "0.2.0",
                LifecycleState::Enabled,
                None,
                &["network.egress"],
            ),
            sample_record(
                "taoffice-excel",
                "0.2.0",
                LifecycleState::Enabled,
                None,
                &[],
            ),
        ];
        assert_eq!(
            authorize_installed_plugin_command(
                &mut map,
                &frontend_only,
                "mail",
                "mail.search",
                &caller
            )
            .unwrap_err()
            .code,
            ErrorCode::ToolUnavailable
        );
        assert!(
            authorize_installed_plugin_command(
                &mut map,
                &frontend_only,
                "taoffice-excel",
                "viewer.read",
                &caller
            )
            .is_ok()
        );

        // Valid enabled host plugin succeeds, then disable revokes open approvals & blocks future calls.
        let mail_ok = vec![sample_record(
            "mail",
            "0.2.0",
            LifecycleState::Enabled,
            Some("taomni-mail-host"),
            &["network.egress"],
        )];
        assert!(
            authorize_installed_plugin_command(&mut map, &mail_ok, "mail", "mail.search", &caller)
                .is_ok()
        );

        let mut store = OrchestrationStore::open_in_memory("gen-plg").unwrap();
        let (rid, _) = store
            .create_run(
                "human",
                &CreateRunParams {
                    project_id: "p".into(),
                    base_ref: "main".into(),
                    objective: "o".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                1_000,
            )
            .unwrap();
        let (tid, _, _) = store
            .create_task(
                &CreateTaskParams {
                    run_id: rid.clone(),
                    title: "t".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec![],
                    branch: None,
                },
                1_010,
            )
            .unwrap();
        let disp = store.claim_next(1_020).unwrap().unwrap();
        store
            .mark_dispatch_active(&disp.dispatch_id, 1_025)
            .unwrap();
        store
            .create_approval(
                &OperationPlan {
                    run_id: rid.clone(),
                    task_id: tid.clone(),
                    dispatch_id: disp.dispatch_id.clone(),
                    target_id: "mail.search".into(),
                    command: "mail.search".into(),
                    canonical_args: json!({}),
                    person_only: false,
                    owner_label: "main".into(),
                    preview: json!({"target":"mail.search","branch":"main","summary":"search"}),
                    expires_at_ms: Some(9_000),
                },
                1_030,
            )
            .unwrap();
        let drain = on_plugin_disable_or_upgrade(&mut map, &mut store, "mail", 1_040).unwrap();
        assert_eq!(drain.expired_approvals, 1);
        assert!(drain.data_preserved);
        let mut receipts = Vec::new();
        for target in ["meter_v2.call", "meterav2.call"] {
            let (id, _, _) = store
                .create_approval(
                    &OperationPlan {
                        run_id: rid.clone(),
                        task_id: tid.clone(),
                        dispatch_id: disp.dispatch_id.clone(),
                        target_id: target.into(),
                        command: target.into(),
                        canonical_args: json!({}),
                        person_only: false,
                        owner_label: "main".into(),
                        preview: json!({"target":target}),
                        expires_at_ms: Some(9_000),
                    },
                    1_050,
                )
                .unwrap();
            receipts.push(id);
        }
        let isolated = expire_plugin_approvals(&mut store, "meter_v2", 1_060).unwrap();
        assert_eq!(isolated.expired_approvals, 1);
        let state = |id: &str| {
            store
                .conn
                .query_row("SELECT state FROM approvals WHERE id=?1", [id], |r| {
                    r.get::<_, String>(0)
                })
                .unwrap()
        };
        assert_eq!(state(&receipts[0]), "expired");
        assert_eq!(state(&receipts[1]), "open");
    }
}
