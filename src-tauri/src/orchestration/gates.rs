//! Gates, event delta queries, and consistent snapshot projections (§3.1, §4.1, §4.3).

use super::contract::{ErrorCode, OrchestrationError, OrchestrationEvent, SubscriptionSnapshot};
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use uuid::Uuid;

/// Durable marker set by Core, never supplied by an approval caller.
pub(crate) fn is_main_only_event(event: &OrchestrationEvent) -> bool {
    matches!(
        event.event_type.as_str(),
        "domain.sqlite_metadata_read"
            | "usage.bill_verified"
            | "document.recovered"
            | "provider.account_selected"
            | "provider.rotation_scheduled"
            | "provider.rotation_cancelled"
            | "provider.rotation_applied"
            | "provider.rotation_blocked"
            | "pty.input"
            | "pty.reviewed"
            | "pty.exit_observed"
            | "pty.exit_recovered"
            | "dispatch.acp_cancel"
            | "dispatch.acp_interrupt"
            | "dispatch.acp_foreground"
            | "dispatch.acp_resident_permission"
            | "dispatch.codex_resident_permission"
            | "dispatch.claude_resident_permission"
            | "domain.personal.read"
            | "domain.personal.draft"
            | "domain.personal.ocr"
            | "domain.session.operation"
            | "model.requested"
            | "model.dispatched"
            | "model.receipt"
            | "model.gemini_reviewed"
            | "dispatch.acp_text_reviewed"
    ) || (event.event_type.starts_with("approval.") && event.projection["desktopOnly"] == true)
}

