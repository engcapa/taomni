//! Persist only bounded category counts for the current ACP actor. No
//! provider text or child identifiers are included in workspace projections.
use super::{
    adapters::AcpActivity,
    contract::{ErrorCode, OrchestrationError},
    scheduler::{store_err, store_msg_err},
    store::OrchestrationStore,
};
use rusqlite::params;
#[cfg(target_os = "linux")]
#[path = "acp_tree_summary.rs"]
mod tree_summary;
#[cfg(target_os = "linux")]
pub(super) use tree_summary::{AcpTreeArchive, AcpTreeSummary};
#[cfg(target_os = "linux")]
#[path = "acp_fenced.rs"]
mod fenced;
#[cfg(target_os = "linux")]
#[path = "acp_interrupt_log.rs"]
mod interrupt_log;

impl OrchestrationStore {
    pub(super) fn record_acp_activity(
        &self,
        dispatch: &str,
        epoch: i64,
        session: &str,
        activity: Option<AcpActivity>,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let stale = || {
            OrchestrationError::new(
                ErrorCode::StaleRevision,
                false,
                "orch.error.staleActorEvent",
            )
        };
        if let Some(progress) = activity {
            let count = u64::from(progress.terminals)
                + u64::from(progress.tool_calls)
                + u64::from(progress.subagents)
                + u64::from(progress.other);
            if count > 1024 || progress.reported != (count > 0) {
                return Err(stale());
            }
        }
        let state = if activity.is_some() {
            "waiting_background"
        } else {
            "running"
        };
        let run:String=self.conn.query_row(
            "SELECT t.run_id FROM dispatches d JOIN tasks t ON t.active_dispatch_id=d.id AND d.task_id=t.id
             WHERE d.id=?1 AND d.epoch=?2 AND d.slot_held=1 AND d.fenced_at IS NULL
             AND d.state IN ('starting','active','stopping') AND
                (lower(trim(t.agent_id))='acp-v2' OR lower(trim(t.agent_id)) LIKE 'acp-v2:%')",
            params![dispatch,epoch],|r|r.get(0)).map_err(|_|stale())?;
        let changed=self.conn.execute(
            "UPDATE sessions SET foreground_state=?4,updated_at=?5
             WHERE dispatch_id=?1 AND context_generation=?2 AND native_session_ref=?3
              AND provider='acp' AND liveness='live' AND foreground_state IN ('running','waiting_background')",
            params![dispatch,epoch,session,state,now]
        ).map_err(|e|store_err("record ACP background snapshot",e))?;
        if changed != 1 {
            return Err(stale());
        }
        self.append_event(
            Some(&run),
            dispatch,
            epoch,
            "dispatch.acp_background",
            &serde_json::json!(activity),
            now,
        )
        .map_err(|e| store_msg_err(&e))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::contract::{CreateRunParams, CreateTaskParams};
    use serde_json::json;

    #[test]
    fn r115_background_evidence_is_bound_to_live_actor_and_holds_slot() {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let (run, _) = s
            .create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: "p".into(),
                    base_ref: "main".into(),
                    objective: "track".into(),
                    lead_agent: "acp-v2".into(),
                    policy_ref: None,
                },
                100,
            )
            .unwrap();
        s.create_task(
            &CreateTaskParams {
                run_id: run.clone(),
                title: "task".into(),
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
        let claim = s.claim_next(102).unwrap().unwrap();
        let id = &claim.dispatch_id;
        s.mark_dispatch_active(id, 103).unwrap();
        s.conn.execute("INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,
            workspace_identity,context_generation,foreground_state,updated_at)
            VALUES('s',?1,'acp','2','fixture','native','tree',?2,'running',103)",
            params![id,claim.epoch]).unwrap();
        let activity = Some(AcpActivity {
            reported: true,
            terminals: 2,
            ..Default::default()
        });
        for (epoch, sid) in [(claim.epoch, "crossed"), (claim.epoch + 1, "native")] {
            assert!(
                s.record_acp_activity(id, epoch, sid, activity, 104)
                    .is_err()
            );
        }
        s.record_acp_activity(id, claim.epoch, "native", activity, 105)
            .unwrap();
        let tasks = s.list_tasks_json(Some(&run)).unwrap();
        assert_eq!(tasks[0]["slotHeld"], true);
        assert_eq!(tasks[0]["acpBackground"], json!(activity));
        assert!(!tasks.to_string().contains("native"));
        s.record_acp_activity(id, claim.epoch, "native", Some(AcpActivity::default()), 106)
            .unwrap();
        assert_eq!(
            s.list_tasks_json(None).unwrap()[0]["acpBackground"]["reported"],
            false
        );
        assert!(s.on_provider_idle(id, 107).is_err());
        s.record_acp_activity(id, claim.epoch, "native", None, 108)
            .unwrap();
        assert!(s.list_tasks_json(None).unwrap()[0]["acpBackground"].is_null());
        s.on_provider_idle(id, 109).unwrap();
        assert_eq!(s.list_tasks_json(None).unwrap()[0]["slotHeld"], false);
        assert!(
            s.record_acp_activity(id, claim.epoch, "native", activity, 110)
                .is_err()
        );
    }
}
