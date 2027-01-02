//! Opt-in child progress for the original dedicated stdio coordinator.
//! The caller must present both the direct child ID and its own creation
//! request. No list, free text, failure reason, artifact or budget is returned.
use super::*;
use crate::orchestration::{
    authority::BoundCaller, delegate_plan, domain_auth, domain_replay, policy::SensitivityLabel,
};
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};

#[path = "delegate_retry_status.rs"]
mod retry;
#[cfg(test)]
#[path = "delegate_retry_status_tests.rs"]
mod retry_tests;
#[path = "delegate_success_status.rs"]
mod success;
#[cfg(test)]
#[path = "delegate_terminal_status_tests.rs"]
mod terminal_tests;

fn hex_id(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub(super) fn shape(req: &OrchestrationRequest, caller: &BoundCaller) -> Result<()> {
    let id = req.params["taskId"].as_str().ok_or_else(denied)?;
    let creation = req.params["creationId"].as_str().ok_or_else(denied)?;
    if !id.strip_prefix("task-").is_some_and(|s| hex_id(s, 32))
        || !hex_id(creation, 64)
        || creation == req.request_id
        || id == caller.task_id
        || req.params
            != json!({
                "action":delegate_plan::STATUS,"runId":caller.run_id,"parentTaskId":caller.task_id,
                "taskId":id,"creationId":creation
            })
    {
        return Err(denied());
    }
    Ok(())
}

struct Child {
    id: String,
    agent: String,
    title: String,
    branch: String,
    created: i64,
    state: String,
    attempt: i64,
    active: Option<String>,
}

impl Child {
    fn lookup(s: &OrchestrationStore, caller: &BoundCaller, id: &str, now: i64) -> Result<Self> {
        Self::for_parent(s, caller, id, now, None)
    }

    // Only the owner's historical roster can supply a verified end.
    // Ordinary MCP status remains bound to an active dispatch.
    fn for_parent(
        s: &OrchestrationStore,
        caller: &BoundCaller,
        id: &str,
        now: i64,
        end: Option<i64>,
    ) -> Result<Self> {
        s.conn.query_row(
            "SELECT t.id,t.agent_id,t.title,t.branch,t.created_at,t.state,t.attempt_count,t.active_dispatch_id
             FROM tasks t JOIN tasks p ON p.id=t.parent_task_id AND p.run_id=t.run_id
             JOIN delegation_ceiling c ON c.task_id=t.id AND c.expires_at>?5
             JOIN dispatches d ON d.id=?4 AND d.task_id=p.id AND d.grant_set_id=c.grant_id
             JOIN grants g ON g.id=c.grant_id AND g.dispatch_id=d.id AND g.run_id=t.run_id
             WHERE t.id=?1 AND t.run_id=?2 AND p.id=?3 AND d.id=?4
               AND t.agent_id=p.agent_id AND t.role='worker' AND p.role='coordinator'
               AND t.depth=p.depth+1 AND d.fenced_at IS NULL
               AND ((?6 IS NULL AND p.active_dispatch_id=d.id AND d.state='active' AND d.slot_held=1)
                   OR (?6 IS NOT NULL AND p.active_dispatch_id IS NULL AND p.state='completed'
                       AND d.state='settled' AND d.outcome='succeeded' AND d.slot_held=0
                       AND d.settled_at=?6 AND t.created_at<=?6))
               AND t.created_at BETWEEN d.created_at AND ?5
               AND json(t.requested_scope_json)='[\"worktree:read\"]'
               AND json_extract(t.spec_json,'$.objective')=t.title
               AND json_extract(t.spec_json,'$.strictBudget')=1
               AND json_extract(t.spec_json,'$.budgetScopeKey')='run:'||p.run_id
               AND NOT EXISTS(SELECT 1 FROM tasks x WHERE x.parent_task_id=t.id)
               AND NOT EXISTS(SELECT 1 FROM task_deps x WHERE x.task_id=t.id)",
            params![id,caller.run_id,caller.task_id,caller.dispatch_id,now,end],
            |row|Ok(Self{id:row.get(0)?,agent:row.get(1)?,title:row.get(2)?,branch:row.get(3)?,
                created:row.get(4)?,state:row.get(5)?,attempt:row.get(6)?,active:row.get(7)?})
        ).map_err(|_|denied())
    }

    // Rebuild the original delegate_task call using only the exact stored
    // child. Verify the creation receipt using its own audience, epoch,
    // grant lineage, Vault generation, title and original ready event.
    fn origin(
        &self,
        s: &OrchestrationStore,
        actor: &AuthenticatedPrincipal,
        caller: &BoundCaller,
        req: &OrchestrationRequest,
        epoch: u64,
        now: i64,
    ) -> Result<()> {
        let original = OrchestrationRequest {
            command: "domain.execute".into(),
            protocol: req.protocol.clone(),
            request_id: req.params["creationId"].as_str().ok_or_else(denied)?.into(),
            params: creation(caller, &self.agent, &self.title),
        };
        let binding = domain_replay::binding_at(s, actor, &original, epoch, false, now)?;
        let args = hex::encode(Sha256::digest(original.params.to_string()));
        let raw: String = s
            .conn
            .query_row(
                "SELECT receipt_json FROM idempotency_keys
             WHERE generation=?1 AND principal_id=?2 AND command='domain.execute' AND request_id=?3
               AND state='committed' AND entity_ref='delegate.task' AND args_hash=?4
               AND expires_at>?5 AND created_at<=?6 AND length(CAST(receipt_json AS BLOB))<=1024",
                params![
                    s.generation(),
                    format!("{}:{}", actor.channel, actor.subject),
                    original.request_id,
                    args,
                    now,
                    self.created
                ],
                |row| row.get(0),
            )
            .map_err(|_| denied())?;
        let receipt =
            domain_replay::release(&binding, serde_json::from_str(&raw).map_err(|_| denied())?)
                .map_err(|_| denied())?;
        let seq = receipt["seq"]
            .as_i64()
            .filter(|v| *v > 0)
            .ok_or_else(denied)?;
        if receipt
            != json!({"taskId":self.id,"state":"ready","seq":seq,"effectiveActions":["worktree:read"]})
        {
            return Err(denied());
        }
        let event = json!({"taskId":self.id,"runId":caller.run_id,"title":self.title,"agentId":self.agent,
            "state":"ready","branch":self.branch});
        let found:bool=s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE seq=?1 AND run_id=?2 AND entity_id=?3
               AND generation=?4 AND event_type='task.ready' AND revision=1 AND created_at=?5 AND projection_json=?6)",
            params![seq,caller.run_id,self.id,s.generation(),self.created,event.to_string()],
            |r|r.get(0)).map_err(|_|denied())?;
        if !found {
            return Err(denied());
        }
        Ok(())
    }
}