impl OrchestrationStore {
    pub fn create_gate(
        &mut self,
        run_id: &str,
        target_id: &str,
        expires_at: Option<i64>,
        now: i64,
    ) -> Result<(String, u64), OrchestrationError> {
        let gate_id = format!("gate-{}", Uuid::new_v4().simple());
        self.conn
            .execute(
                "INSERT INTO gates(id, run_id, target_id, version, state, expires_at, created_at)
                 VALUES (?1, ?2, ?3, 1, 'open', ?4, ?5)",
                params![gate_id, run_id, target_id, expires_at, now],
            )
            .map_err(|e| store_err("create gate failed", e))?;
        let seq = self
            .append_event(
                Some(run_id),
                &gate_id,
                1,
                "gate.opened",
                &json!({ "gateId": gate_id, "targetId": target_id, "state": "open" }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((gate_id, seq))
    }

    pub fn resolve_gate(
        &mut self,
        gate_id: &str,
        expected_version: i64,
        decision: &str,
        principal_ref: &str,
        reason: Option<&str>,
        now: i64,
    ) -> Result<u64, OrchestrationError> {
        let row: Option<(String, String, i64, String, Option<i64>)> = self
            .conn
            .query_row(
                "SELECT run_id, target_id, version, state, expires_at FROM gates WHERE id = ?1",
                params![gate_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(|e| store_err("lookup gate failed", e))?;
        let Some((run_id, target_id, version, state, expires_at)) = row else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.gateNotFound",
            ));
        };
        if state != "open" {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.gateAlreadyResolved",
            ));
        }
        if version != expected_version {
            return Err(OrchestrationError::new(
                ErrorCode::StaleRevision,
                false,
                "orch.error.staleRevision",
            ));
        }
        if let Some(exp) = expires_at {
            if now >= exp {
                self.conn
                    .execute(
                        "UPDATE gates SET state = 'expired', version = version + 1, resolved_at = ?2 WHERE id = ?1",
                        params![gate_id, now],
                    )
                    .map_err(|e| store_err("expire gate failed", e))?;
                return Err(OrchestrationError::new(
                    ErrorCode::Expired,
                    false,
                    "orch.error.gateExpired",
                ));
            }
        }
        let next_state = match decision {
            "allow" | "approved" => "approved",
            "deny" | "denied" => "denied",
            _ => {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidGateDecision",
                ));
            }
        };
        self.conn
            .execute(
                "UPDATE gates SET state = ?2, decision = ?3, principal_ref = ?4, reason = ?5,
                 version = version + 1, resolved_at = ?6 WHERE id = ?1 AND state = 'open'",
                params![gate_id, next_state, decision, principal_ref, reason, now],
            )
            .map_err(|e| store_err("resolve gate update failed", e))?;
        self.append_event(
            Some(&run_id),
            gate_id,
            version + 1,
            "gate.resolved",
            &json!({
                "gateId": gate_id,
                "targetId": target_id,
                "state": next_state,
                "decision": decision
            }),
            now,
        )
        .map_err(|e| store_msg_err(&e))
    }

    pub fn events_since(
        &self,
        expected_generation: &str,
        after_seq: u64,
        limit: usize,
    ) -> Result<Vec<OrchestrationEvent>, OrchestrationError> {
        if expected_generation != self.generation {
            return Err(OrchestrationError::new(
                ErrorCode::ProfileChanged,
                false,
                "orch.error.profileChanged",
            ));
        }
        let min_seq: Option<i64> = self
            .conn
            .query_row("SELECT MIN(seq) FROM events", [], |r| r.get(0))
            .map_err(|e| store_err("min event seq failed", e))?;
        if let Some(min_s) = min_seq {
            if after_seq > i64::MAX as u64
                || (after_seq > 0 && after_seq.saturating_add(1) < min_s as u64)
            {
                return Err(OrchestrationError::new(
                    ErrorCode::ResyncRequired,
                    true,
                    "orch.error.resyncRequired",
                ));
            }
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT seq, generation, run_id, entity_id, revision, event_type, projection_json, created_at
                 FROM events WHERE seq > ?1 AND generation=?3 ORDER BY seq ASC LIMIT ?2",
            )
            .map_err(|e| store_err("prepare events_since failed", e))?;
        let rows = stmt
            .query_map(
                params![
                    after_seq as i64,
                    limit.clamp(1, 500) as i64,
                    expected_generation
                ],
                |r| {
                    let raw: String = r.get(6)?;
                    let projection: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                    let seq: i64 = r.get(0)?;
                    let rev: i64 = r.get(4)?;
                    Ok(OrchestrationEvent {
                        seq: seq.to_string(),
                        generation: r.get(1)?,
                        run_id: r.get(2)?,
                        entity_id: r.get(3)?,
                        revision: rev.to_string(),
                        event_type: r.get(5)?,
                        projection,
                        created_at_ms: r.get(7)?,
                    })
                },
            )
            .map_err(|e| store_err("query events_since failed", e))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| store_err("read projection", e))?;
        Ok(rows)
    }

    /// Keep private events in the result sequence without exposing their payload
    /// or identity. The marker survives deletion of the approval row; the SQL
    /// fallback covers old events that predate the marker.
    pub(super) fn redact_main_only_events(
        &self,
        events: &mut [OrchestrationEvent],
    ) -> Result<(), OrchestrationError> {
        for event in events {
            let private = is_main_only_event(event)
                || (event.event_type.starts_with("approval.")
                    && self.conn.query_row(
                        "SELECT EXISTS(SELECT 1 FROM approvals WHERE id=?1 AND command IN ('db.describe_table','document.edit','notes.write'))",
                        [&event.entity_id], |r| r.get::<_, bool>(0),
                    ).map_err(|e| store_err("verify approval event audience", e))?);
            if private {
                event.event_type = "projection.invalidated".into();
                event.entity_id.clear();
                event.run_id = None;
                event.projection = Value::Null;
                event.revision = "0".into();
            }
        }
        Ok(())
    }

    pub fn build_snapshot(
        &self,
        subscription_id: String,
    ) -> Result<SubscriptionSnapshot, OrchestrationError> {
        self.build_snapshot_for_window(subscription_id, "", false)
    }

    pub(super) fn build_snapshot_for_window(
        &self,
        subscription_id: String,
        window_label: &str,
        allow_main_private: bool,
    ) -> Result<SubscriptionSnapshot, OrchestrationError> {
        let watermark = self.watermark_seq().map_err(|e| store_msg_err(&e))?;
        let runs = self.list_runs_json()?;
        let mut tasks = self.list_tasks_json(None)?;
        let annotations = self.project_reviews(&mut tasks)?;
        let approvals = self.list_approvals_for_window(
            allow_main_private
                && window_label == "main"
                && !self.conn.is_readonly("main").unwrap_or(true),
        )?;
        let questions = self.list_questions_json()?;
        let active_slots = self.active_slot_count()?;
        let acp_peer = if allow_main_private
            && window_label == "main"
            && !self.conn.is_readonly("main").unwrap_or(true)
        {
            super::delegate_plan::project(self, &mut tasks);
            #[cfg(target_os = "linux")]
            self.project_interruptions(&mut tasks)?;
            #[cfg(target_os = "linux")]
            self.project_resident_permissions(&mut tasks)?;
            #[cfg(target_os = "linux")]
            super::managed_pty::exit_record::project(self, &mut tasks)?;
            #[cfg(any(windows, target_os = "macos"))]
            super::acp_peer::text_plan::project(self, &mut tasks);
            let configured = super::acp_peer::Pin::configured().ok();
            #[cfg(target_os = "linux")]
            if configured.as_ref().is_some_and(|pin| pin.linux_text()) {
                super::acp_peer::text_plan::project(self, &mut tasks);
            }
            configured.map(|pin| pin.preview())
        } else {
            None
        };
        Ok(SubscriptionSnapshot {
            subscription_id,
            window_label: window_label.to_owned(),
            annotations,
            capabilities: vec![
                "run.plan".into(),
                "run.approve".into(),
                "plan-review".into(),
                "diff-review".into(),
                "usage-ledger".into(),
                "usage.import.progress".into(),
                "usage.import.source".into(),
                "usage.calendar".into(),
                "billing.subscription".into(),
                "billing.comparisonScan".into(),
                "billing.subscriptionInbox".into(),
                "billing.inbox".into(),
                "billing.delivery".into(),
                "billing.settlement".into(),
                "billing.boundary".into(),
                "billing.turnBoundary".into(),
                "billing.sourceBoundary".into(),
                "billing.sharedBoundary".into(),
                "billing.triggerBoundary".into(),
                "billing.periodScan".into(),
                "billing.periodWindows".into(),
                "billing.independentPeriods".into(),
                "billing.independentLimit".into(),
                "billing.restrictedRenewal".into(),
                "billing.restrictedContinuation".into(),
                "billing.restrictedGroup".into(),
                "billing.restrictedSubset".into(),
                "billing.restrictedUnused".into(),
                "billing.restrictedInactive".into(),
                "billing.restrictedMixed".into(),
                "billing.restrictedLapsed".into(),
                "billing.restrictedExpiredPayers".into(),
                "billing.restrictedExpiredRoster".into(),
                "billing.periodRollover".into(),
                "billing.accountRollover".into(),
                "billing.accountRunsRollover".into(),
                "billing.accountProjectsRollover".into(),
                #[cfg(target_os = "linux")]
                "billing.accountProjectRotations".into(),
                #[cfg(target_os = "linux")]
                "billing.accountSharedCycles".into(),
                "p3.controls".into(),
                "run.tools".into(),
                #[cfg(unix)]
                "fs.list".into(),
                #[cfg(unix)]
                "git.list_branches".into(),
                #[cfg(unix)]
                "document.proposals".into(),
                #[cfg(unix)]
                "document.expiry".into(),
                "artifact.retirement".into(),
                "worktree.recovery".into(),
                #[cfg(target_os = "linux")]
                "worktree.input".into(),
                #[cfg(target_os = "linux")]
                "worktree.setup".into(),
                #[cfg(unix)]
                "worktree.retained".into(),
                #[cfg(unix)]
                "worktree.retainedTree".into(),
                #[cfg(unix)]
                "worktree.retainedIndex".into(),
                #[cfg(unix)]
                "worktree.retainedIndexV3".into(),
                #[cfg(unix)]
                "worktree.retainedIndexV4".into(),
                #[cfg(unix)]
                "worktree.stageRecovery".into(),
                #[cfg(unix)]
                "worktree.conflictRecovery".into(),
                #[cfg(unix)]
                "worktree.copyReconciliation".into(),
                #[cfg(unix)]
                "worktree.retainedConflicts".into(),
                #[cfg(unix)]
                "worktree.registration".into(),
                #[cfg(unix)]
                "worktree.unregistered".into(),
                "model.artifacts".into(),
                #[cfg(any(all(windows, target_arch = "x86_64"), target_os = "macos"))]
                "acp.document".into(),
                #[cfg(any(all(windows, target_arch = "x86_64"), target_os = "macos"))]
                "acp.textOutput".into(),
                #[cfg(any(all(windows, target_arch = "x86_64"), target_os = "macos"))]
                "acp.textFollowup".into(),
                #[cfg(any(all(windows, target_arch = "x86_64"), target_os = "macos"))]
                "acp.contextFollowup".into(),
                #[cfg(any(all(windows, target_arch = "x86_64"), target_os = "macos"))]
                "acp.workspaceSnapshot".into(),
                #[cfg(target_os = "linux")]
                "local.inspect".into(),
                #[cfg(target_os = "linux")]
                "provider.accounts".into(),
                #[cfg(target_os = "linux")]
                "provider.nextWindow".into(),
                #[cfg(target_os = "linux")]
                "provider.accountEvidence".into(),
                #[cfg(target_os = "linux")]
                "model.review".into(),
                #[cfg(target_os = "linux")]
                "model.responses".into(),
                "model.responsesJson".into(),
                #[cfg(target_os = "linux")]
                "model.gemini".into(),
                #[cfg(target_os = "linux")]
                "acp.cancel".into(),
                #[cfg(target_os = "linux")]
                "acp.interrupt".into(),
                #[cfg(target_os = "linux")]
                "delegate.plan".into(),
                #[cfg(target_os = "linux")]
                "delegate.status".into(),
                #[cfg(target_os = "linux")]
                "delegate.subCoordinator".into(),
                #[cfg(target_os = "linux")]
                "delegate.additionalCoordinator".into(),
            ]
            .into_iter()
            .chain(super::acp_peer::offline_capabilities(acp_peer.as_ref()))
            .chain(
                (allow_main_private
                    && window_label == "main"
                    && !self.conn.is_readonly("main").unwrap_or(true))
                .then(|| {
                    [
                        #[cfg(target_os = "linux")]
                        "delegate.alternateCoordinator".to_owned(),
                        #[cfg(target_os = "linux")]
                        "delegate.settledLeaf".to_owned(),
                        #[cfg(target_os = "linux")]
                        "delegate.closedBranch".to_owned(),
                        #[cfg(target_os = "linux")]
                        "model.geminiDialog".to_owned(),
                        "billing.deliveryPickup".to_owned(),
                        "usage.dispatchAttribution".to_owned(),
                        #[cfg(any(all(windows, target_arch = "x86_64"), target_os = "macos"))]
                        "acp.turnDocument".to_owned(),
                        #[cfg(any(all(windows, target_arch = "x86_64"), target_os = "macos"))]
                        "acp.turnDocumentSeries".to_owned(),
                        #[cfg(any(all(windows, target_arch = "x86_64"), target_os = "macos"))]
                        "acp.turnWorkspace".to_owned(),
                        "pr.checks".to_owned(),
                        "pr.refresh".to_owned(),
                        "pr.feedback".to_owned(),
                        "pr.actionsTail".to_owned(),
                    ]
                })
                .into_iter()
                .flatten(),
            )
            .collect(),
            generation: self.generation.clone(),
            watermark_seq: watermark.to_string(),
            runs,
            tasks,
            approvals,
            questions,
            settings: json!({
                "maxConcurrentSlots": self.max_concurrent_slots,
                "activeSlots": active_slots,
                "ptyPresets":if allow_main_private && window_label=="main" && !self.conn.is_readonly("main").unwrap_or(true){
                    super::pty_catalog::projection()
                }else{Vec::new()},
                "publicLinks":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::FOLLOW),
                "publicDocuments":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::SNAPSHOT),
                "localChat":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::CHAT),
                "publicProfiles":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::PUBLIC_PROFILES),
                "publicProfile":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::PUBLIC_PROFILE),
                "workbookDifferences":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::CELL_DIFFERENCES),
                "publicWordTable":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::WORD_TABLE),
                "publicWorkbook":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::CELLS),
                "publicNotes":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::NOTE_READ),
                "publicHeader":allow_main_private && window_label=="main" && !self.conn.is_readonly("main").unwrap_or(true)
                    && super::worker_sessions::workspace::header_available(),
                "publicHeaders":allow_main_private && window_label=="main" && !self.conn.is_readonly("main").unwrap_or(true)
                    && super::worker_sessions::workspace::header_available(),
                "headerNavigation":allow_main_private && window_label=="main" && !self.conn.is_readonly("main").unwrap_or(true)
                    && super::worker_sessions::workspace::header_available(),
                "headerDiscovery":allow_main_private && window_label=="main" && !self.conn.is_readonly("main").unwrap_or(true)
                    && super::worker_sessions::workspace::header_available(),
                "publicRename":allow_main_private && window_label=="main" && !self.conn.is_readonly("main").unwrap_or(true)
                    && super::worker_sessions::workspace::header_available(),
                "debugCStep":allow_main_private && window_label=="main" && !self.conn.is_readonly("main").unwrap_or(true)
                    && super::worker_sessions::workspace::debug_available(),
                "debugCSteps":allow_main_private && window_label=="main" && !self.conn.is_readonly("main").unwrap_or(true)
                    && super::worker_sessions::workspace::debug_available(),
                "workspaceActions":if allow_main_private && window_label=="main" && !self.conn.is_readonly("main").unwrap_or(true) {
                    super::worker_sessions::workspace_actions()
                }else{Vec::new()},
                "objectSize":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::OBJECT_SIZE),
                "objectList":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::OBJECT_LIST),
                "objectVerify":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::OBJECT_VERIFY),
                "objectFields":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::OBJECT_FIELDS),
                "sshHealth":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::TUNNEL_HEALTH),
                "sshRevision":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::REVISION),
                "sftpVerify":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::SFTP_VERIFY),
                "sftpText":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::SFTP_TEXT),
                "sftpRelease":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::SFTP_RELEASE),
                "postgresMetadata":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::ACTION),
                "postgresIndexes":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::PG_INDEXES),
                "postgresForeignKey":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::PG_FOREIGN_KEY),
                "mysqlMetadata":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::MYSQL),
                "mysqlIndexes":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::MYSQL_INDEXES),
                "hbaseFlag":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::HBASE_GET),
                "redisKeys":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::REDIS_KEYS),
                "redisSetMembers":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::REDIS_SET_MEMBERS),
                "redisHashFlags":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::REDIS_HASH_FLAGS),
                "redisCounters":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::REDIS_COUNTERS),
                "redisFlag":allow_main_private && window_label=="main"
                    && !self.conn.is_readonly("main").unwrap_or(true) && super::worker_sessions::configured(super::worker_sessions::REDIS_GET),
                "acpV2Peer":acp_peer
            }),
        })
    }

    pub fn list_runs_json(&self) -> Result<Value, OrchestrationError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, project_id, base_ref, objective, lead_agent, policy_version, state, created_at,
                 (SELECT json_object('id',h.id,'targetDir',h.target,'expires',h.expires,'direction',h.direction,'deviceId',h.device,
                   'state',CASE WHEN h.state='pending' AND h.expires<=?2 THEN 'expired' ELSE h.state END)
                  FROM mobile_handovers h WHERE h.generation=?1 AND h.run_id=runs.id
                  ORDER BY created DESC,rowid DESC LIMIT 1)
                 FROM runs ORDER BY created_at DESC",
            )
            .map_err(|e| store_err("list runs prepare failed", e))?;
        let items: Vec<Value> = stmt
            .query_map(rusqlite::params![self.generation(),super::store::now_ms()], |r| {
                let handover:Option<String>=r.get(8)?;
                Ok(json!({
                    "mobileHandover":handover.and_then(|s|serde_json::from_str::<Value>(&s).ok()),
                    "id": r.get::<_, String>(0)?,
                    "projectId": r.get::<_, String>(1)?,
                    "baseRef": r.get::<_, String>(2)?,
                    "objective": r.get::<_, String>(3)?,
                    "leadAgent": r.get::<_, String>(4)?,
                    "policyVersion": r.get::<_, String>(5)?,
                    "state": r.get::<_, String>(6)?,
                    "createdAtMs": r.get::<_, i64>(7)?
                }))
            })
            .map_err(|e| store_err("list runs query failed", e))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| store_err("read projection", e))?;
        Ok(Value::Array(items))
    }

    pub fn list_tasks_json(&self, run_id: Option<&str>) -> Result<Value, OrchestrationError> {
        let sql = "SELECT t.id, t.run_id, t.parent_task_id, t.title, t.agent_id, t.branch, t.state, t.active_dispatch_id,
             t.attempt_count, t.retry_failure_streak,
             CASE WHEN json_type(t.spec_json,'$.cancelledBy') IS NOT NULL OR
                       (t.state='cancelled' AND COALESCE(json_extract(t.spec_json,'$.planOnly'),0)=1
                        AND (t.agent_id!='Taomni Built-in' OR t.attempt_count=0))
                  THEN 'PLAN_CANCELLED_UNAPPROVED' ELSE t.failure_reason END, t.progress_note, t.revision, t.created_at, t.updated_at,
             (SELECT operation_id FROM effects WHERE task_id=t.id AND state='unknown' ORDER BY created_at LIMIT 1),
             json_type(t.spec_json,'$.cancelledBy') IS NOT NULL
               OR (COALESCE(json_extract(t.spec_json,'$.planOnly'),0)=1 AND (t.agent_id!='Taomni Built-in' OR t.attempt_count=0))
               OR EXISTS(SELECT 1 FROM worktrees WHERE task_id=t.id AND quarantined=1)
               OR EXISTS(SELECT 1 FROM dispatches WHERE task_id=t.id AND state IN ('active','starting','stopping','fenced'))
               OR EXISTS(SELECT 1 FROM effects WHERE task_id=t.id AND state IN ('confirmed','unknown','prepared','dispatched'))
               OR EXISTS(SELECT 1 FROM task_deps td JOIN tasks dep ON dep.id=td.depends_on_task_id WHERE td.task_id=t.id AND dep.state!='completed'),
             t.requested_scope_json, (SELECT json_group_array(depends_on_task_id) FROM task_deps WHERE task_id=t.id),
             d.slot_held, d.state,
             COALESCE((SELECT base_commit FROM worktrees w WHERE w.task_id=t.id ORDER BY w.created_at DESC, w.rowid DESC LIMIT 1),
                      (SELECT base_commit FROM inspection_pins p WHERE p.run_id=t.run_id)),
             COALESCE(json_extract(t.spec_json, '$.planOnly'), 0),
             (SELECT json_object(
                 'handoffId', h.id,
                 'sourceTaskId', h.source_task_id,
                 'recipient', h.target_thread,
                 'deliveryId', h.delivery_id,
                 'deliveryState', h.delivery_state,
                 'previewHash', json_extract(h.allowed_item_ids_json, '$.previewHash'),
                 'fields', json(COALESCE((SELECT json_group_array(json_extract(value, '$.itemId')) FROM json_each(json_extract(h.allowed_item_ids_json, '$.selectedItems'))), '[]')),
                 'omittedCount', COALESCE(json_array_length(h.omitted_ranges_json), 0)
              ) FROM handoffs h WHERE h.source_task_id = t.id ORDER BY h.updated_at DESC LIMIT 1),
             (SELECT race_id FROM races WHERE race_id=json_extract(t.spec_json,'$.raceId')
                 AND run_id=t.run_id AND winner_task_id IS NULL),
             CASE WHEN d.slot_held=1 AND d.state='active' AND EXISTS(
                 SELECT 1 FROM sessions s WHERE s.dispatch_id=d.id AND s.context_generation=d.epoch
                    AND s.foreground_state='waiting_background' AND s.liveness='live'
             ) THEN (SELECT projection_json FROM events WHERE entity_id=d.id
                    AND generation=?2 AND revision=d.epoch AND event_type='dispatch.acp_background'
                    ORDER BY seq DESC LIMIT 1) END
             FROM tasks t LEFT JOIN dispatches d ON d.id=t.active_dispatch_id
             WHERE ?1 IS NULL OR t.run_id = ?1 ORDER BY t.created_at DESC, t.rowid";
        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| store_err("list tasks prepare failed", e))?;
        let map_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<Value> {
            let rev: i64 = r.get(12)?;
            let plan_only: i64 = r.get(22)?;
            let handoff_raw: Option<String> = r.get(23)?;
            let handoff: Value = handoff_raw
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or(Value::Null);
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "runId": r.get::<_, String>(1)?,
                "parentTaskId": r.get::<_, Option<String>>(2)?,
                "title": r.get::<_, String>(3)?,
                "agentId": r.get::<_, String>(4)?,
                "branch": r.get::<_, String>(5)?,
                "state": r.get::<_, String>(6)?,
                "activeDispatchId": r.get::<_, Option<String>>(7)?,
                "requestedScope": serde_json::from_str::<Vec<String>>(&r.get::<_, String>(17)?).unwrap_or_default(),
                "dependsOn": serde_json::from_str::<Vec<String>>(&r.get::<_, String>(18)?).unwrap_or_default(),
                "slotHeld": r.get::<_, Option<bool>>(19)?,
                "dispatchState": r.get::<_, Option<String>>(20)?,
                "baseCommit": r.get::<_, Option<String>>(21)?,
                "planOnly": plan_only != 0,
                "handoff": handoff,
                "openRaceId": r.get::<_,Option<String>>(24)?,
                "acpBackground":r.get::<_,Option<String>>(25)?.and_then(|raw|
                    serde_json::from_str::<super::adapters::AcpActivity>(&raw).ok()),
                "attemptCount": r.get::<_, i64>(8)?,
                "retryFailureStreak": r.get::<_, i64>(9)?,
                "failureReason": r.get::<_, Option<String>>(10)?,
                "progressNote": r.get::<_, Option<String>>(11)?,
                "revision": rev.to_string(),
                "createdAtMs": r.get::<_, i64>(13)?,
                "updatedAtMs": r.get::<_, i64>(14)?,
                "operationId": r.get::<_,Option<String>>(15)?,
                "retryBlocked":r.get::<_,bool>(16)?
            }))
        };
        let items = stmt
            .query_map(params![run_id, self.generation()], map_row)
            .map_err(|e| store_err("list tasks", e))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| store_err("read task", e))?;
        Ok(Value::Array(items))
    }

    /// Generic observers never receive main-window-only approval details.
    pub fn list_approvals_json(&self) -> Result<Value, OrchestrationError> {
        self.list_approvals_for_window(false)
    }

    fn list_approvals_for_window(&self, main: bool) -> Result<Value, OrchestrationError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, run_id, task_id, dispatch_id, target_id, version, state, person_only,
                 owner_label, owner_revision, expires_at, preview_json, preview_hash, decision, reason, created_at
                 FROM approvals WHERE ?1 OR COALESCE(command,'') NOT IN ('db.describe_table','document.edit','notes.write') ORDER BY created_at DESC",
            )
            .map_err(|e| store_err("list approvals prepare failed", e))?;
        let items: Vec<Value> = stmt
            .query_map([main], |r| {
                let raw: String = r.get(11)?;
                let preview: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                let version: i64 = r.get(5)?;
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "runId": r.get::<_, String>(1)?,
                    "taskId": r.get::<_, String>(2)?,
                    "dispatchId": r.get::<_, String>(3)?,
                    "targetId": r.get::<_, String>(4)?,
                    "revision": version.to_string(),
                    "state": r.get::<_, String>(6)?,
                    "personOnly": r.get::<_, i64>(7)? != 0,
                    "ownerLabel": r.get::<_, String>(8)?,
                    "ownerRevision": r.get::<_, i64>(9)?,
                    "expiresAtMs": r.get::<_, Option<i64>>(10)?,
                    "preview": preview,
                    "previewHash": r.get::<_, String>(12)?,
                    "decision": r.get::<_, Option<String>>(13)?,
                    "reason": r.get::<_, Option<String>>(14)?,
                    "createdAtMs": r.get::<_, i64>(15)?
                }))
            })
            .map_err(|e| store_err("list approvals query failed", e))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| store_err("read projection", e))?;
        Ok(Value::Array(items))
    }

    pub fn list_questions_json(&self) -> Result<Value, OrchestrationError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, dispatch_id, body, allowed_responders_json, deadline_at, answer_body, status, revision, created_at
                 FROM questions ORDER BY created_at DESC",
            )
            .map_err(|e| store_err("list questions prepare failed", e))?;
        let items: Vec<Value> = stmt
            .query_map([], |r| {
                let rev: i64 = r.get(7)?;
                let responders_raw: String = r.get(3)?;
                let responders: Value = serde_json::from_str(&responders_raw).unwrap_or(json!([]));
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "dispatchId": r.get::<_, String>(1)?,
                    "body": r.get::<_, String>(2)?,
                    "allowedResponders": responders,
                    "deadlineAtMs": r.get::<_, Option<i64>>(4)?,
                    "answerBody": r.get::<_, Option<String>>(5)?,
                    "status": r.get::<_, String>(6)?,
                    "revision": rev.to_string(),
                    "createdAtMs": r.get::<_, i64>(8)?
                }))
            })
            .map_err(|e| store_err("list questions query failed", e))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| store_err("read projection", e))?;
        Ok(Value::Array(items))
    }
}
