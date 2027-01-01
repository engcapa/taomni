//! A managed Linux launch needs new mount and network evidence for this
//! attempt. Neither the desktop report nor a prior worker is an authority.
use crate::orchestration::{
    acp_peer,
    contract::{ErrorCode, OrchestrationError},
    controlled_exec::measure_linux,
    grant_lineage, pty_catalog,
    scheduler::ClaimedDispatch,
    store::{OrchestrationStore, now_ms},
    supervisor::OrchestrationSupervisor,
    supervisor_actors::resolve_provider_model,
};
use rusqlite::params;
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

type Result<T> = std::result::Result<T, OrchestrationError>;

fn unverified() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.sandboxUnverified",
    )
}

struct Attempt<'a> {
    claim: &'a ClaimedDispatch,
    role: &'a str,
    agent: &'a str,
    scope: &'a str,
    spec: &'a str,
}

impl Attempt<'_> {
    fn binding(&self, store: &OrchestrationStore, now: i64) -> Result<(i64, String)> {
        let c = self.claim;
        let state = if c.resumed { "active" } else { "starting" };
        let revision = store
            .conn
            .query_row(
                "SELECT t.revision FROM dispatches d JOIN tasks t ON t.id=d.task_id
             JOIN runs r ON r.id=t.run_id
             JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id AND g.run_id=r.id
             WHERE d.id=?1 AND t.id=?2 AND r.id=?3 AND r.state='active'
               AND d.attempt_seq=?4 AND t.attempt_count=d.attempt_seq AND d.epoch=?5
               AND d.state=?6 AND d.slot_held=1 AND d.fenced_at IS NULL
               AND t.active_dispatch_id=d.id AND t.state='running'
               AND t.role=?7 AND t.agent_id=?8 AND d.agent_id=t.agent_id
               AND t.requested_scope_json=?9 AND t.spec_json=?10
               AND json(g.actions_json)=json(t.requested_scope_json)
               AND NOT EXISTS(SELECT 1 FROM worktrees w
                   WHERE w.owner_dispatch_id=d.id AND w.quarantined!=0)",
                params![
                    c.dispatch_id,
                    c.task_id,
                    c.run_id,
                    c.attempt_seq,
                    c.epoch,
                    state,
                    self.role,
                    self.agent,
                    self.scope,
                    self.spec
                ],
                |row| row.get(0),
            )
            .map_err(|_| unverified())?;
        let grant = grant_lineage::dispatch_binding(store, &c.run_id, &c.dispatch_id, now)?;
        Ok((revision, grant))
    }
}

pub(super) async fn before_lease(
    runtime: &OrchestrationSupervisor,
    claim: &ClaimedDispatch,
    role: &str,
    agent: &str,
    scope: &str,
    spec: &str,
) -> Result<()> {
    // PTY has its own runner. An offline text launch measures its disposable
    // namespace in acp_linux::open. A resident follow-up does not call open.
    if pty_catalog::requested(agent) || (!claim.resumed && acp_peer::offline(agent)) {
        return Ok(());
    }
    let task: serde_json::Value = serde_json::from_str(spec).map_err(|_| unverified())?;
    // Reject unsupported agents before even requesting the fixed host checks.
    resolve_provider_model(agent, task["modelId"].as_str())?;
    let attempt = Attempt {
        claim,
        role,
        agent,
        scope,
        spec,
    };
    let binding = || attempt.binding(&*runtime.service.store_guard()?, now_ms());
    let original = binding()?;
    runtime.verify_linux_isolation().await?;
    if binding()? != original
        || super::SUPERVISOR_STOP
            .try_with(CancellationToken::is_cancelled)
            .unwrap_or(false)
    {
        return Err(unverified());
    }
    Ok(())
}

impl OrchestrationSupervisor {
    /// The reconnect path has a separate, stricter ticket revalidation and
    /// reuses its original lease. It also needs a fresh check before spawn.
    pub(in crate::orchestration) async fn verify_linux_isolation(&self) -> Result<()> {
        let (owner, epoch) = super::model_owner()?;
        if !self.managed || !owner.ptr_eq(&Arc::downgrade(&self.service)) {
            return Err(unverified());
        }
        let current = move || {
            owner.upgrade().is_some_and(|host| {
                host.is_primary_writer()
                    && !host.is_read_only()
                    && !host.is_vault_locked()
                    && host.vault_epoch() == epoch
            })
        };
        // Each existing control has a four-second child deadline. Bound
        // their combined wait as well, including blocking-pool contention.
        bounded(Duration::from_secs(10), current, |live| {
            let (probe, mounts) = measure_linux(live);
            mounts.is_some_and(|m| m.admits_provider(&probe))
        })
        .await
    }
}

async fn bounded(
    limit: Duration,
    current: impl Fn() -> bool + Clone + Send + 'static,
    check: impl FnOnce(&dyn Fn() -> bool) -> bool + Send + 'static,
) -> Result<()> {
    if !current() {
        return Err(unverified());
    }
    let cancellation = super::SUPERVISOR_STOP
        .try_with(CancellationToken::child_token)
        .unwrap_or_default();
    // Dropping the future (including on timeout) closes the live predicate
    // of an already running probe. No worker map or writer is held here.
    let _stop = cancellation.clone().drop_guard();
    let stop = cancellation.clone();
    let owner = current.clone();
    let job = tokio::task::spawn_blocking(move || {
        let live = || !cancellation.is_cancelled() && owner();
        live() && check(&live) && live()
    });
    let verified = tokio::select! {
        biased;
        _ = stop.cancelled() => return Err(unverified()),
        outcome = tokio::time::timeout(limit, job) => outcome,
    };
    if !matches!(verified, Ok(Ok(true))) || !current() {
        return Err(unverified());
    }
    Ok(())
}

#[cfg(test)]
#[path = "provider_isolation_tests.rs"]
mod tests;
