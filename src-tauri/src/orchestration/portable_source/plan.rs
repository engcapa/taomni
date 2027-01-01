//! Bind the plan receipts, DAG edges and promotion events. A human may
//! also create a generic task with arbitrary spec_json, so neither an
//! approvedBy field nor a phase label on its own is a plan receipt.
use super::*;

pub(super) struct Plan {
    pub run: String,
    pub analysis: String,
    pub base_oid: String,
    pub repo: String,
    pub write: bool,
    pub proof: String,
    pub now: i64,
    created_seq: i64,
    approved_seq: i64,
    approved_at: i64,
    scope: String,
}

pub(super) struct Phase {
    pub task: String,
    pub dispatch: String,
    pub claimed_at: i64,
    pub proof: String,
    claim_seq: i64,
}

pub(super) struct Settlement {
    pub seq: i64,
    pub at: i64,
    pub proof: String,
}

pub(super) fn approved(store: &OrchestrationStore, run: &str, now: i64) -> Result<Plan> {
    struct Approval {
        project: String,
        base: String,
        lead: String,
        planned: String,
        approved: String,
        tasks: String,
    }
    let (mut plan,decision)=one(store,
        "SELECT a.id,r.pinned_base_commit,r.pinned_repo_root,
                b.seq,e.seq,e.created_at,a.requested_scope_json,
                r.project_id,r.base_ref,r.lead_agent,p.args_hash,k.args_hash,
                json_array(r.created_at,p.request_id,k.request_id)
         FROM runs r JOIN idempotency_keys p ON p.generation=?2 AND p.entity_ref=r.id
            AND p.command='run.plan' AND p.state='committed' AND p.created_at=r.created_at
            AND p.principal_id='desktop:main:desktop-human' AND json_extract(p.receipt_json,'$.runId')=r.id
         JOIN tasks a ON a.id=json_extract(p.receipt_json,'$.taskId') AND a.run_id=r.id
         JOIN events b ON b.entity_id=r.id AND b.run_id=r.id AND b.generation=p.generation
            AND b.revision=1 AND b.event_type='run.created' AND b.created_at=r.created_at
         JOIN events e ON e.entity_id=r.id AND e.run_id=r.id AND e.generation=p.generation
            AND e.revision=2 AND e.event_type='run.approved' AND e.seq>b.seq
         JOIN idempotency_keys k ON k.generation=p.generation AND k.entity_ref=r.id
            AND k.command='run.approve' AND k.state='committed' AND k.created_at=e.created_at
            AND k.principal_id=p.principal_id AND json_extract(k.receipt_json,'$.runId')=r.id
            AND json_extract(k.receipt_json,'$.decision')='approve' AND json_extract(k.receipt_json,'$.affectedTasks')=3
         WHERE r.id=?1 AND r.state='active' AND r.coordinator_principal='desktop-human'
            AND r.lead_agent IN ('Claude Code','ACP · Gemini') AND r.created_at>0
            AND e.created_at BETWEEN r.created_at AND ?3
            AND json_extract(b.projection_json,'$.runId')=r.id
            AND json_extract(b.projection_json,'$.projectId')=r.project_id
            AND json_extract(b.projection_json,'$.baseRef')=r.base_ref
            AND json_extract(b.projection_json,'$.leadAgent')=r.lead_agent
            AND json_extract(b.projection_json,'$.objective')=r.objective
            AND json_extract(e.projection_json,'$.runId')=r.id
            AND json_extract(e.projection_json,'$.approvedBy')=r.coordinator_principal
            AND json_extract(e.projection_json,'$.projectId')=r.project_id
            AND json_extract(e.projection_json,'$.baseRef')=r.base_ref
            AND json_extract(e.projection_json,'$.pinnedBaseCommit')=r.pinned_base_commit
            AND json_extract(e.projection_json,'$.unlockedTaskCount')=3",
        params![run,store.generation(),now],
        |r|Ok((Plan{
            run:run.into(),analysis:r.get(0)?,base_oid:r.get(1)?,repo:r.get(2)?,
            created_seq:r.get(3)?,approved_seq:r.get(4)?,approved_at:r.get(5)?,
            scope:r.get(6)?,write:false,proof:String::new(),now,
        },Approval{project:r.get(7)?,base:r.get(8)?,lead:r.get(9)?,planned:r.get(10)?,approved:r.get(11)?,tasks:r.get(12)?}))
    )?;
    let scope: Value = serde_json::from_str(&plan.scope).map_err(|_| stale())?;
    plan.write = scope == json!(["worktree:read", "worktree:write"]);
    if (!plan.write && scope != json!(["worktree:read"]))
        || plan.repo.is_empty()
        || !hex_id(&plan.base_oid, 40)
        || !hex_id(&decision.planned, 64)
    {
        return Err(stale());
    }
    // Compare the actual narrow decision, not the original broader offer.
    let approval = json!({"runId":run,"decision":"approve","approvedScope":scope,
        "expectedProjectId":decision.project,"expectedBaseRef":decision.base});
    if digest(approval) != decision.approved {
        return Err(stale());
    }
    plan.proof = digest(json!([
        decision.planned,
        decision.approved,
        decision.tasks,
        decision.lead,
        plan.base_oid,
        plan.repo,
        plan.created_seq,
        plan.approved_seq,
        plan.approved_at
    ]));
    Ok(plan)
}

