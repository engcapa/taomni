//! Independent P3 feature toggles (TASK-24a/b/c, AC-16 / §14.4).
//!
//! All three P3 entry points (SSH remote execution environment, Bots/IM dispatch, and External MCP)
//! default strictly to OFF (`false`), are toggled independently by Desktop Human only, and persist
//! in SQLite `settings` under `p3_feature_switches`.

use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, PrincipalRole};
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const P3_SETTINGS_KEY: &str = "p3_feature_switches";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct P3FeatureSwitches {
    #[serde(default)]
    pub ssh_env_enabled: bool,
    #[serde(default)]
    pub im_bot_enabled: bool,
    #[serde(default)]
    pub external_mcp_enabled: bool,
}

pub(crate) fn require_desktop_human(
    principal: &AuthenticatedPrincipal,
) -> Result<(), OrchestrationError> {
    if principal.role == PrincipalRole::Human && principal.channel.starts_with("desktop:") {
        Ok(())
    } else {
        Err(OrchestrationError::new(
            ErrorCode::HumanRequired,
            false,
            "orch.error.desktopHumanRequired",
        ))
    }
}

impl OrchestrationStore {
    pub fn load_p3_switches(&self) -> P3FeatureSwitches {
        self.conn
            .query_row(
                "SELECT value_json FROM settings WHERE key = ?1",
                [P3_SETTINGS_KEY],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<P3FeatureSwitches>(&raw).ok())
            .unwrap_or_default()
    }

    pub fn update_p3_switches(
        &mut self,
        principal: &AuthenticatedPrincipal,
        ssh_env_enabled: Option<bool>,
        im_bot_enabled: Option<bool>,
        external_mcp_enabled: Option<bool>,
        now: i64,
    ) -> Result<(P3FeatureSwitches, u64), OrchestrationError> {
        require_desktop_human(principal)?;
        let prev = self.load_p3_switches();
        let next = P3FeatureSwitches {
            ssh_env_enabled: ssh_env_enabled.unwrap_or(prev.ssh_env_enabled),
            im_bot_enabled: im_bot_enabled.unwrap_or(prev.im_bot_enabled),
            external_mcp_enabled: external_mcp_enabled.unwrap_or(prev.external_mcp_enabled),
        };
        let encoded = serde_json::to_string(&next).unwrap_or_else(|_| "{}".into());
        self.conn
            .execute(
                "INSERT INTO settings (key, value_json, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
                params![P3_SETTINGS_KEY, encoded, now],
            )
            .map_err(|e| store_err("persist p3 switches", e))?;

        // Disabling SSH immediately marks live remote executions unverifiable so they cannot silently continue.
        if prev.ssh_env_enabled && !next.ssh_env_enabled {
            let _ = self.conn.execute(
                "UPDATE p3_ssh_executions SET state = 'disabled_frozen', liveness = 'unverifiable', updated_at_ms = ?1
                 WHERE state = 'running'",
                [now],
            );
        }

        let seq = self
            .append_event(
                None,
                P3_SETTINGS_KEY,
                1,
                "p3.switches_updated",
                &json!({
                    "actor": principal.subject,
                    "sshEnvEnabled": next.ssh_env_enabled,
                    "imBotEnabled": next.im_bot_enabled,
                    "externalMcpEnabled": next.external_mcp_enabled
                }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((next, seq))
    }
}
