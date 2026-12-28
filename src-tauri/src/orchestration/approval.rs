//! Approval tickets, single-owner window routing, preview hashing, and CAS consumption (§6.2 / TASK-07b).

use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, PrincipalRole};
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OperationPlan {
    pub run_id: String,
    pub task_id: String,
    pub dispatch_id: String,
    pub target_id: String,
    pub command: String,
    pub canonical_args: Value,
    pub person_only: bool,
    pub owner_label: String,
    pub preview: Value,
    pub expires_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalDecisionInput {
    pub approval_id: String,
    pub expected_revision: i64,
    pub expected_owner_label: String,
    pub preview_hash: String,
    pub decision: String,
    pub reason: Option<String>,
}

pub(crate) fn is_human_approval_principal_ref(p: &str) -> bool {
    p == "desktop-human"
        || p.starts_with("human")
        || p.starts_with("desktop:")
        || p.starts_with("mobile:")
}

fn mark_desktop_only(mut projection: Value, desktop_only: bool) -> Value {
    if desktop_only {
        projection["desktopOnly"] = json!(true);
    }
    projection
}

pub fn compute_preview_hash(plan: &OperationPlan) -> String {
    let material = json!({
        "dispatchId":plan.dispatch_id,"taskId":plan.task_id,"runId":plan.run_id,
        "targetId": plan.target_id,
        "command": plan.command,
        "canonicalArgs": plan.canonical_args,
        "preview": plan.preview,
        "personOnly": plan.person_only,
        "expiresAtMs": plan.expires_at_ms
    });
    let mut hasher = Sha256::new();
    hasher.update(material.to_string().as_bytes());
    hex::encode(hasher.finalize())
}

fn stale_dispatch() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.staleDispatch")
}

impl OrchestrationStore {
    fn verify_attempt(&self, id: &str, now: i64) -> Result<(), OrchestrationError> {
        let binding: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT r.id,d.id FROM approvals a JOIN dispatches d ON d.id=a.dispatch_id
             JOIN tasks t ON t.id=a.task_id AND t.active_dispatch_id=d.id AND t.id=d.task_id
             JOIN runs r ON r.id=t.run_id AND r.id=a.run_id WHERE a.id=?1
             AND d.state='active' AND d.fenced_at IS NULL AND r.state='active'
             AND a.request_binding=CAST(d.epoch AS TEXT)",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| store_err("check approval attempt", e))?;
        let (run, dispatch) = binding.ok_or_else(stale_dispatch)?;
        super::grant_lineage::dispatch_binding(self, &run, &dispatch, self.authorization_now(now))?;
        Ok(())
    }