struct Attempt {
    id: String,
    state: String,
    outcome: Option<String>,
    slot: bool,
    fenced: bool,
    settled: Option<i64>,
    unresolved: bool,
    created: i64,
    epoch: i64,
}

impl Child {
    fn progress(
        &self,
        s: &OrchestrationStore,
        caller: &BoundCaller,
        now: i64,
    ) -> Result<(&'static str, &'static str)> {
        if self.state == "ready"
            && self.attempt > 0
            && !crate::orchestration::grant_lineage::pending_delegation_valid(
                s,
                &caller.run_id,
                &self.id,
                now,
            )?
        {
            return Err(denied());
        }
        self.progress_at(&s.conn, s.generation(), &caller.run_id, now)
    }

    fn progress_at(
        &self,
        db: &rusqlite::Connection,
        generation: &str,
        run: &str,
        now: i64,
    ) -> Result<(&'static str, &'static str)> {
        if !(0..=i64::from(u32::MAX)).contains(&self.attempt) {
            return Err(denied());
        }
        let count: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM dispatches WHERE task_id=?1",
                [&self.id],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        if count != self.attempt {
            return Err(denied());
        }
        if self.attempt == 0 && self.active.is_none() {
            return match self.state.as_str() {
                "ready" | "pending" => Ok(("queued", "pending")),
                "cancelled" => Ok(("finished", "cancelled")),
                _ => Err(denied()),
            };
        }
        let d=db.query_row(
            "SELECT d.id,d.state,d.outcome,d.slot_held,d.fenced_at IS NOT NULL,d.settled_at,
               EXISTS(SELECT 1 FROM effects e WHERE e.dispatch_id=d.id AND e.state IN ('prepared','dispatched','unknown')),
               d.created_at,d.epoch
             FROM dispatches d JOIN grants g ON g.dispatch_id=d.id AND g.id=d.grant_set_id
             JOIN delegated_tasks t ON t.task_id=d.task_id AND t.grant_id=g.parent_grant_id
             WHERE d.task_id=?1 AND d.attempt_seq=?2 AND d.agent_id=?3 AND d.epoch>=1
               AND d.environment_id='local' AND d.created_at BETWEEN ?4 AND ?5 AND g.run_id=?6
               AND json(g.actions_json)='[\"worktree:read\"]'
               AND NOT EXISTS(SELECT 1 FROM dispatches x WHERE x.task_id=d.task_id AND x.id!=d.id
                  AND (x.attempt_seq>=d.attempt_seq OR x.state!='settled' OR x.slot_held!=0))",
            params![self.id,self.attempt,self.agent,self.created,now,run],
            |r|Ok(Attempt{id:r.get(0)?,state:r.get(1)?,outcome:r.get(2)?,slot:r.get(3)?,
                   fenced:r.get(4)?,settled:r.get(5)?,unresolved:r.get(6)?,created:r.get(7)?,epoch:r.get(8)?})
        ).optional().map_err(|_|denied())?.ok_or_else(denied)?;
        if d.state == "fenced"
            && d.fenced
            && self.active.as_ref() == Some(&d.id)
            && self.state == "failed"
        {
            return Ok(("fenced", "unknown"));
        }
        if d.fenced {
            return Err(denied());
        }
        if d.state != "settled" {
            if self.active.as_ref() != Some(&d.id) || d.settled.is_some() {
                return Err(denied());
            }
            return match (d.state.as_str(), self.state.as_str()) {
                ("starting", "running") if d.slot => Ok(("starting", "pending")),
                ("active", "running") if d.slot => Ok(("running", "pending")),
                ("active", "waiting_input") => Ok(("waiting", "pending")),
                ("stopping", "running" | "waiting_input" | "cancelled") => {
                    Ok(("stopping", "pending"))
                }
                _ => Err(denied()),
            };
        }
        let at = d
            .settled
            .filter(|at| (self.created..=now).contains(at))
            .ok_or_else(denied)?;
        if d.slot || self.active.is_some() || d.unresolved {
            return Err(denied());
        }
        match (self.state.as_str(), d.outcome.as_deref()) {
            ("completed", Some("succeeded")) => {
                success::progress(db, generation, run, self, &d, at, now)
            }
            ("failed", Some("failed")) | ("ready" | "cancelled", Some("failed" | "cancelled")) => {
                retry::progress(db, generation, run, self, &d, at, now)
            }
            ("circuit_broken", Some("failed")) => Ok(("fenced", "unknown")),
            _ => Err(denied()),
        }
    }
}

