//! Validate the live worker on every decision and while the PTY is open.
//! The PTY never receives the lease or a desktop capability.
use super::*;
use crate::orchestration::{
    authority, contract::PrincipalRole, domain_auth, grant_lineage, policy::SensitivityLabel,
    worker_authority,
};
use rusqlite::params;

pub(super) struct Access {
    pub revision: i64,
    pub prompt: String,
    pub reservation: String,
    pub turn_nano: Option<String>,
}

impl Session {
    pub(super) fn access(
        &self,
        owner: &OrchestrationService,
        store: &OrchestrationStore,
    ) -> Result<Access> {
        if self.stop.is_cancelled()
            || owner.is_frozen()
            || !owner.is_primary_writer()
            || owner.is_vault_locked()
            || owner.vault_epoch() != self.vault
            || owner.generation() != store.generation()
            || !std::ptr::eq(self.service.as_ptr(), owner)
        {
            return Err(denied());
        }
        let prompt = pty_catalog::check(store, &self.task, &self.agent)?;
        let now = now_ms();
        // Check the stored grant before the shared domain resolver adds
        // its "local" compatibility alias for "local:workspace".
        let revision: i64 = store
            .conn
            .query_row(
                r#"SELECT t.revision FROM tasks t
                   JOIN dispatches d ON d.id=t.active_dispatch_id AND d.task_id=t.id
                   JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id
                   WHERE t.id=?1 AND d.id=?2 AND d.epoch=?3 AND t.agent_id=d.agent_id AND d.slot_held=1
                     AND d.state='active' AND d.fenced_at IS NULL AND t.state='running'
                     AND json(g.destinations_json)='["local:workspace"]'
                     AND NOT EXISTS (SELECT 1 FROM worktrees w WHERE w.owner_dispatch_id=d.id AND w.quarantined!=0)"#,
                params![self.task, self.dispatch, self.epoch],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        let lease = worker_authority::lease_token(&self.lease).map_err(|_| denied())?;
        let principal = owner.leases.verify(
            lease.trim(),
            owner.generation(),
            owner.instance_id(),
            "cli",
            Some(self.epoch as u64),
            now,
        )?;
        let caller = authority::resolve_bound_caller(store, &principal)?;
        if principal.role != PrincipalRole::Worker
            || caller.run_id != self.run
            || caller.task_id != self.task
            || caller.dispatch_id != self.dispatch
            || grant_lineage::dispatch_binding(store, &self.run, &self.dispatch, now)? != self.grant
            || pty_catalog::target(&self.agent)?.binding() != self.preset.binding()
        {
            return Err(denied());
        }
        let (grant, _) = domain_auth::resolve_caller_grant_and_root(
            store,
            &principal,
            pty_catalog::SCOPE,
            None,
            self.vault,
            false,
            now,
        )?;
        if grant.actions.len() != 2
            || !grant.actions.contains("worktree:read")
            || grant.permitted_destinations.len() != 2
            || !grant.permitted_destinations.contains("local")
            || grant
                .permitted_labels
                .iter()
                .any(|l| *l > SensitivityLabel::Internal)
        {
            return Err(denied());
        }
        grant.authorize(
            pty_catalog::SCOPE,
            &[SensitivityLabel::Public, SensitivityLabel::Internal],
            "local:workspace",
            self.vault,
            now,
            None,
        )?;
        let reservation = worker_authority::budget(store, &self.dispatch, "turn-1", now, None)
            .map_err(|_| denied())?;
        let turn_nano: Option<String> = store.conn.query_row(
            "SELECT MIN(reserved_nano) FROM budget_reservations WHERE dispatch_id=?1 AND turn_id='turn-1' AND state='reserved'",
            [&self.dispatch], |row|row.get(0)
        ).map_err(|_|denied())?;
        Ok(Access {
            turn_nano,
            revision,
            prompt,
            reservation,
        })
    }
}