    pub fn create_approval(
        &mut self,
        plan: &OperationPlan,
        now: i64,
    ) -> Result<(String, String, u64), OrchestrationError> {
        let now = self.authorization_now(now);
        let approval_id = format!("appr-{}", Uuid::new_v4().simple());
        let preview_hash = compute_preview_hash(plan);
        let epoch: i64 = self
            .conn
            .query_row(
                "SELECT d.epoch FROM dispatches d JOIN tasks t ON t.active_dispatch_id=d.id
             JOIN runs r ON r.id=t.run_id WHERE d.id=?1 AND d.task_id=?2 AND t.id=?2 AND t.run_id=?3
             AND d.state='active' AND d.fenced_at IS NULL AND r.state='active'",
                params![plan.dispatch_id, plan.task_id, plan.run_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| store_err("bind approval", e))?
            .ok_or_else(stale_dispatch)?;
        super::grant_lineage::dispatch_binding(self, &plan.run_id, &plan.dispatch_id, now)?;
        let binding = epoch.to_string();
        let args_hash = hex::encode(Sha256::digest(plan.canonical_args.to_string().as_bytes()));
        let action_binding = json!({
            "command": plan.command,
            "targetId": plan.target_id,
            "argsHash": args_hash
        })
        .to_string();
        self.conn
            .execute(
                "INSERT INTO approvals
                 (id, run_id, task_id, dispatch_id, target_id, version, state, person_only,
                  owner_label, owner_revision, expires_at, preview_json, preview_hash,
                  request_binding, action_binding_json, command, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, 'open', ?6, ?7, 1, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    approval_id,
                    plan.run_id,
                    plan.task_id,
                    plan.dispatch_id,
                    plan.target_id,
                    if plan.person_only { 1 } else { 0 },
                    plan.owner_label,
                    plan.expires_at_ms,
                    plan.preview.to_string(),
                    preview_hash,
                    binding,
                    action_binding,
                    plan.command,
                    now
                ],
            )
            .map_err(|e| store_err("create approval failed", e))?;
        let seq = self
            .append_event(
                Some(&plan.run_id),
                &approval_id,
                1,
                "approval.opened",
                &mark_desktop_only(
                    json!({
                        "approvalId": approval_id,
                        "taskId": plan.task_id,
                        "ownerLabel": plan.owner_label,
                        "previewHash": preview_hash,
                        "personOnly": plan.person_only
                    }),
                    matches!(
                        plan.command.as_str(),
                        "db.describe_table" | "document.edit" | "notes.write"
                    ),
                ),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((approval_id, preview_hash, seq))
    }

    /// Transfer window ownership (detach / reattach) and bump `owner_revision` (#869 / §6.2).
    pub fn transfer_approval_owner(
        &mut self,
        approval_id: &str,
        new_owner_label: &str,
        now: i64,
    ) -> Result<i64, OrchestrationError> {
        let updated = self
            .conn
            .execute(
                "UPDATE approvals SET owner_label = ?2, owner_revision = owner_revision + 1, version = version + 1
                 WHERE id = ?1 AND state = 'open' AND COALESCE(command,'') NOT IN ('db.describe_table','document.edit','notes.write')",
                params![approval_id, new_owner_label],
            )
            .map_err(|e| store_err("transfer approval owner failed", e))?;
        if updated == 0 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.approvalNotOpen",
            ));
        }
        let rev: i64 = self
            .conn
            .query_row(
                "SELECT owner_revision FROM approvals WHERE id = ?1",
                params![approval_id],
                |r| r.get(0),
            )
            .map_err(|e| store_err("read owner_revision failed", e))?;
        let _ = self.append_event(
            None,
            approval_id,
            rev,
            "approval.owner_changed",
            &json!({ "approvalId": approval_id, "ownerLabel": new_owner_label, "ownerRevision": rev }),
            now,
        );
        Ok(rev)
    }

    /// Decide an open approval with strict owner, previewHash, expiry, and personOnly checks (§6.2).
    pub fn decide_approval(
        &mut self,
        principal: &AuthenticatedPrincipal,
        input: &ApprovalDecisionInput,
        now: i64,
    ) -> Result<(String, u64), OrchestrationError> {
        let row: Option<(String, i64, String, i64, String, Option<i64>, String, Option<String>)> =
            self.conn
                .query_row(
                    "SELECT run_id, version, state, person_only, owner_label, expires_at, preview_hash, decision
                     FROM approvals WHERE id = ?1",
                    params![input.approval_id],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                            r.get(6)?,
                            r.get(7)?,
                        ))
                    },
                )
                .optional()
                .map_err(|e| store_err("lookup approval failed", e))?;
        let Some((
            run_id,
            version,
            state,
            person_only,
            owner_label,
            expires_at,
            preview_hash,
            prev_dec,
        )) = row
        else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.approvalNotFound",
            ));
        };
        let main_only: bool = self
            .conn
            .query_row(
                "SELECT command IN ('db.describe_table','document.edit','notes.write') FROM approvals WHERE id=?1",
                [&input.approval_id],
                |r| r.get::<_, Option<bool>>(0),
            )
            .map_err(|e| store_err("verify desktop object approval", e))?
            .unwrap_or(false);
        if main_only
            && (principal.role != PrincipalRole::Human
                || principal.channel != "desktop:main"
                || principal.subject != "desktop-human"
                || principal.dispatch_id.is_some())
        {
            // A non-main principal cannot discover whether this private ID exists.
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.approvalNotFound",
            ));
        }
        if person_only != 0 && principal.role != PrincipalRole::Human {
            return Err(OrchestrationError::new(
                ErrorCode::HumanRequired,
                false,
                "orch.error.humanRequired",
            ));
        }
        let authorized_mobile =
            principal.channel.starts_with("mobile:") && principal.device_id.is_some();
        let authorized_im_ordinary = person_only == 0
            && principal.role == PrincipalRole::ImBot
            && principal.channel.starts_with("im:");
        if (!authorized_mobile
            && !authorized_im_ordinary
            && principal.channel != format!("desktop:{owner_label}"))
            || owner_label != input.expected_owner_label
        {
            return Err(OrchestrationError::new(
                ErrorCode::OwnerChanged,
                false,
                "orch.error.ownerChanged",
            ));
        }
        if state != "open" {
            if prev_dec.as_deref() == Some(input.decision.as_str()) {
                let seq = self.watermark_seq().map_err(|e| store_msg_err(&e))?;
                return Ok((state, seq));
            }
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.approvalAlreadyDecided",
            ));
        }
        let now = self.authorization_now(now);
        self.verify_attempt(&input.approval_id, now)?;
        if version != input.expected_revision {
            return Err(OrchestrationError::new(
                ErrorCode::StaleRevision,
                false,
                "orch.error.staleRevision",
            ));
        }
        if preview_hash != input.preview_hash {
            return Err(OrchestrationError::new(
                ErrorCode::PreviewStale,
                false,
                "orch.error.previewStale",
            ));
        }
        if let Some(exp) = expires_at {
            if now >= exp {
                self.conn
                    .execute(
                        "UPDATE approvals SET state = 'expired', version = version + 1 WHERE id = ?1",
                        params![input.approval_id],
                    )
                    .map_err(|e| store_err("expire approval failed", e))?;
                return Err(OrchestrationError::new(
                    ErrorCode::Expired,
                    false,
                    "orch.error.approvalExpired",
                ));
            }
        }
        let next_state = match input.decision.as_str() {
            "allow" | "allowed" => "allowed",
            "deny" | "denied" => "denied",
            _ => {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidDecision",
                ));
            }
        };
        self.conn
            .execute(
                "UPDATE approvals SET state = ?2, decision = ?3, principal_ref = ?4, reason = ?5,
                 version = version + 1 WHERE id = ?1 AND state = 'open'",
                params![
                    input.approval_id,
                    next_state,
                    input.decision,
                    principal.subject,
                    input.reason,
                ],
            )
            .map_err(|e| store_err("update approval decision failed", e))?;
        let seq = self
            .append_event(
                Some(&run_id),
                &input.approval_id,
                version + 1,
                "approval.decided",
                &mark_desktop_only(
                    json!({
                        "approvalId": input.approval_id,
                        "state": next_state,
                        "decision": input.decision
                    }),
                    main_only,
                ),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((next_state.to_string(), seq))
    }

    /// Single-use consumption of an `allowed` approval ticket (`consumed_at IS NULL`, §4.5, §6.2).
    pub fn consume_approval(
        &mut self,
        approval_id: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let now = self.authorization_now(now);
        self.verify_attempt(approval_id, now)?;
        let changed = self
            .conn
            .execute(
                "UPDATE approvals SET consumed_at = ?2 WHERE id = ?1 AND state = 'allowed' AND consumed_at IS NULL AND (expires_at IS NULL OR expires_at > ?2)",
                params![approval_id, now],
            )
            .map_err(|e| store_err("consume approval failed", e))?;
        if changed == 0 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.approvalNotConsumable",
            ));
        }
        Ok(())
    }

    /// Single-use consumption bound strictly to `(action, target, canonical_args, dispatch_id)` (R3-06).
    /// Prevents reusing an approval across different targets, actions, arguments, or dispatches.
    pub fn consume_approval_bound(
        &mut self,
        approval_id: &str,
        expected_action: &str,
        expected_target: &str,
        canonical_args: &Value,
        expected_dispatch_id: Option<&str>,
        require_person_only_human: bool,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let now = self.authorization_now(now);
        self.verify_attempt(approval_id, now)?;
        let row: Option<(String, String, Option<String>, Option<String>, i64)> = self
            .conn
            .query_row(
                "SELECT dispatch_id, target_id, action_binding_json, principal_ref, person_only
                 FROM approvals WHERE id = ?1 AND state = 'allowed' AND consumed_at IS NULL
                   AND (expires_at IS NULL OR expires_at > ?2)",
                params![approval_id, now],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(|e| store_err("lookup bound approval", e))?;
        let Some((dispatch_id, target_id, binding_raw, principal_ref, _person_only)) = row else {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.approvalNotConsumable",
            ));
        };
        if let Some(exp_did) = expected_dispatch_id {
            if dispatch_id != exp_did {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.approvalDispatchMismatch",
                ));
            }
        }
        if target_id != expected_target {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.approvalTargetMismatch",
            ));
        }
        let expected_args_hash = hex::encode(Sha256::digest(canonical_args.to_string().as_bytes()));
        if let Some(raw) = binding_raw {
            let parsed: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
            let cmd_ok = parsed["command"].as_str() == Some(expected_action);
            let tgt_ok = parsed["targetId"].as_str() == Some(expected_target);
            let args_ok = parsed["argsHash"].as_str() == Some(expected_args_hash.as_str());
            if !cmd_ok || !tgt_ok || !args_ok {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.approvalBindingMismatch",
                ));
            }
        } else {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.approvalBindingMissing",
            ));
        }
        if require_person_only_human {
            let decided_by_human = principal_ref
                .as_deref()
                .is_some_and(is_human_approval_principal_ref);
            if !decided_by_human {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.humanRequired",
                ));
            }
        }
        let now = self.authorization_now(now);
        let changed = self
            .conn
            .execute(
                "UPDATE approvals SET consumed_at = ?2
                 WHERE id = ?1 AND state = 'allowed' AND consumed_at IS NULL
                   AND (expires_at IS NULL OR expires_at > ?2)",
                params![approval_id, now],
            )
            .map_err(|e| store_err("consume bound approval", e))?;
        if changed != 1 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.approvalNotConsumable",
            ));
        }
        Ok(())
    }

    pub(super) fn verify_consumed_approval_live(
        &self,
        approval_id: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let now = self.authorization_now(now);
        self.verify_attempt(approval_id, now)?;
        let valid: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM approvals WHERE id=?1 AND state='allowed'
              AND consumed_at IS NOT NULL AND (expires_at IS NULL OR expires_at>?2))",
                params![approval_id, now],
                |r| r.get(0),
            )
            .map_err(|e| store_err("verify consumed approval before effect", e))?;
        if valid {
            Ok(())
        } else {
            Err(OrchestrationError::new(
                ErrorCode::Expired,
                false,
                "orch.error.approvalExpired",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_enforces_owner_preview_expiry_person_only_and_single_consume() {
        let mut store = OrchestrationStore::open_in_memory("gen-appr").unwrap();
        let (run_id, _) = store
            .create_run(
                "human",
                &super::super::contract::CreateRunParams {
                    project_id: "billing-api".into(),
                    base_ref: "main".into(),
                    objective: "Check callback".into(),
                    lead_agent: "Codex".into(),
                    policy_ref: None,
                },
                100,
            )
            .unwrap();
        let _ = store
            .create_task(
                &super::super::contract::CreateTaskParams {
                    run_id: run_id.clone(),
                    title: "Edit callback".into(),
                    agent_id: "Codex".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec!["worktree:write".into()],
                    branch: None,
                },
                110,
            )
            .unwrap();
        let claimed = store.claim_next(500).unwrap().unwrap();
        store
            .mark_dispatch_active(&claimed.dispatch_id, 600)
            .unwrap();
        let plan = OperationPlan {
            run_id,
            task_id: claimed.task_id,
            dispatch_id: claimed.dispatch_id,
            target_id: "src/payments/callback.ts".into(),
            command: "worktree.write".into(),
            canonical_args: json!({ "path": "src/payments/callback.ts" }),
            person_only: true,
            owner_label: "main".into(),
            preview: json!({ "diff": "+4 -1" }),
            expires_at_ms: Some(10_000),
        };
        let (id, hash, _) = store.create_approval(&plan, 1_000).unwrap();

        // Non-human cannot decide person_only approval.
        let bot = AuthenticatedPrincipal {
            subject: "im-bot".into(),
            role: PrincipalRole::ImBot,
            channel: "im".into(),
            device_id: None,
            run_id: None,
            dispatch_id: None,
            epoch: None,
            audience: "im".into(),
            authenticated_at_ms: 1_500,
        };
        let err = store
            .decide_approval(
                &bot,
                &ApprovalDecisionInput {
                    approval_id: id.clone(),
                    expected_revision: 1,
                    expected_owner_label: "main".into(),
                    preview_hash: hash.clone(),
                    decision: "allow".into(),
                    reason: None,
                },
                2_000,
            )
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::HumanRequired);

        // Owner transfer blocks old window clicks.
        store
            .transfer_approval_owner(&id, "detached-1", 2_100)
            .unwrap();
        let human = AuthenticatedPrincipal::desktop_human("main", 2_200);
        let err_owner = store
            .decide_approval(
                &human,
                &ApprovalDecisionInput {
                    approval_id: id.clone(),
                    expected_revision: 1,
                    expected_owner_label: "main".into(),
                    preview_hash: hash.clone(),
                    decision: "allow".into(),
                    reason: None,
                },
                2_200,
            )
            .unwrap_err();
        assert_eq!(err_owner.code, ErrorCode::OwnerChanged);

        // The new owner must use the post-transfer revision.
        let human = AuthenticatedPrincipal::desktop_human("detached-1", 2_200);
        let err_hash = store
            .decide_approval(
                &human,
                &ApprovalDecisionInput {
                    approval_id: id.clone(),
                    expected_revision: 2,
                    expected_owner_label: "detached-1".into(),
                    preview_hash: "wrong-hash".into(),
                    decision: "allow".into(),
                    reason: None,
                },
                2_300,
            )
            .unwrap_err();
        assert_eq!(err_hash.code, ErrorCode::PreviewStale);

        // Valid decision succeeds and can be consumed exactly once.
        let (st, _) = store
            .decide_approval(
                &human,
                &ApprovalDecisionInput {
                    approval_id: id.clone(),
                    expected_revision: 2,
                    expected_owner_label: "detached-1".into(),
                    preview_hash: hash,
                    decision: "allow".into(),
                    reason: Some("verified".into()),
                },
                2_400,
            )
            .unwrap();
        assert_eq!(st, "allowed");
        store.consume_approval(&id, 2_500).unwrap();
        assert_eq!(
            store.consume_approval(&id, 2_600).unwrap_err().code,
            ErrorCode::Conflict
        );
    }
}
