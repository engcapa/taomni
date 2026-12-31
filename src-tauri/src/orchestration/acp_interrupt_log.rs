//! Reconstruct the latest attempt from the durable intent and authoritative
//! process records. Observing a sent control frame cannot settle a task.
use super::*;
use rusqlite::OptionalExtension;
use serde_json::Value;

type Result<T> = std::result::Result<T, OrchestrationError>;

struct Latest {
    dispatch: String,
    epoch: i64,
    phase: &'static str,
    operation: Option<String>,
}

impl OrchestrationStore {
    pub(in crate::orchestration) fn record_acp_foreground(
        &self,
        dispatch: &str,
        epoch: i64,
        session: &str,
        now: i64,
    ) -> Result<()> {
        let run:Option<String>=self.conn.query_row(
            "SELECT t.run_id FROM dispatches d JOIN tasks t ON t.active_dispatch_id=d.id AND d.task_id=t.id
             JOIN sessions s ON s.id='sess-'||d.id AND s.dispatch_id=d.id
             WHERE d.id=?1 AND d.epoch=?2 AND d.slot_held=1 AND d.fenced_at IS NULL
               AND d.state IN ('starting','active') AND s.context_generation=d.epoch AND s.provider='acp'
               AND s.native_session_ref=?3 AND s.liveness='live' AND s.foreground_state='running'
               AND (lower(trim(t.agent_id))='acp-v2' OR lower(trim(t.agent_id)) LIKE 'acp-v2:%')",
             params![dispatch,epoch,session],|r|r.get(0)).optional()
             .map_err(|e|store_err("identify ACP foreground",e))?;
        if let Some(run) = run {
            self.append_event(
                Some(&run),
                dispatch,
                epoch,
                "dispatch.acp_foreground",
                &Value::Null,
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        }
        Ok(())
    }

    fn latest_interrupt(&self, task: &str) -> Result<Option<Latest>> {
        let mut stmt=self.conn.prepare_cached(
            "SELECT d.id,d.epoch,
              (r.state='active' AND t.state='running' AND t.active_dispatch_id=d.id
               AND d.state='active' AND d.fenced_at IS NULL AND d.slot_held=1
               AND s.foreground_state='running' AND s.liveness='live'
               AND EXISTS(SELECT 1 FROM events e WHERE e.generation=?2 AND e.run_id=t.run_id
                  AND e.entity_id=d.id AND e.revision=d.epoch AND e.event_type='dispatch.acp_foreground')
               AND NOT EXISTS(SELECT 1 FROM approvals WHERE dispatch_id=d.id AND state IN ('open','allowed')
                   AND consumed_at IS NULL)
               AND NOT EXISTS(SELECT 1 FROM questions WHERE dispatch_id=d.id AND status='open')),
              (d.state='settled' AND d.slot_held=0 AND d.outcome='cancelled'
               AND t.state='cancelled' AND t.failure_reason='INTERRUPTED'
               AND s.foreground_state='cancelled' AND s.liveness='exited_reclaimed'),
              (d.state='active' AND s.foreground_state='idle' AND s.liveness='live'),
              (SELECT projection_json FROM events e WHERE e.generation=?2 AND e.run_id=t.run_id
                  AND e.entity_id=d.id AND e.revision=d.epoch AND e.event_type='dispatch.acp_interrupt'
                  ORDER BY seq DESC LIMIT 1)
             FROM tasks t JOIN runs r ON r.id=t.run_id
              JOIN dispatches d ON d.task_id=t.id AND d.attempt_seq=t.attempt_count AND d.agent_id=t.agent_id
              JOIN sessions s ON s.dispatch_id=d.id AND s.context_generation=d.epoch AND s.provider='acp'
                   AND s.id='sess-'||d.id
             WHERE t.id=?1 AND t.parent_task_id IS NULL AND r.coordinator_principal='desktop-human'
               AND (lower(trim(t.agent_id))='acp-v2' OR lower(trim(t.agent_id)) LIKE 'acp-v2:%')
               AND json_array_length(t.requested_scope_json)=1
               AND json_extract(t.requested_scope_json,'$[0]')='worktree:read'"
        ).map_err(|e|store_err("prepare current ACP interruption",e))?;
        let Some((dispatch, epoch, live, stopped, idle, raw)) = stmt
            .query_row(params![task, self.generation()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<bool>>(2)?.unwrap_or(false),
                    r.get::<_, Option<bool>>(3)?.unwrap_or(false),
                    r.get::<_, Option<bool>>(4)?.unwrap_or(false),
                    r.get::<_, Option<String>>(5)?,
                ))
            })
            .optional()
            .map_err(|e| store_err("read current ACP interruption", e))?
        else {
            return Ok(None);
        };
        let receipt: Option<Value> = raw.as_ref().and_then(|s| serde_json::from_str(s).ok());
        let operation = receipt
            .as_ref()
            .and_then(|v| v["operationId"].as_str())
            .map(str::to_owned);
        let status = receipt.as_ref().and_then(|v| v["status"].as_str());
        let phase = match (raw.is_some(), status) {
            (false, _) if live => "available",
            (false, _) => return Ok(None),
            (true, _) if stopped => "stopped",
            (true, _) if idle => "idle",
            (true, Some("requested")) if live => "requested",
            (true, Some("sent")) if live => "sent",
            _ => "unconfirmed",
        };
        Ok(Some(Latest {
            dispatch,
            epoch,
            phase,
            operation,
        }))
    }

    pub(in crate::orchestration) fn interrupt_permitted(
        &self,
        task: &str,
        dispatch: &str,
        epoch: i64,
        queued: Option<&str>,
    ) -> Result<bool> {
        Ok(self.latest_interrupt(task)?.is_some_and(|item| {
            item.dispatch == dispatch
                && item.epoch == epoch
                && match queued {
                    Some(id) => item.phase == "requested" && item.operation.as_deref() == Some(id),
                    None => item.phase == "available",
                }
        }))
    }

    pub(in crate::orchestration) fn project_interruptions(&self, tasks: &mut Value) -> Result<()> {
        let Some(rows) = tasks.as_array_mut() else {
            return Ok(());
        };
        for task in rows {
            if task["agentId"]
                .as_str()
                .is_some_and(crate::orchestration::acp_peer::requested)
                && let Some(id) = task["id"].as_str()
            {
                if task["dispatchState"] == "fenced" || task["failureReason"] == "EXIT_UNVERIFIED" {
                    let latest = self.latest_interrupt(id)?;
                    let history = self.acp_last_background(task);
                    if latest.is_some() {
                        task["acpInterruption"] = Value::String("unconfirmed".into());
                    }
                    // A fenced dispatch is unverified even if a changed epoch
                    // prevents joining any of its original recovery events.
                    task["acpRecovery"] = Value::String("unverified".into());
                    if let Some(summary) = history {
                        task["acpLastBackground"] = summary;
                    }
                    continue;
                }
                let recovery = self.acp_recovery_status(id)?;
                let held = task["acpBackground"].is_object() && task["slotHeld"] == true;
                let tree = if held && matches!(recovery, Some(("reconnected", _))) {
                    self.acp_recovered_tree(id)
                } else {
                    Ok(None)
                };
                if let Some(latest) = self.latest_interrupt(id)? {
                    task["acpInterruption"] = Value::String(latest.phase.into());
                }
                if let Some((phase, history)) = recovery {
                    task["acpRecovery"] = Value::String(phase.into());
                    match (tree, history) {
                        (Ok(None), Some(counts)) if held => {
                            task["acpRecoveredHistory"] = serde_json::json!(counts)
                        }
                        (Ok(Some(summary)), None) => {
                            task["acpRecoveredTree"] = serde_json::json!(summary)
                        }
                        (Err(_), _) | (Ok(Some(_)), Some(_)) => {
                            task["acpRecovery"] = Value::String("unverified".into())
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::{
        contract::{CreateRunParams, CreateTaskParams},
        scheduler::ClaimedDispatch,
    };
    use serde_json::json;

    fn seed(s: &mut OrchestrationStore) -> ClaimedDispatch {
        let (run, _) = s
            .create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: "root".into(),
                    base_ref: "main".into(),
                    objective: "review".into(),
                    lead_agent: "acp-v2".into(),
                    policy_ref: None,
                },
                100,
            )
            .unwrap();
        s.create_task(
            &CreateTaskParams {
                run_id: run,
                title: "check".into(),
                agent_id: "acp-v2".into(),
                parent_task_id: None,
                depends_on: vec![],
                spec: json!({}),
                requested_scope: vec!["worktree:read".into()],
                branch: None,
            },
            101,
        )
        .unwrap();
        let c = s.claim_next(102).unwrap().unwrap();
        s.mark_dispatch_active(&c.dispatch_id, 103).unwrap();
        s.conn.execute("INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,
            context_generation,foreground_state,liveness,updated_at) VALUES('sess-'||?1,?1,'acp','2','test','private-root','tree',?2,'running','live',103)",
            params![c.dispatch_id,c.epoch]).unwrap();
        assert!(phase(s, &c).is_null());
        s.record_acp_foreground(&c.dispatch_id, c.epoch + 1, "private-root", 104)
            .unwrap();
        s.record_acp_foreground(&c.dispatch_id, c.epoch, "other", 104)
            .unwrap();
        assert!(phase(s, &c).is_null());
        s.record_acp_foreground(&c.dispatch_id, c.epoch, "private-root", 104)
            .unwrap();
        c
    }
    fn record(s: &OrchestrationStore, c: &ClaimedDispatch, status: &str) {
        s.append_event(Some(&c.run_id),&c.dispatch_id,c.epoch,"dispatch.acp_interrupt",
            &json!({"operationId":"private-operation","ordinal":1,"kind":"foreground","status":status}),104).unwrap();
    }
    fn phase(s: &OrchestrationStore, c: &ClaimedDispatch) -> Value {
        let snap = s
            .build_snapshot_for_window("id".into(), "main", true)
            .unwrap();
        let view = &snap.tasks[0];
        assert_eq!(view["id"], c.task_id);
        assert!(!view.to_string().contains("private-"));
        view["acpInterruption"].clone()
    }

    #[test]
    fn r240_interruption_is_owner_only_and_a_durable_attempt_prevents_replay() {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let c = seed(&mut s);
        let permitted = |op| {
            s.interrupt_permitted(&c.task_id, &c.dispatch_id, c.epoch, op)
                .unwrap()
        };
        assert_eq!(phase(&s, &c), "available");
        assert!(permitted(None));
        assert!(!permitted(Some("private-operation")));
        assert!(
            !s.interrupt_permitted(&c.task_id, &c.dispatch_id, c.epoch + 1, None)
                .unwrap()
        );
        assert!(
            !s.interrupt_permitted(&c.task_id, "other", c.epoch, None)
                .unwrap()
        );
        s.conn
            .execute(
                "UPDATE tasks SET requested_scope_json='[\"worktree:read\",\"worktree:write\"]'",
                [],
            )
            .unwrap();
        assert!(!permitted(None));
        s.conn
            .execute(
                "UPDATE tasks SET requested_scope_json='[\"worktree:read\"]'",
                [],
            )
            .unwrap();
        s.conn
            .execute("UPDATE runs SET coordinator_principal='other'", [])
            .unwrap();
        assert!(!permitted(None));
        s.conn
            .execute("UPDATE runs SET coordinator_principal='desktop-human'", [])
            .unwrap();
        record(&s, &c, "requested");
        assert_eq!(phase(&s, &c), "requested");
        assert!(!permitted(None));
        assert!(!permitted(Some("other")));
        assert!(permitted(Some("private-operation")));
        for (window, allow) in [("main", false), ("detached", true), ("mobile", true)] {
            let snap = s
                .build_snapshot_for_window("id".into(), window, allow)
                .unwrap();
            assert!(snap.tasks[0].get("acpInterruption").is_none());
        }
        let mut events = s.events_since("g", 0, 100).unwrap();
        assert!(
            events
                .iter()
                .any(|e| e.event_type == "dispatch.acp_interrupt")
        );
        s.redact_main_only_events(&mut events).unwrap();
        assert!(
            events
                .iter()
                .all(|e| e.event_type != "dispatch.acp_interrupt"
                    && !e.projection.to_string().contains("private-operation"))
        );
        record(&s, &c, "sent");
        assert_eq!(phase(&s, &c), "sent");
        assert!(!permitted(None) && !permitted(Some("private-operation")));
        s.conn
            .execute("UPDATE sessions SET foreground_state='idle'", [])
            .unwrap();
        assert_eq!(phase(&s, &c), "idle");
        s.conn
            .execute("UPDATE sessions SET foreground_state='running'", [])
            .unwrap();
        record(&s, &c, "unconfirmed");
        assert_eq!(phase(&s, &c), "unconfirmed");
        assert!(!permitted(None));
        s.abandon_dispatch(&c.dispatch_id, 105).unwrap();
        assert_eq!(phase(&s, &c), "unconfirmed");
        assert_eq!(s.active_slot_count().unwrap(), 1);
        assert!(s.retry_task(&c.task_id, 106).is_err());
    }

    #[test]
    fn r240_only_the_current_interrupted_attempt_with_verified_exit_can_be_shown_as_stopped() {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let c = seed(&mut s);
        record(&s, &c, "requested");
        s.conn.execute("UPDATE tasks SET state='cancelled', active_dispatch_id=NULL, failure_reason='INTERRUPTED'",[]).unwrap();
        s.conn.execute("UPDATE dispatches SET state='settled',outcome='cancelled',slot_held=0,settled_at=105",[]).unwrap();
        assert_eq!(phase(&s, &c), "unconfirmed");
        s.conn
            .execute("UPDATE sessions SET foreground_state='cancelled'", [])
            .unwrap();
        assert_eq!(phase(&s, &c), "unconfirmed");
        s.conn
            .execute("UPDATE sessions SET liveness='exited_reclaimed'", [])
            .unwrap();
        assert_eq!(phase(&s, &c), "stopped");
        record(&s, &c, "sent");
        assert_eq!(phase(&s, &c), "stopped");
        s.conn
            .execute(
                "UPDATE sessions SET context_generation=context_generation+1",
                [],
            )
            .unwrap();
        assert!(phase(&s, &c).is_null());
        s.conn
            .execute(
                "UPDATE sessions SET context_generation=context_generation-1",
                [],
            )
            .unwrap();
        s.conn
            .execute("UPDATE tasks SET attempt_count=attempt_count+1", [])
            .unwrap();
        assert!(phase(&s, &c).is_null());
    }
}
