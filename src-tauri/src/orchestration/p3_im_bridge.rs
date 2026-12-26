//! P3 TASK-24b: Bots / IM Dispatch & Ordinary Approval Bridge (AC-16 / V-16 / §14.4).
//!
//! Security & identity-isolation invariants:
//! - Independent toggle `im_bot_enabled` (default OFF).
//! - Completely separate whitelists:
//!   - `allowed_channels` + `allowed_senders` + `allowed_templates` -> who can ask/dispatch.
//!   - `approval_senders` -> who can decide ORDINARY approvals (`person_only` ALWAYS hard-denied
//!     with `ErrorCode::HumanRequired` by Core `approval.rs`!).
//! - Default `forward_body_and_attachments = false` (strips raw bodies and attachments unless explicitly opted in).
//! - Persistent deduplication in `p3_im_deliveries` keyed by `(platform, channel_id, message_id)`.
//! - Immediate revocation when sender/channel removed or switch turned OFF.
//! - Zero outbound external messages sent by this core bridge.

use super::contract::{
    AuthenticatedPrincipal, CreateRunParams, ErrorCode, OrchestrationError, PrincipalRole,
};
use super::p3_settings::require_desktop_human;
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImPolicyInput {
    pub id: String,
    pub platform: String,
    pub allowed_channels: Vec<String>,
    pub allowed_senders: Vec<String>,
    pub approval_senders: Vec<String>,
    pub allowed_templates: Vec<String>,
    #[serde(default)]
    pub template_repos: HashMap<String, String>,
    #[serde(default)]
    pub forward_body_and_attachments: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImInboundMessage {
    pub platform: String,
    pub channel_id: String,
    pub message_id: String,
    pub sender_id: String,
    pub action_kind: String, // "dispatch" | "approve"
    #[serde(default)]
    pub template_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub base_ref: Option<String>,
    #[serde(default)]
    pub lead_agent: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub raw_body: Option<String>,
    #[serde(default)]
    pub attachments: Vec<String>,
    // Approval fields when action_kind == "approve"
    #[serde(default)]
    pub approval_id: Option<String>,
    #[serde(default)]
    pub expected_revision: Option<i64>,
    #[serde(default)]
    pub expected_owner_label: Option<String>,
    #[serde(default)]
    pub preview_hash: Option<String>,
    #[serde(default)]
    pub decision: Option<String>,
}

struct StoredImPolicy {
    allowed_channels: HashSet<String>,
    allowed_senders: HashSet<String>,
    approval_senders: HashSet<String>,
    allowed_templates: HashSet<String>,
    template_repos: HashMap<String, String>,
    forward_body_and_attachments: bool,
    enabled: bool,
}

impl OrchestrationStore {
    pub fn upsert_im_policy(
        &mut self,
        principal: &AuthenticatedPrincipal,
        policy: &ImPolicyInput,
        now: i64,
    ) -> Result<(Value, u64), OrchestrationError> {
        require_desktop_human(principal)?;
        if policy.id.trim().is_empty() || policy.platform.trim().is_empty() {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidImPolicy",
            ));
        }
        let platform = policy.platform.trim().to_ascii_lowercase();
        let ch_json =
            serde_json::to_string(&policy.allowed_channels).unwrap_or_else(|_| "[]".into());
        let snd_json =
            serde_json::to_string(&policy.allowed_senders).unwrap_or_else(|_| "[]".into());
        let appr_json =
            serde_json::to_string(&policy.approval_senders).unwrap_or_else(|_| "[]".into());
        let tpl_json =
            serde_json::to_string(&policy.allowed_templates).unwrap_or_else(|_| "[]".into());
        let repos_json =
            serde_json::to_string(&policy.template_repos).unwrap_or_else(|_| "{}".into());
        self.conn
            .execute(
                "INSERT INTO p3_im_policies
                 (id, platform, allowed_channels_json, allowed_senders_json, approval_senders_json,
                  allowed_templates_json, template_repos_json, forward_body_and_attachments, enabled, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(id) DO UPDATE SET
                   platform = excluded.platform,
                   allowed_channels_json = excluded.allowed_channels_json,
                   allowed_senders_json = excluded.allowed_senders_json,
                   approval_senders_json = excluded.approval_senders_json,
                   allowed_templates_json = excluded.allowed_templates_json,
                   template_repos_json = excluded.template_repos_json,
                   forward_body_and_attachments = excluded.forward_body_and_attachments,
                   enabled = excluded.enabled,
                   updated_at_ms = excluded.updated_at_ms",
                params![
                    policy.id.trim(),
                    platform,
                    ch_json,
                    snd_json,
                    appr_json,
                    tpl_json,
                    repos_json,
                    i64::from(policy.forward_body_and_attachments),
                    i64::from(policy.enabled),
                    now
                ],
            )
            .map_err(|e| store_err("upsert p3 im policy", e))?;

        let seq = self
            .append_event(
                None,
                policy.id.trim(),
                1,
                "p3.im.policy_updated",
                &json!({
                    "id": policy.id.trim(),
                    "platform": platform,
                    "enabled": policy.enabled,
                    "forwardBodyAndAttachments": policy.forward_body_and_attachments,
                    "actor": principal.subject
                }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;

        Ok((
            json!({
                "id": policy.id.trim(),
                "platform": platform,
                "enabled": policy.enabled,
                "forwardBodyAndAttachments": policy.forward_body_and_attachments
            }),
            seq,
        ))
    }

    pub fn list_im_policies(&self) -> Result<Value, OrchestrationError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, platform, allowed_channels_json, allowed_senders_json, approval_senders_json,
                        allowed_templates_json, forward_body_and_attachments, enabled, updated_at_ms, template_repos_json
                 FROM p3_im_policies ORDER BY updated_at_ms DESC",
            )
            .map_err(|e| store_err("list p3 im policies", e))?;
        let rows: Vec<Value> = stmt
            .query_map([], |r| {
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "platform": r.get::<_, String>(1)?,
                    "allowedChannels": serde_json::from_str::<Value>(&r.get::<_, String>(2)?).unwrap_or(json!([])),
                    "allowedSenders": serde_json::from_str::<Value>(&r.get::<_, String>(3)?).unwrap_or(json!([])),
                    "approvalSenders": serde_json::from_str::<Value>(&r.get::<_, String>(4)?).unwrap_or(json!([])),
                    "allowedTemplates": serde_json::from_str::<Value>(&r.get::<_, String>(5)?).unwrap_or(json!([])),
                    "forwardBodyAndAttachments": r.get::<_, i64>(6)? != 0,
                    "enabled": r.get::<_, i64>(7)? != 0,
                    "updatedAtMs": r.get::<_, i64>(8)?,
                    "templateRepos": serde_json::from_str::<Value>(&r.get::<_, String>(9)?).unwrap_or(json!({}))
                }))
            })
            .map_err(|e| store_err("map p3 im policies", e))?
            .filter_map(Result::ok)
            .collect();
        Ok(json!({ "policies": rows }))
    }

    fn load_im_policy_for_platform(
        &self,
        platform: &str,
    ) -> Result<Option<StoredImPolicy>, OrchestrationError> {
        let row: Option<(String, String, String, String, String, i64, i64)> = self
            .conn
            .query_row(
                "SELECT allowed_channels_json, allowed_senders_json, approval_senders_json,
                        allowed_templates_json, template_repos_json, forward_body_and_attachments, enabled
                 FROM p3_im_policies
                 WHERE platform = ?1
                 ORDER BY updated_at_ms DESC LIMIT 1",
                [platform],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| store_err("load p3 im policy", e))?;
        Ok(
            row.map(|(ch, snd, appr, tpl, repos, fwd, en)| StoredImPolicy {
                allowed_channels: serde_json::from_str::<Vec<String>>(&ch)
                    .unwrap_or_default()
                    .into_iter()
                    .collect(),
                allowed_senders: serde_json::from_str::<Vec<String>>(&snd)
                    .unwrap_or_default()
                    .into_iter()
                    .collect(),
                approval_senders: serde_json::from_str::<Vec<String>>(&appr)
                    .unwrap_or_default()
                    .into_iter()
                    .collect(),
                allowed_templates: serde_json::from_str::<Vec<String>>(&tpl)
                    .unwrap_or_default()
                    .into_iter()
                    .collect(),
                template_repos: serde_json::from_str::<HashMap<String, String>>(&repos)
                    .unwrap_or_default(),
                forward_body_and_attachments: fwd != 0,
                enabled: en != 0,
            }),
        )
    }

    pub(super) fn authorize_im_ingest(
        &self,
        caller: &AuthenticatedPrincipal,
        msg: &ImInboundMessage,
    ) -> Result<(), OrchestrationError> {
        self.authorized_im_policy(caller, msg).map(|_| ())
    }

    fn authorized_im_policy(
        &self,
        host_caller: &AuthenticatedPrincipal,
        msg: &ImInboundMessage,
    ) -> Result<StoredImPolicy, OrchestrationError> {
        require_desktop_human(host_caller)?;
        if !self.load_p3_switches().im_bot_enabled {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.p3ImDisabled",
            ));
        }
        let platform = msg.platform.trim().to_ascii_lowercase();
        let channel_id = msg.channel_id.trim();
        let message_id = msg.message_id.trim();
        let sender_id = msg.sender_id.trim();
        if platform.is_empty()
            || channel_id.is_empty()
            || message_id.is_empty()
            || sender_id.is_empty()
        {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.imIdentityIncomplete",
            ));
        }

        // R4-12: Policy authorization check FIRST (BEFORE dedupe cache!)
        let Some(policy) = self.load_im_policy_for_platform(&platform)? else {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.imSourceUnknown",
            ));
        };
        if !policy.enabled || !policy.allowed_channels.contains(channel_id) {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.imChannelDenied",
            ));
        }
        match msg.action_kind.as_str() {
            "dispatch" => {
                if !policy.allowed_senders.contains(sender_id) {
                    return Err(OrchestrationError::new(
                        ErrorCode::Unauthorized,
                        false,
                        "orch.error.imSenderNotAllowedToDispatch",
                    ));
                }
                let tpl = msg.template_id.as_deref().unwrap_or("").trim();
                if tpl.is_empty() || !policy.allowed_templates.contains(tpl) {
                    return Err(OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.imTemplateDenied",
                    ));
                }
                // R4-12: Require explicit authorized repository binding for template (never fake "im-workspace"!)
                let Some(bound_repo) = policy
                    .template_repos
                    .get(tpl)
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                else {
                    return Err(OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.imTemplateRepoUnbound",
                    ));
                };
                if let Some(req_proj) = msg
                    .project_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    if req_proj != bound_repo {
                        return Err(OrchestrationError::new(
                            ErrorCode::ScopeDenied,
                            false,
                            "orch.error.imTemplateRepoMismatch",
                        ));
                    }
                }
            }
            "approve" => {
                if !policy.approval_senders.contains(sender_id) {
                    return Err(OrchestrationError::new(
                        ErrorCode::Unauthorized,
                        false,
                        "orch.error.imSenderNotAllowedToApprove",
                    ));
                }
            }
            _ => {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.imActionUnsupported",
                ));
            }
        }

        Ok(policy)
    }

    /// Process an inbound IM dispatch or ordinary approval under strict identity isolation & dedupe.
    /// R4-12: ALWAYS verify current policy, channel, sender, and template whitelists BEFORE
    /// consulting `p3_im_deliveries` so a revoked policy/sender NEVER receives cached business data!
    pub fn ingest_im_message(
        &mut self,
        host_caller: &AuthenticatedPrincipal,
        msg: &ImInboundMessage,
        now: i64,
    ) -> Result<(Value, u64), OrchestrationError> {
        let policy = self.authorized_im_policy(host_caller, msg)?;
        let platform = msg.platform.trim().to_ascii_lowercase();
        let channel_id = msg.channel_id.trim();
        let message_id = msg.message_id.trim();
        let sender_id = msg.sender_id.trim();
        // Persistent dedupe across restarts (`PRIMARY KEY (platform, channel_id, message_id)`),
        // consulted ONLY AFTER current policy & sender authorization succeeded!
        let existing: Option<String> = self
            .conn
            .query_row(
                "SELECT result_json FROM p3_im_deliveries
                 WHERE platform = ?1 AND channel_id = ?2 AND message_id = ?3",
                params![platform, channel_id, message_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("check im dedupe", e))?;
        if let Some(cached_raw) = existing {
            let mut cached: Value = serde_json::from_str(&cached_raw).unwrap_or_else(|_| json!({}));
            if let Some(obj) = cached.as_object_mut() {
                obj.insert("duplicate".into(), json!(true));
            }
            let seq = self.watermark_seq().unwrap_or(0);
            return Ok((cached, seq));
        }

        let im_actor = AuthenticatedPrincipal {
            subject: format!("im:{platform}:{sender_id}"),
            role: PrincipalRole::ImBot,
            channel: format!("im:{platform}:{channel_id}"),
            device_id: None,
            run_id: None,
            dispatch_id: None,
            epoch: None,
            audience: "im-bot".into(),
            authenticated_at_ms: now,
        };

        let (receipt, seq) = match msg.action_kind.as_str() {
            "dispatch" => {
                let tpl = msg.template_id.as_deref().unwrap_or("").trim();
                // authorized_im_policy already verified both the binding and requested project.
                let project = policy
                    .template_repos
                    .get(tpl)
                    .map(|s| s.trim())
                    .ok_or_else(|| {
                        OrchestrationError::new(
                            ErrorCode::ScopeDenied,
                            false,
                            "orch.error.imTemplateRepoUnbound",
                        )
                    })?;
                let base_summary = msg
                    .summary
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(tpl);
                // Default OFF: NEVER forward raw body or attachments unless explicitly opted in!
                let body_forwarded = policy.forward_body_and_attachments && msg.raw_body.is_some();
                let attachments_forwarded =
                    policy.forward_body_and_attachments && !msg.attachments.is_empty();
                let objective = if body_forwarded {
                    format!(
                        "[IM:{platform}:{tpl}] {base_summary}\n{}",
                        msg.raw_body.as_deref().unwrap_or("")
                    )
                } else {
                    format!("[IM:{platform}:{tpl}] {base_summary}")
                };
                let base_ref = msg
                    .base_ref
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("main");
                let lead_agent = msg
                    .lead_agent
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Claude Code");
                // Create planOnly preview Run so IM requests cannot bypass human execution approval!
                let (run_id, task_id, seq) = self.create_plan(
                    &im_actor.subject,
                    &CreateRunParams {
                        project_id: project.into(),
                        base_ref: base_ref.into(),
                        objective,
                        lead_agent: lead_agent.into(),
                        policy_ref: None,
                    },
                    now,
                )?;
                (
                    json!({
                        "actionKind": "dispatch",
                        "duplicate": false,
                        "runId": run_id,
                        "taskId": task_id,
                        "planOnly": true,
                        "bodyForwarded": body_forwarded,
                        "attachmentsForwarded": attachments_forwarded,
                        "strippedAttachmentCount": if attachments_forwarded { 0 } else { msg.attachments.len() },
                        "actor": im_actor.subject
                    }),
                    seq,
                )
            }
            "approve" => {
                // Separate whitelist: ordinary approval requires explicit `approval_senders` membership!
                if !policy.approval_senders.contains(sender_id) {
                    return Err(OrchestrationError::new(
                        ErrorCode::Unauthorized,
                        false,
                        "orch.error.imSenderNotAllowedToApprove",
                    ));
                }
                let approval_id = msg.approval_id.as_deref().ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.missingField",
                    )
                })?;
                let expected_revision = msg.expected_revision.ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.missingField",
                    )
                })?;
                let expected_owner_label =
                    msg.expected_owner_label.as_deref().ok_or_else(|| {
                        OrchestrationError::new(
                            ErrorCode::InvalidInput,
                            false,
                            "orch.error.missingField",
                        )
                    })?;
                let preview_hash = msg.preview_hash.as_deref().ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.missingField",
                    )
                })?;
                let decision = msg.decision.as_deref().unwrap_or("deny");
                // Routes through Core `decide_approval` with `PrincipalRole::ImBot`:
                // Core HARD-DENIES `person_only == true` with `ErrorCode::HumanRequired`!
                let (_state, seq) = self.decide_approval(
                    &im_actor,
                    &super::approval::ApprovalDecisionInput {
                        approval_id: approval_id.to_string(),
                        expected_revision,
                        expected_owner_label: expected_owner_label.to_string(),
                        preview_hash: preview_hash.to_string(),
                        decision: decision.to_string(),
                        reason: Some("im_ordinary_approval".into()),
                    },
                    now,
                )?;
                (
                    json!({
                        "actionKind": "approve",
                        "duplicate": false,
                        "approvalId": approval_id,
                        "decision": decision,
                        "actor": im_actor.subject
                    }),
                    seq,
                )
            }
            _ => {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidImAction",
                ));
            }
        };

        let receipt_str = serde_json::to_string(&receipt).unwrap_or_else(|_| "{}".into());
        self.conn
            .execute(
                "INSERT INTO p3_im_deliveries
                 (platform, channel_id, message_id, sender_id, action_kind, result_json, received_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    platform,
                    channel_id,
                    message_id,
                    sender_id,
                    msg.action_kind,
                    receipt_str,
                    now
                ],
            )
            .map_err(|e| store_err("persist im delivery", e))?;
        Ok((receipt, seq))
    }
}
