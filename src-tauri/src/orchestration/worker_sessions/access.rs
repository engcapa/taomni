//! Resolve the *live* dispatch from both the writer and the CLI registry.
//! No identity, principal, label or destination is accepted from the worker.
use super::{ACTION, OrchestrationService, OrchestrationStore, Result, denied, now_ms};
use crate::orchestration::{
    authority,
    contract::{AuthenticatedPrincipal, PrincipalRole},
    domain_auth, grant_lineage,
    policy::SensitivityLabel,
};
use rusqlite::params;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Access {
    pub vault: u64,
    pub generation: String,
    pub run: String,
    pub task: String,
    pub dispatch: String,
    pub epoch: i64,
    pub deadline: i64,
    grant: String,
    lease: [u8; 32],
    principal: String,
    revision: i64,
    agent: String,
}

/// Arbitrary task specs cannot stand in for a personal plan decision.
/// A restored profile never inherits this generation-bound approval.
pub(in crate::orchestration) fn remember(
    s: &OrchestrationStore,
    run: &str,
    tasks: &[String],
    agent: &str,
    scope: Option<&[String]>,
    now: i64,
) -> Result<()> {
    let Some(scope) = scope.filter(|sc| sc.iter().any(|v| v == ACTION)) else {
        return Ok(());
    };
    let [task] = tasks else { return Err(denied()) };
    if scope.len() != 2 || !super::single_plan(agent, &[ACTION.into()])? {
        return Err(denied());
    }
    let changed = s
        .conn
        .execute(
            "INSERT INTO settings(key,value_json,updated_at)
         SELECT 'worker.session.plan.v1.'||t.id,
            json_object('generation',?3,'run',t.run_id,'agent',t.agent_id,'action',?5),?6
         FROM tasks t WHERE t.id=?1 AND t.run_id=?2 AND t.agent_id=?4
            AND t.role='worker' AND t.parent_task_id IS NULL
            AND t.active_dispatch_id IS NULL AND json_extract(t.spec_json,'$.planOnly')=1",
            params![task, run, s.generation(), agent, ACTION, now],
        )
        .map_err(|_| denied())?;
    if changed != 1 {
        return Err(denied());
    }
    Ok(())
}

impl Access {
    pub(super) fn load(
        owner: &OrchestrationService,
        s: &OrchestrationStore,
        task: &str,
        dispatch: &str,
        vault: u64,
    ) -> Result<Self> {
        if !cfg!(target_os = "linux")
            || owner.is_vault_locked()
            || owner.vault_epoch() != vault
            || !owner.is_primary_writer()
            || s.generation() != owner.generation()
        {
            return Err(denied());
        }
        let (epoch,revision,agent):(i64,i64,String)=s.conn.query_row(
            r#"SELECT d.epoch,t.revision,t.agent_id FROM tasks t
               JOIN runs r ON r.id=t.run_id AND r.state='active'
               JOIN dispatches d ON d.id=t.active_dispatch_id AND d.task_id=t.id AND d.agent_id=t.agent_id
               JOIN grants g ON d.grant_set_id=g.id AND g.dispatch_id=d.id AND g.run_id=t.run_id
               JOIN settings p ON p.key='worker.session.plan.v1.'||t.id
                 AND json_extract(p.value_json,'$.generation')=?3
                 AND json_extract(p.value_json,'$.run')=t.run_id
                 AND json_extract(p.value_json,'$.agent')=t.agent_id
                 AND json_extract(p.value_json,'$.action')=?4
               WHERE t.id=?1 AND json_extract(t.spec_json,'$.planOnly')=0 AND d.id=?2 AND t.role='worker' AND t.parent_task_id IS NULL
                 AND t.state='running' AND d.state='active' AND d.slot_held=1 AND d.fenced_at IS NULL
                 AND json_array_length(t.requested_scope_json)=2 AND json_array_length(g.actions_json)=2
                 AND json(g.destinations_json)='["local:workspace","session:postgresql"]'
                 AND NOT EXISTS(SELECT 1 FROM worktrees w WHERE w.owner_dispatch_id=d.id AND w.quarantined<>0)"#,
            params![task,dispatch,s.generation(),ACTION],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))
        ).map_err(|_|denied())?;
        let now = now_ms();
        let (actor, lease, expiry) = owner.leases.current_worker(
            owner.generation(),
            owner.instance_id(),
            dispatch,
            u64::try_from(epoch).map_err(|_| denied())?,
            now,
        )?;
        let caller = authority::resolve_bound_caller(s, &actor)?;
        if caller.task_id != task
            || actor.subject != format!("worker:{task}")
            || caller.dispatch_id != dispatch
            || !crate::orchestration::delegate_authority::supports_agent(&agent)
        {
            return Err(denied());
        }
        let (scope, _) =
            domain_auth::resolve_caller_grant_and_root(s, &actor, ACTION, None, vault, false, now)?;
        if !scope.actions.contains("worktree:read")
            || scope.actions.len() != 2
            || scope
                .permitted_labels
                .iter()
                .any(|label| *label > SensitivityLabel::Internal)
        {
            return Err(denied());
        }
        for destination in ["session:postgresql", "local:workspace"] {
            scope.authorize(
                ACTION,
                &[SensitivityLabel::Internal],
                destination,
                vault,
                now,
                None,
            )?;
        }
        let grant = grant_lineage::dispatch_binding(s, &caller.run_id, dispatch, now)?;
        Ok(Self {
            vault,
            generation: owner.generation().into(),
            run: caller.run_id,
            task: caller.task_id,
            dispatch: dispatch.into(),
            epoch,
            deadline: scope.expires_at_ms.min(expiry),
            grant,
            lease,
            principal: actor.subject,
            revision,
            agent,
        })
    }

    pub(super) fn verify(
        &self,
        owner: &OrchestrationService,
        s: &OrchestrationStore,
    ) -> Result<()> {
        let current = Self::load(owner, s, &self.task, &self.dispatch, self.vault)?;
        if *self != current {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn worker(&self, actor: &AuthenticatedPrincipal) -> Result<()> {
        if actor.role != PrincipalRole::Worker
            || actor.channel != "local-ipc"
            || actor.audience != "cli"
            || actor.subject != self.principal
            || actor.run_id.as_deref() != Some(&self.run)
            || actor.dispatch_id.as_deref() != Some(&self.dispatch)
            || actor.epoch != Some(self.epoch as u64)
            || actor.device_id.is_some()
        {
            return Err(denied());
        }
        Ok(())
    }
}
