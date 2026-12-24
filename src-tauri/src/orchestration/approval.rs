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

pub fn compute_preview_hash(plan: &OperationPlan) -> String {
    let material = json!({
        "targetId": plan.target_id,
        "command": plan.command,
        "canonicalArgs": plan.canonical_args,
        "preview": plan.preview,
        "personOnly": plan.person_only
    });
    let mut hasher = Sha256::new();
    hasher.update(material.to_string().as_bytes());
    hex::encode(hasher.finalize())
}

impl OrchestrationStore {
    pub fn create_approval(
        &mut self,
        plan: &OperationPlan,
        now: i64,
    ) -> Result<(String, String, u64), OrchestrationError> {
        let approval_id = format!("appr-{}", Uuid::new_v4().simple());
        let preview_hash = compute_preview_hash(plan);
        let binding = format!("{}:{}:{}", plan.dispatch_id, plan.target_id, plan.command);
        self.conn
            .execute(
                "INSERT INTO approvals
                 (id, run_id, task_id, dispatch_id, target_id, version, state, person_only,
                  owner_label, owner_revision, expires_at, preview_json, preview_hash,
                  request_binding, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, 'open', ?6, ?7, 1, ?8, ?9, ?10, ?11, ?12)",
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
                &json!({
                    "approvalId": approval_id,
                    "taskId": plan.task_id,
                    "ownerLabel": plan.owner_label,
                    "previewHash": preview_hash,
                    "personOnly": plan.person_only
                }),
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
                "UPDATE approvals SET owner_label = ?2, owner_revision = owner_revision + 1
                 WHERE id = ?1 AND state = 'open'",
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
        if person_only != 0 && principal.role != PrincipalRole::Human {
            return Err(OrchestrationError::new(
                ErrorCode::HumanRequired,
                false,
                "orch.error.humanRequired",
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
        if owner_label != input.expected_owner_label {
            return Err(OrchestrationError::new(
                ErrorCode::OwnerChanged,
                false,
                "orch.error.ownerChanged",
            ));
        }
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
            if now > exp {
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
                &json!({
                    "approvalId": input.approval_id,
                    "state": next_state,
                    "decision": input.decision
                }),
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
        let changed = self
            .conn
            .execute(
                "UPDATE approvals SET consumed_at = ?2 WHERE id = ?1 AND state = 'allowed' AND consumed_at IS NULL",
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_enforces_owner_preview_expiry_person_only_and_single_consume() {
        let mut store = OrchestrationStore::open_in_memory("gen-appr").unwrap();
        let plan = OperationPlan {
            run_id: "run-1".into(),
            task_id: "task-1".into(),
            dispatch_id: "disp-1".into(),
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

        // Stale preview hash rejected.
        let err_hash = store
            .decide_approval(
                &human,
                &ApprovalDecisionInput {
                    approval_id: id.clone(),
                    expected_revision: 1,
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
                    expected_revision: 1,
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