impl Plan {
    pub(super) fn phase(
        &self,
        store: &OrchestrationStore,
        task: &str,
        phase: &str,
        parent: Option<&str>,
        index: i64,
    ) -> Result<Phase> {
        // run.plan creates these three task events together under the writer.
        // A task created later, even with the same title and dependency, is
        // outside the original owner's decision.
        let (dispatch,claimed_at,claim_seq,identity):(String,i64,i64,String)=one(store,
          "SELECT d.id,d.created_at,c.seq,
                json_array(t.id,t.agent_id,t.revision,t.branch,d.id,d.attempt_seq,d.epoch,
                    d.created_at,d.grant_set_id,g.resource_version,g.epoch,g.expires_at,g.revoked_at,c.seq,x.seq,
                    COALESCE((SELECT consumer_generation FROM mailboxes WHERE id=t.id),1))
           FROM tasks t JOIN runs r ON t.run_id=r.id
           JOIN events start ON start.seq=?5 AND start.entity_id=t.id
               AND start.generation=?4 AND start.run_id=t.run_id AND start.created_at=t.created_at
               AND start.revision=1 AND start.event_type=CASE WHEN ?3='analyze' THEN 'task.ready' ELSE 'task.created' END
           JOIN dispatches d ON d.task_id=t.id AND d.attempt_seq=t.attempt_count AND d.agent_id=t.agent_id
           JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id AND g.run_id=t.run_id
           JOIN events c ON c.generation=?4 AND c.entity_id=d.id AND c.run_id=r.id
               AND c.event_type='dispatch.claimed' AND c.seq>?6 AND c.created_at=d.created_at
           JOIN events x ON x.generation=?4 AND x.entity_id=d.id AND x.run_id=r.id
               AND x.event_type='dispatch.active' AND x.seq>c.seq
           WHERE r.id=?1 AND t.id=?2 AND t.role='worker' AND t.parent_task_id IS NULL
               AND t.agent_id=CASE WHEN ?3='verify' THEN 'Codex' ELSE r.lead_agent END
               AND t.created_at=r.created_at AND t.requested_scope_json=?8
               AND t.branch='task/'||r.id||'/'||?3 AND t.revision>0
               AND json_extract(t.spec_json,'$.phase')=?3 AND json_type(t.spec_json,'$.planOnly')='false'
               AND json_type(t.spec_json,'$.cancelledBy') IS NULL
               AND json_extract(t.spec_json,'$.projectId')=r.project_id
               AND json_extract(t.spec_json,'$.baseRef')=r.base_ref
               AND json_extract(t.spec_json,'$.pinnedBaseCommit')=r.pinned_base_commit
               AND json_extract(t.spec_json,'$.objective')=r.objective
               AND json_extract(t.spec_json,'$.approvedBy')=r.coordinator_principal
               AND json_extract(t.spec_json,'$.approvedAtMs')=?7
               AND json_extract(start.projection_json,'$.runId')=r.id
               AND json_extract(start.projection_json,'$.taskId')=t.id
               AND json_extract(start.projection_json,'$.agentId')=t.agent_id
               AND json_extract(start.projection_json,'$.branch')=t.branch
               AND json_extract(c.projection_json,'$.taskId')=t.id
               AND json_extract(c.projection_json,'$.dispatchId')=d.id
               AND json_extract(c.projection_json,'$.attemptSeq')=d.attempt_seq
               AND json_extract(c.projection_json,'$.branch')=t.branch
               AND json_extract(x.projection_json,'$.dispatchId')=d.id
               AND json_extract(x.projection_json,'$.taskId')=t.id
               AND d.created_at BETWEEN ?7 AND ?10 AND x.created_at BETWEEN c.created_at AND ?10
               AND d.submission='accepted' AND d.environment_id='local' AND d.fenced_at IS NULL AND d.epoch>0
               AND g.parent_grant_id IS NULL AND g.actions_json=t.requested_scope_json
               AND d.attempt_seq>0 AND g.epoch>0 AND length(g.resource_version)>0
               AND g.created_at=d.created_at AND g.expires_at>x.created_at
               AND (g.revoked_at IS NULL OR g.revoked_at>d.settled_at)
               AND EXISTS(SELECT 1 FROM json_each(g.labels_json) WHERE value='internal')
               AND EXISTS(SELECT 1 FROM json_each(g.destinations_json) WHERE value='local:workspace')
               AND ((?3='verify' AND t.state='running' AND t.active_dispatch_id=d.id
                      AND d.state='active' AND d.slot_held=1 AND d.settled_at IS NULL)
                    OR (?3!='verify' AND t.state='completed' AND t.active_dispatch_id IS NULL AND d.state='settled'
                      AND d.outcome='succeeded' AND d.slot_held=0 AND d.settled_at BETWEEN x.created_at AND ?10))
               AND NOT EXISTS(SELECT 1 FROM sessions s WHERE s.dispatch_id=d.id AND s.context_generation=d.epoch
                    AND s.foreground_state='reconnecting')
               AND NOT EXISTS(SELECT 1 FROM effects f WHERE f.task_id=t.id AND f.state='unknown')
               AND NOT EXISTS(SELECT 1 FROM worktrees w WHERE w.task_id=t.id AND w.quarantined<>0)
               AND NOT EXISTS(SELECT 1 FROM revision_origins o WHERE o.task_id=t.id)
               AND NOT EXISTS(SELECT 1 FROM task_deps dep WHERE dep.task_id=t.id AND dep.depends_on_task_id IS NOT ?9)
               AND (?9 IS NULL OR EXISTS(SELECT 1 FROM task_deps dep WHERE dep.task_id=t.id AND dep.depends_on_task_id=?9))",
            params![self.run,task,phase,store.generation(),self.created_seq.checked_add(index).ok_or_else(stale)?,
                self.approved_seq,self.approved_at,self.scope,parent,self.now],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
        Ok(Phase {
            task: task.into(),
            dispatch,
            claimed_at,
            claim_seq,
            proof: digest(json!(identity)),
        })
    }

    pub(super) fn settlement(
        &self,
        store: &OrchestrationStore,
        source: &Phase,
        target: &Phase,
    ) -> Result<Settlement> {
        let (seq,at,events):(i64,i64,String)=one(store,
            "SELECT e.seq,e.created_at,json_array(stop.seq,u.seq,e.seq,e.created_at)
             FROM dispatches d JOIN events stop ON stop.entity_id=d.id AND stop.generation=?1 AND stop.run_id=?2
               AND stop.event_type='dispatch.stopping' AND stop.seq>?6
             JOIN events u ON u.entity_id=?5 AND u.generation=?1 AND u.run_id=?2
               AND u.event_type='task.ready' AND u.seq>stop.seq AND u.created_at=d.settled_at
             JOIN events e ON e.entity_id=d.id AND e.generation=?1 AND e.run_id=?2
               AND e.event_type='dispatch.settled' AND e.seq>u.seq AND e.seq<?7 AND e.created_at=d.settled_at
             WHERE d.id=?3 AND d.task_id=?4 AND d.settled_at<=?8
               AND json_extract(stop.projection_json,'$.dispatchId')=?3
               AND json_extract(stop.projection_json,'$.taskId')=?4
               AND json_extract(stop.projection_json,'$.outcome')='succeeded'
               AND json_extract(u.projection_json,'$.taskId')=?5
               AND json_extract(u.projection_json,'$.unlockedBy')=?4
               AND json_extract(e.projection_json,'$.dispatchId')=?3
               AND json_extract(e.projection_json,'$.taskId')=?4
               AND json_extract(e.projection_json,'$.taskState')='completed'
               AND EXISTS(SELECT 1 FROM json_each(e.projection_json,'$.promotedTasks') WHERE value=?5)",
            params![store.generation(),self.run,source.dispatch,source.task,target.task,source.claim_seq,
                target.claim_seq,target.claimed_at],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        Ok(Settlement {
            seq,
            at,
            proof: digest(json!(events)),
        })
    }
}
