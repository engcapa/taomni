//! Resolve the *live* dispatch from both the writer and the CLI registry.
//! No identity, principal, label or destination is accepted from the worker.
use super::{OrchestrationService, OrchestrationStore, Result, Scope, denied, now_ms};
use crate::orchestration::{
    authority,
    contract::{AuthenticatedPrincipal, PrincipalRole},
    domain_auth, grant_lineage,
    policy::SensitivityLabel,
};
use rusqlite::params;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Access {
    pub scope: Scope,
    pub worktree: Option<crate::orchestration::git_branch_read::Target>,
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
    pub(super) revision: i64,
    pub(super) agent: String,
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
    let scope = scope.unwrap_or_default();
    let Some(engine) = scope.iter().find_map(|v| Scope::from_action(v)) else {
        return Ok(());
    };
    let [task] = tasks else { return Err(denied()) };
    if scope.len() != 2 || !super::single_plan(agent, &[engine.action().into()])? {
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
            params![task, run, s.generation(), agent, engine.action(), now],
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
        let (epoch,revision,agent,action,targets):(i64,i64,String,String,String)=s.conn.query_row(
            r#"SELECT d.epoch,t.revision,t.agent_id,json_extract(p.value_json,'$.action'),json(g.destinations_json) FROM tasks t
               JOIN runs r ON r.id=t.run_id AND r.state='active'
               JOIN dispatches d ON d.id=t.active_dispatch_id AND d.task_id=t.id AND d.agent_id=t.agent_id
               JOIN grants g ON d.grant_set_id=g.id AND g.dispatch_id=d.id AND g.run_id=t.run_id
               JOIN settings p ON p.key='worker.session.plan.v1.'||t.id
                 AND json_extract(p.value_json,'$.generation')=?3
                 AND json_extract(p.value_json,'$.run')=t.run_id
                 AND json_extract(p.value_json,'$.agent')=t.agent_id
               WHERE t.id=?1 AND json_extract(t.spec_json,'$.planOnly')=0 AND d.id=?2 AND t.role='worker' AND t.parent_task_id IS NULL
                 AND t.state='running' AND d.state='active' AND d.slot_held=1 AND d.fenced_at IS NULL
                 AND json_array_length(t.requested_scope_json)=2 AND json_array_length(g.actions_json)=2
                 AND NOT EXISTS(SELECT 1 FROM worktrees w WHERE w.owner_dispatch_id=d.id AND w.quarantined<>0)"#,
            params![task,dispatch,s.generation()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))
        ).map_err(|_|denied())?;
        let engine = Scope::from_action(&action).ok_or_else(denied)?;
        let mut destinations = vec!["local:workspace", engine.destination()];
        if matches!(engine, Scope::Web | Scope::Link) {
            destinations.push(super::WEB_HOST);
        }
        if targets != serde_json::json!(destinations).to_string() {
            return Err(denied());
        }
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
        let (scope, _) = domain_auth::resolve_caller_grant_and_root(
            s,
            &actor,
            engine.action(),
            None,
            vault,
            false,
            now,
        )?;
        if !scope.actions.contains("worktree:read")
            || scope.actions.len() != 2
            || scope
                .permitted_labels
                .iter()
                .any(|label| *label > SensitivityLabel::Internal)
        {
            return Err(denied());
        }
        for destination in destinations {
            scope.authorize(
                engine.action(),
                &[SensitivityLabel::Internal],
                destination,
                vault,
                now,
                None,
            )?;
        }
        let worktree = if engine.workspace() {
            let checked = crate::orchestration::git_branch_read::target(
                s,
                &actor,
                &serde_json::json!({}),
                now,
            )?;
            if scope.worktree_root.as_deref() != checked.worktree.to_str() {
                return Err(denied());
            }
            scope.authorize(
                "worktree:read",
                &[SensitivityLabel::Internal],
                "local:workspace",
                vault,
                now,
                Some(&checked.worktree),
            )?;
            Some(checked)
        } else {
            None
        };
        let grant = grant_lineage::dispatch_binding(s, &caller.run_id, dispatch, now)?;
        Ok(Self {
            scope: engine,
            worktree,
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

    #[cfg(target_os = "linux")]
    pub(super) fn selected_binding(&self, descriptor: &serde_json::Value) -> String {
        use sha2::{Digest, Sha256};
        let value = serde_json::json!([
            if self.scope == Scope::IncludeGraph {
                "taomni.workspace.include-graph.lease.v1"
            } else {
                "taomni.directory.selection.v1"
            },
            self.scope.policy(),
            self.generation,
            self.run,
            self.task,
            self.dispatch,
            self.vault,
            self.epoch,
            self.principal,
            self.agent,
            self.revision,
            self.lease,
            self.grant,
            self.deadline,
            descriptor
        ]);
        hex::encode(Sha256::digest(value.to_string().as_bytes()))
    }

    #[cfg(target_os = "linux")]
    pub(super) fn authentication_context(&self, target: &str, review: &str) -> String {
        use sha2::{Digest, Sha256};
        hex::encode(Sha256::digest(
            serde_json::json!([
                "taomni.ssh.authentication.v1",
                self.generation,
                self.vault,
                self.dispatch,
                self.epoch,
                self.task,
                self.run,
                self.principal,
                self.grant,
                self.lease,
                self.revision,
                self.agent,
                self.deadline,
                self.scope.policy(),
                target,
                review
            ])
            .to_string(),
        ))
    }

    pub(super) fn verify(
        &self,
        owner: &OrchestrationService,
        s: &OrchestrationStore,
    ) -> Result<()> {
        let current = Self::load(owner, s, &self.task, &self.dispatch, self.vault)?;
        self.verify_current(current)
    }

    pub(super) fn verify_current(&self, mut current: Self) -> Result<()> {
        // A renewal for the very same process may keep this request alive,
        // but never beyond the approval's original authorization window.
        current.deadline = current.deadline.min(self.deadline);
        if now_ms() >= self.deadline || *self != current {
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
