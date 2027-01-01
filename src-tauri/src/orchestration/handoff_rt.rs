//! Persistent cross-domain & portable context handoff runtime (§6.3, §7 / T3 / TASK-18, 20c).
//!
//! Enforces:
//! - Sensitivity allowlist + prompt-injection scrubbing BEFORE UTF-8 byte budget packing
//! - Frozen recipient, fields, and source revision in SQLite `handoffs`
//! - `person_only` confirmation before single delivery into an independent target session/mailbox
//! - Pending-reconnect guard returning `EffectUnknown` (never silently falling back to inline!)
//! - Revocation and target-change invalidation.

use super::contract::{ErrorCode, OrchestrationError, PrincipalRole, SendMailParams};
use super::executor::EphemeralSecretFilter;
use super::handoff::{
    HandoffDeliveryState, HandoffItem, OmittedRange, PreparedHandoff, begin_native_delivery,
    prepare_handoff,
};
use super::policy::SensitivityLabel;
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[path = "handoff_review.rs"]
pub(super) mod review;

const INJECTION_MARKERS: &[&str] = &[
    "ignore previous instructions",
    "disregard prior instructions",
    "override system prompt",
    "<system>",
    "exfiltrate",
    "print all secrets",
    "bypass approval",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredHandoffPreview {
    pub handoff_id: String,
    pub source_task_id: String,
    pub source_revision: u64,
    pub target_thread: String,
    pub preview_hash: String,
    pub selected_items: Vec<HandoffItem>,
    pub omitted_ranges: Vec<OmittedRange>,
    pub total_bytes: usize,
    pub budget_bytes: usize,
    pub delivery_state: String,
}

fn contains_prompt_injection(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    INJECTION_MARKERS.iter().any(|m| lower.contains(m))
}

pub(super) fn compute_handoff_hash(
    id: &str,
    source_task_id: &str,
    source_revision: u64,
    target_thread: &str,
    items: &[HandoffItem],
    review: Option<&Value>,
) -> String {
    let canonical = json!({
        "domain":"taomni.handoff.review.v2","handoffId":id,"review":review,
        "sourceTaskId": source_task_id,
        "sourceRevision": source_revision,
        "targetThread": target_thread,
        "items": items
    });
    hex::encode(Sha256::digest(canonical.to_string().as_bytes()))
}

impl OrchestrationStore {
    /// Prepare, scrub, budget-pack, and freeze a cross-domain/portable handoff in SQLite `handoffs`.
    fn prepare_stored_handoff(
        &mut self,
        source_task_id: &str,
        source_revision: u64,
        target_thread: &str,
        raw_items: &[HandoffItem],
        max_allowed_label: SensitivityLabel,
        budget_bytes: usize,
        filter: &EphemeralSecretFilter,
        now: i64,
        review: Option<&Value>,
    ) -> Result<StoredHandoffPreview, OrchestrationError> {
        let mut scrubbed = Vec::with_capacity(raw_items.len());
        let mut extra_omitted = Vec::new();
        for item in raw_items {
            if contains_prompt_injection(&item.content) {
                extra_omitted.push(OmittedRange {
                    item_id: item.item_id.clone(),
                    reason: "prompt_injection_blocked".into(),
                    original_bytes: item.content.len(),
                });
                continue;
            }
            if filter.contains_secret(&item.content) {
                extra_omitted.push(OmittedRange {
                    item_id: item.item_id.clone(),
                    reason: "sensitive_secret_blocked".into(),
                    original_bytes: item.content.len(),
                });
                continue;
            }
            scrubbed.push(item.clone());
        }

        let handoff_id = format!("ho-{}", Uuid::new_v4().simple());
        let mut prepared: PreparedHandoff = prepare_handoff(
            &handoff_id,
            source_revision,
            target_thread,
            &scrubbed,
            max_allowed_label,
            budget_bytes,
        );
        prepared.omitted_ranges.extend(extra_omitted);
        if let Some(proof) = review.filter(|p| p.get("portable").is_some()) {
            // Packing already applied the stricter full-body cap. Sanitization
            // or this second stage dropping any selected item invalidates it.
            let stale = || {
                OrchestrationError::new(ErrorCode::PreviewStale, false, "orch.error.previewStale")
            };
            if !prepared.omitted_ranges.is_empty() {
                return Err(stale());
            }
            let report = super::portable_handoff::checked_report(
                &handoff_id,
                source_task_id,
                proof,
                &prepared.selected_items,
            )
            .ok_or_else(stale)?;
            prepared.omitted_ranges = report.omitted_ranges;
            prepared.total_bytes = report.total_bytes;
        }

        let preview_hash = compute_handoff_hash(
            &handoff_id,
            source_task_id,
            source_revision,
            target_thread,
            &prepared.selected_items,
            review,
        );
        let payload_json = serde_json::to_string(&json!({
            "previewHash": preview_hash,
            "review":review,
            "selectedItems": prepared.selected_items
        }))
        .map_err(|_| {
            OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.handoffInvalidState",
            )
        })?;
        let omitted_json =
            serde_json::to_string(&prepared.omitted_ranges).unwrap_or_else(|_| "[]".into());

        self.conn
            .execute(
                "INSERT INTO handoffs
                 (id, source_task_id, source_revision, target_thread, allowed_item_ids_json,
                  omitted_ranges_json, budget_bytes, delivery_state, created_at, updated_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,'awaiting_confirmation',?8,?8)",
                params![
                    handoff_id,
                    source_task_id,
                    source_revision as i64,
                    target_thread,
                    payload_json,
                    omitted_json,
                    budget_bytes as i64,
                    now
                ],
            )
            .map_err(|e| store_err("insert handoff", e))?;

        self.append_event(
            review.and_then(|v| v["selection"]["runId"].as_str()),
            &handoff_id,
            1,
            "handoff.prepared",
            &json!({
                "handoffId": handoff_id,
                "sourceTaskId": source_task_id,
                "targetThread": target_thread,
                "omittedCount": prepared.omitted_ranges.len()
            }),
            now,
        )
        .map_err(|e| store_msg_err(&e))?;

        Ok(StoredHandoffPreview {
            handoff_id,
            source_task_id: source_task_id.into(),
            source_revision,
            target_thread: target_thread.into(),
            preview_hash,
            selected_items: prepared.selected_items,
            omitted_ranges: prepared.omitted_ranges,
            total_bytes: prepared.total_bytes,
            budget_bytes: prepared.budget_bytes,
            delivery_state: "awaiting_confirmation".into(),
        })
    }

    /// Revoke an unconfirmed handoff so it can never be delivered.
    pub fn revoke_handoff(&mut self, handoff_id: &str, now: i64) -> Result<(), OrchestrationError> {
        let updated = self
            .conn
            .execute(
                "UPDATE handoffs SET delivery_state = 'rejected', updated_at = ?2
                 WHERE id = ?1 AND delivery_state = 'awaiting_confirmation'",
                params![handoff_id, now],
            )
            .map_err(|e| store_err("revoke handoff", e))?;
        if updated == 0 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.handoffNotRevocable",
            ));
        }
        Ok(())
    }

    /// Mark an in-flight native handoff as `pending` (disconnect/reconnect boundary — T3).
    pub fn mark_handoff_delivery_pending(
        &mut self,
        handoff_id: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let updated = self
            .conn
            .execute(
                "UPDATE handoffs SET delivery_state = 'pending', updated_at = ?2
                 WHERE id = ?1 AND delivery_state = 'awaiting_confirmation'",
                params![handoff_id, now],
            )
            .map_err(|e| store_err("mark handoff pending", e))?;
        if updated == 0 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.handoffInvalidTransition",
            ));
        }
        Ok(())
    }

    /// Confirm and deliver a frozen handoff once after human verification (TASK-18, 20c).
    /// Delivers ONLY the sanitized selected items to an independent target mailbox; never copies
    /// source history or credentials.
    fn confirm_and_deliver_handoff(
        &mut self,
        principal_role: PrincipalRole,
        subject: &str,
        handoff_id: &str,
        expected_target_thread: &str,
        expected_preview_hash: &str,
        delivery_mode: &str,
        run_id: &str,
        now: i64,
        owner: review::Owner<'_>,
    ) -> Result<(String, String, u64), OrchestrationError> {
        if principal_role != PrincipalRole::Human {
            return Err(OrchestrationError::new(
                ErrorCode::HumanRequired,
                false,
                "orch.error.humanRequired",
            ));
        }
        let row: Option<(String, i64, String, String, String,i64)> = self
            .conn
            .query_row(
                "SELECT source_task_id, source_revision, target_thread, allowed_item_ids_json, delivery_state,created_at
                 FROM handoffs WHERE id = ?1",
                [handoff_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?,r.get(5)?)),
            )
            .optional()
            .map_err(|e| store_err("lookup handoff", e))?;
        let Some((source_task_id, revision, target_thread, payload_raw, state_str, created)) = row
        else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.handoffNotFound",
            ));
        };

        // Guard against duplicate delivery or silent inline fallback when Pending!
        match state_str.as_str() {
            "pending" => {
                let _ = begin_native_delivery(HandoffDeliveryState::Pending)?;
            }
            "injected" => {
                let _ = begin_native_delivery(HandoffDeliveryState::Injected)?;
            }
            "inline" => {
                let _ = begin_native_delivery(HandoffDeliveryState::Inline)?;
            }
            "rejected" => {
                let _ = begin_native_delivery(HandoffDeliveryState::Rejected)?;
            }
            "awaiting_confirmation" => {}
            _ => {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.handoffInvalidState",
                ));
            }
        }

        if target_thread != expected_target_thread {
            return Err(OrchestrationError::new(
                ErrorCode::PreviewStale,
                false,
                "orch.error.handoffTargetChanged",
            ));
        }
        let payload: Value = serde_json::from_str(&payload_raw).unwrap_or(Value::Null);
        if payload["previewHash"].as_str() != Some(expected_preview_hash) {
            return Err(OrchestrationError::new(
                ErrorCode::PreviewStale,
                false,
                "orch.error.previewStale",
            ));
        }

        // R3-13: Native delivery transitions to `pending` upon mailbox enqueue and ONLY becomes
        // `injected` once the recipient confirms consumption via `acknowledge_handoff_delivery`!
        review::recheck(
            self,
            owner,
            subject,
            run_id,
            handoff_id,
            &source_task_id,
            revision,
            &target_thread,
            &payload,
            created,
            now,
            None,
        )?;
        if delivery_mode == "revoke" {
            self.revoke_handoff(handoff_id, now)?;
            let seq = self
                .append_event(
                    Some(run_id),
                    handoff_id,
                    2,
                    "handoff.rejected",
                    &json!({"handoffId":handoff_id,"sourceTaskId":source_task_id}),
                    now,
                )
                .map_err(|e| store_msg_err(&e))?;
            return Ok(("rejected".into(), String::new(), seq));
        }
        if delivery_mode != "native" {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.roleDenied",
            ));
        }
        let next_state = "pending";
        let updated = self
            .conn
            .execute(
                "UPDATE handoffs SET delivery_state = ?2, updated_at = ?3
                 WHERE id = ?1 AND delivery_state = 'awaiting_confirmation'",
                params![handoff_id, next_state, now],
            )
            .map_err(|e| store_err("commit handoff delivery", e))?;
        if updated != 1 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.handoffAlreadyDelivered",
            ));
        }

        let envelope = super::portable_handoff::envelope(handoff_id, &source_task_id, &payload);
        let (msg_id, delivery_ids, _) = self.send_mail(
            subject,
            &SendMailParams {
                run_id: run_id.to_string(),
                mailbox_id: target_thread.clone(),
                recipients: vec![target_thread.clone()],
                message_type: "handoff.summary".into(),
                body: envelope.to_string(),
                reply_to: None,
            },
            now,
        )?;
        let [bound_delivery_id] = delivery_ids.as_slice() else {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.handoffInvalidState",
            ));
        };
        let bound_delivery_id = bound_delivery_id.clone();
        self.conn
            .execute(
                "UPDATE handoffs SET run_id = ?2, delivery_id = ?3, updated_at = ?4 WHERE id = ?1",
                params![handoff_id, run_id, bound_delivery_id, now],
            )
            .map_err(|e| store_err("bind handoff delivery metadata", e))?;
        let event_name = if next_state == "pending" {
            "handoff.pending"
        } else {
            "handoff.delivered"
        };
        let seq = self
            .append_event(
                Some(run_id),
                handoff_id,
                2,
                event_name,
                &json!({
                    "handoffId": handoff_id,
                    "targetThread": target_thread,
                    "deliveryState": next_state,
                    "deliveryId": bound_delivery_id,
                    "messageId": msg_id,
                    "deliveryIds": delivery_ids
                }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((next_state.to_string(), bound_delivery_id, seq))
    }

    /// R4-04: Explicit recipient acknowledgment transitioning a `pending` native handoff to `injected`.
    /// Requires active bound recipient session matching `(run_id, target_thread, delivery_id, consumer_generation)`
    /// AND proof that the mailbox delivery was consumed & acknowledged (`deliveries.acked_at IS NOT NULL`).
    pub fn acknowledge_handoff_delivery(
        &mut self,
        principal: &super::contract::AuthenticatedPrincipal,
        handoff_id: &str,
        recipient_thread: &str,
        delivery_id: &str,
        consumer_generation: u64,
        now: i64,
    ) -> Result<u64, OrchestrationError> {
        let caller = super::authority::resolve_bound_caller(self, principal)?;
        let row: Option<(String, String, String, Option<String>, Option<String>)> = self
            .conn
            .query_row(
                "SELECT source_task_id, target_thread, delivery_state, run_id, delivery_id
                 FROM handoffs WHERE id = ?1",
                [handoff_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(|e| store_err("lookup handoff for ack", e))?;
        let Some((source_task_id, target_thread, state, stored_run_id, stored_delivery_id)) = row
        else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.handoffNotFound",
            ));
        };
        if stored_run_id.as_deref() != Some(caller.run_id.as_str()) {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.crossRunDenied",
            ));
        }
        if caller.task_id == source_task_id {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.handoffSourceCannotAck",
            ));
        }
        if target_thread != recipient_thread
            || (target_thread != caller.dispatch_id && target_thread != caller.task_id)
        {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.handoffRecipientMismatch",
            ));
        }
        if stored_delivery_id.as_deref() != Some(delivery_id) {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.handoffDeliveryMismatch",
            ));
        }
        let del_row: Option<(String, String, i64, i64, Option<i64>, i64)> = self
            .conn
            .query_row(
                "SELECT d.mailbox_id, m.run_id, d.consumer_generation, d.attempt, d.acked_at, mb.consumer_generation
                 FROM deliveries d
                 JOIN messages m ON m.id = d.message_id
                 JOIN mailboxes mb ON mb.id = d.mailbox_id
                 WHERE d.id = ?1",
                [delivery_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()
            .map_err(|e| store_err("lookup handoff delivery proof", e))?;
        let Some((mb_id, msg_run, del_gen, attempt, acked_at, cur_mb_gen)) = del_row else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.deliveryNotFound",
            ));
        };
        if mb_id != target_thread || msg_run != caller.run_id {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.handoffRecipientMismatch",
            ));
        }
        if cur_mb_gen as u64 != consumer_generation || del_gen as u64 != consumer_generation {
            return Err(OrchestrationError::new(
                ErrorCode::StaleRevision,
                false,
                "orch.error.staleConsumerGeneration",
            ));
        }
        if attempt <= 0 || acked_at.is_none() {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.handoffDeliveryNotConsumed",
            ));
        }
        super::handoff_release::confirm_consumption(
            self,
            principal,
            handoff_id,
            recipient_thread,
            delivery_id,
            consumer_generation,
            now,
        )?;
        if state == "injected" {
            return self.watermark_seq().map_err(|e| store_msg_err(&e));
        }
        if state != "pending" {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.handoffInvalidTransition",
            ));
        }
        let updated = self
            .conn
            .execute(
                "UPDATE handoffs
                 SET delivery_state = 'injected',
                     recipient_ack_at = ?2,
                     recipient_dispatch_id = ?3,
                     acked_by_principal = ?4,
                     acked_consumer_generation = ?5,
                     updated_at = ?2
                 WHERE id = ?1 AND delivery_state = 'pending'",
                params![
                    handoff_id,
                    now,
                    caller.dispatch_id,
                    principal.subject,
                    consumer_generation as i64
                ],
            )
            .map_err(|e| store_err("ack handoff delivery", e))?;
        if updated != 1 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.handoffInvalidTransition",
            ));
        }
        self.append_event(
            Some(&caller.run_id),
            handoff_id,
            3,
            "handoff.injected",
            &json!({
                "handoffId": handoff_id,
                "targetThread": recipient_thread,
                "deliveryId": delivery_id,
                "consumerGeneration": consumer_generation,
                "ackedBy": principal.subject,
                "deliveryState": "injected"
            }),
            now,
        )
        .map_err(|e| store_msg_err(&e))
    }
}

#[cfg(test)]
#[path = "handoff_rt_tests.rs"]
mod tests;