/// Reuse the exact positive lifecycle for an already independently scoped
/// owner review, including a closed coordinator. This method grants no read
/// or task-creation authority; callers must retain all admission checks.
pub(in crate::orchestration) fn verify_completed_attempt_receipts(
    s: &OrchestrationStore,
    run: &str,
    task: &str,
    dispatch: &str,
    settled: i64,
    now: i64,
) -> Result<String> {
    let (branch, attempt, epoch, created): (String, i64, i64, i64) = s
        .conn
        .query_row(
            "SELECT t.branch,t.attempt_count,d.epoch,d.created_at FROM tasks t
         JOIN dispatches d ON d.task_id=t.id AND d.attempt_seq=t.attempt_count
         WHERE t.id=?1 AND t.run_id=?2 AND t.state='completed' AND t.active_dispatch_id IS NULL
           AND d.id=?3 AND d.state='settled' AND d.outcome='succeeded' AND d.slot_held=0
           AND d.fenced_at IS NULL AND d.settled_at=?4 AND d.created_at BETWEEN t.created_at AND ?4
           AND d.environment_id='local' AND d.agent_id=t.agent_id",
            params![task, run, dispatch, settled],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map_err(|_| denied())?;
    let binding = success::Binding {
        task,
        dispatch,
        branch: &branch,
        attempt,
        epoch,
        created,
        settled,
    };
    success::attest(&s.conn, s.generation(), run, &binding, now)
}

// Internal consistency check for an owner reviewing an additional branch.
// Reuse the terminal-state invariants without granting a new status RPC.
pub(in crate::orchestration) fn verify_completed_child(
    s: &OrchestrationStore,
    caller: &BoundCaller,
    id: &str,
    agent: &str,
    now: i64,
    closed_at: Option<i64>,
) -> Result<()> {
    let child = Child::for_parent(s, caller, id, now, closed_at)?;
    if child.attempt != 1
        || child.agent != agent
        || child.progress(s, caller, now)? != ("finished", "succeeded")
    {
        return Err(denied());
    }
    let event = json!({"taskId":child.id,"runId":caller.run_id,"title":child.title,
        "agentId":child.agent,"state":"ready","branch":child.branch});
    let valid: bool = s.conn.query_row(
        "SELECT count(*)=1 AND count(*)=sum(CASE WHEN revision=1 AND created_at=?4
             AND projection_json=?5 THEN 1 ELSE 0 END)
           FROM events WHERE entity_id=?1 AND run_id=?2 AND generation=?3 AND event_type='task.ready'",
        params![id, caller.run_id, s.generation(), child.created, event.to_string()], |r|r.get(0),
    ).map_err(|_|denied())?;
    valid.then_some(()).ok_or_else(denied)
}

pub(in crate::orchestration) fn read(
    s: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    epoch: u64,
    now: i64,
) -> Result<Value> {
    if req.params["action"] != delegate_plan::STATUS || actor.audience != AUDIENCE {
        return Err(denied());
    }
    super::validate(s, actor, req, now)?;
    let caller = crate::orchestration::authority::resolve_bound_caller(s, actor)?;
    let (grant, _) = domain_auth::resolve_caller_grant_and_root(
        s,
        actor,
        delegate_plan::STATUS,
        None,
        epoch,
        false,
        now,
    )?;
    if grant.actions.len() != 3 || !grant.actions.contains("worktree:read") {
        return Err(denied());
    }
    for action in [delegate_plan::SCOPE, delegate_plan::STATUS] {
        domain_auth::authorize_domain_action(
            s,
            &grant,
            action,
            &[SensitivityLabel::Internal],
            "local:workspace",
            None,
            epoch,
            now,
        )?;
    }
    let child = Child::lookup(
        s,
        &caller,
        req.params["taskId"].as_str().ok_or_else(denied)?,
        now,
    )?;
    child.origin(s, actor, &caller, req, epoch, now)?;
    let (state, outcome) = child.progress(s, &caller, now)?;
    Ok(json!({"taskId":child.id,"attempt":child.attempt,"state":state,"outcome":outcome}))
}
