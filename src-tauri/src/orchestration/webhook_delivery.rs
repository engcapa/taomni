//! Bound, raw-byte authenticated webhook delivery and durable one-run replay
//! fence. A blocked delivery is retryable only under the original signed
//! template, timestamp, and identity. No arbitrary signed body grants scope.
use super::automation_rt::{
    TriggerFireOutcome, WEBHOOK_FRESHNESS_WINDOW_SECS, verify_webhook_hmac_sha256,
};
use super::contract::{CreateRunParams, CreateTaskParams, ErrorCode, OrchestrationError};
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const MAX_NEW_DELIVERIES_PER_MINUTE: i64 = 30;

fn denied(key: &str) -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Unauthorized, false, key)
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

impl OrchestrationStore {
    #[allow(clippy::too_many_arguments)]
    pub fn ingest_webhook_delivery(
        &mut self,
        trigger_id: &str,
        delivery_id: &str,
        secret: &[u8],
        raw_body: &[u8],
        signature_header: &str,
        sent_at_sec: i64,
        credentials_ok: bool,
        budget_ok: bool,
        now_ms: i64,
    ) -> Result<TriggerFireOutcome, OrchestrationError> {
        if secret.is_empty() || !valid_id(trigger_id) || !valid_id(delivery_id) {
            return Err(denied("orch.error.webhookBindingDenied"));
        }
        verify_webhook_hmac_sha256(secret, raw_body, signature_header)?;
        let parsed: Value = serde_json::from_slice(raw_body).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidWebhookJson",
            )
        })?;
        // A header may be replayed or edited without the HMAC key. Require the
        // ID, timestamp and trigger to be inside the authenticated bytes.
        let obj = parsed
            .as_object()
            .ok_or_else(|| denied("orch.error.webhookBindingDenied"))?;
        if obj.get("triggerId").and_then(Value::as_str) != Some(trigger_id)
            || obj.get("deliveryId").and_then(Value::as_str) != Some(delivery_id)
            || obj.get("sentAtSec").and_then(Value::as_i64) != Some(sent_at_sec)
        {
            return Err(denied("orch.error.webhookBindingDenied"));
        }
        let now_ms = self.authorization_now(now_ms);
        if (now_ms / 1000).abs_diff(sent_at_sec) > WEBHOOK_FRESHNESS_WINDOW_SECS as u64 {
            return Err(OrchestrationError::new(
                ErrorCode::Expired,
                false,
                "orch.error.webhookTimestampStale",
            ));
        }
        for forbidden in [
            "role",
            "owner",
            "permissions",
            "grantScope",
            "principal",
            "repoRoot",
            "projectId",
            "agentId",
            "budgetScopeKey",
        ] {
            if obj.contains_key(forbidden) {
                return Err(denied("orch.error.webhookAuthorityOverrideDenied"));
            }
        }
        let (owner,project,cfg_raw,enabled):(String,String,String,i64)=self.conn.query_row(
            "SELECT owner,project_id,config_json,enabled FROM automation_triggers WHERE id=?1 AND kind='webhook'",
            [trigger_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))
        ).optional().map_err(|e|store_err("lookup webhook trigger",e))?
            .ok_or_else(||OrchestrationError::new(ErrorCode::NotFound,false,"orch.error.triggerNotFound"))?;
        if enabled == 0 {
            return Ok(TriggerFireOutcome::Disabled);
        }
        let cfg: Value =
            serde_json::from_str(&cfg_raw).map_err(|_| denied("orch.error.invalidTrigger"))?;
        let base = cfg["baseRef"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| denied("orch.error.invalidTrigger"))?;
        if obj.get("ref").is_some_and(|r| r.as_str() != Some(base)) {
            return Err(denied("orch.error.webhookAuthorityOverrideDenied"));
        }
        let objective = cfg["templateObjective"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| denied("orch.error.invalidTrigger"))?;
        let agent = cfg["leadAgent"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| denied("orch.error.invalidTrigger"))?;
        let digest = hex::encode(Sha256::digest(raw_body));

        // This method is also called by direct store tests. A savepoint keeps
        // the delivery state and the real Run/Task side effects atomic even
        // outside the service's outer BEGIN IMMEDIATE transaction.
        self.conn
            .execute_batch("SAVEPOINT webhook_delivery")
            .map_err(|e| store_err("begin webhook delivery", e))?;
        let result = (|| {
            let old: Option<(String, Option<String>, String, Option<i64>)> = self
                .conn
                .query_row(
                    "SELECT trigger_id,payload_sha256,state,
                        CASE WHEN typeof(received_at_ms)='integer' THEN received_at_ms END
                 FROM webhook_deliveries WHERE delivery_id=?1",
                    [delivery_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()
                .map_err(|e| store_err("query webhook replay", e))?;
            if let Some((old_trigger, old_digest, state, original_received_ms)) = old {
                // Legacy receipts are terminal; they never become new Runs.
                if old_trigger != trigger_id || old_digest.as_deref().is_some_and(|v| v != digest) {
                    return Err(denied("orch.error.webhookBindingDenied"));
                }
                if !matches!(state.as_str(), "blocked_credentials" | "blocked_budget") {
                    return Ok(TriggerFireOutcome::SkippedDuplicate);
                }
                // The current signature proves the bytes, not that the original
                // receipt was accepted while those bytes were fresh. Validate
                // the stored integer without coercion. Later authorization clock
                // refreshes retain at least this writer time.
                if old_digest.as_deref() != Some(digest.as_str())
                    || !original_received_ms.is_some_and(|received| {
                        received > 0
                            && received <= now_ms
                            && (received / 1000).abs_diff(sent_at_sec)
                                <= WEBHOOK_FRESHNESS_WINDOW_SECS as u64
                    })
                {
                    return Err(denied("orch.error.webhookBindingDenied"));
                }
            } else {
                let recent:i64=self.conn.query_row(
                    "SELECT COUNT(*) FROM webhook_deliveries WHERE trigger_id=?1 AND received_at_ms>=?2",
                    params![trigger_id,now_ms.saturating_sub(60_000)],|r|r.get(0)
                ).map_err(|e|store_err("rate limit webhook",e))?;
                if recent >= MAX_NEW_DELIVERIES_PER_MINUTE {
                    return Err(OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        true,
                        "rate_limited",
                    ));
                }
                self.conn.execute(
                    "INSERT INTO webhook_deliveries(delivery_id,trigger_id,received_at_ms,payload_sha256,state)
                     VALUES(?1,?2,?3,?4,'blocked_credentials')",
                    params![delivery_id,trigger_id,now_ms,digest],
                ).map_err(|e|store_err("record webhook receipt",e))?;
            }
            let active: bool = self
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM runs WHERE project_id=?1 AND state='active')",
                    [&project],
                    |r| r.get(0),
                )
                .map_err(|e| store_err("check webhook overlap", e))?;
            // The production writer clock is refreshed again after parsing,
            // replay lookup and overlap checks. Store tests keep supplied time.
            let now_ms = self.authorization_now(now_ms);
            let budget_ok = if self.uses_live_authorization_clock() {
                budget_ok
                    && self
                        .evaluate_trigger_host_conditions_at(trigger_id, !credentials_ok, now_ms)?
                        .budget_ok
            } else {
                budget_ok
            };
            let now_ms = self.authorization_now(now_ms);
            if (now_ms / 1000).abs_diff(sent_at_sec) > WEBHOOK_FRESHNESS_WINDOW_SECS as u64 {
                return Err(OrchestrationError::new(
                    ErrorCode::Expired,
                    false,
                    "orch.error.webhookTimestampStale",
                ));
            }
            let (state, outcome) = if !credentials_ok
                || !super::automation_rt::explicit_credentials_proven(&cfg)
            {
                (
                    "blocked_credentials",
                    TriggerFireOutcome::BlockedCredentials,
                )
            } else if !budget_ok {
                ("blocked_budget", TriggerFireOutcome::BlockedBudget)
            } else if active {
                ("skipped_overlap", TriggerFireOutcome::SkippedOverlap)
            } else {
                let (run_id, _) = self.create_run(
                    &owner,
                    &CreateRunParams {
                        project_id: project.clone(),
                        base_ref: base.into(),
                        objective: objective.into(),
                        lead_agent: agent.into(),
                        policy_ref: None,
                    },
                    now_ms,
                )?;
                super::automation_budget::record_binding(self, &run_id, trigger_id, &cfg)?;
                self.create_task(&CreateTaskParams{
                    run_id:run_id.clone(),title:format!("[Webhook] {objective}"),agent_id:agent.into(),
                    parent_task_id:None,depends_on:vec![],
                    spec:json!({"kind":"webhook","triggerId":trigger_id,"deliveryId":delivery_id,
                        "budgetScopeKey":cfg["budgetScopeKey"].as_str().map(str::to_owned).unwrap_or_else(||format!("trigger:{trigger_id}")),"estimatedTurnNano":cfg["estimatedTurnNano"],
                        "turnMode":cfg["turnMode"],"strictBudget":true,"ref":base,"objective":objective,"planOnly":false}),
                    requested_scope:vec!["worktree:read".into(),"worktree:write".into()],
                    branch:Some(format!("webhook/{trigger_id}/{delivery_id}")),
                },now_ms)?;
                ("fired", TriggerFireOutcome::CreatedRun { run_id })
            };
            self.conn
                .execute(
                    "UPDATE webhook_deliveries SET state=?2 WHERE delivery_id=?1",
                    params![delivery_id, state],
                )
                .map_err(|e| store_err("settle webhook receipt", e))?;
            Ok(outcome)
        })();
        if result.is_err() {
            self.conn
                .execute_batch("ROLLBACK TO webhook_delivery; RELEASE webhook_delivery")
                .map_err(|e| store_err("rollback webhook delivery", e))?;
        } else {
            self.conn
                .execute_batch("RELEASE webhook_delivery")
                .map_err(|e| store_err("commit webhook delivery", e))?;
        }
        result
    }
}

#[cfg(test)]
#[path = "webhook_delivery_tests.rs"]
mod tests;
