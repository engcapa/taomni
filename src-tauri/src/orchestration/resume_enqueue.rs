//! Original resumed-attempt authority for a final generic prompt enqueue.
//! A Vault epoch alone is not an attempt lease: a human can fence a
//! dispatch while the supervisor prepares the resident provider context.
use super::{
    contract::{ErrorCode, OrchestrationError},
    grant_lineage,
    scheduler::ClaimedDispatch,
    store::OrchestrationStore,
};
use rusqlite::params;

type Result<T> = std::result::Result<T, OrchestrationError>;

fn stale() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Conflict,
        false,
        "orch.error.resumeContextMissing",
    )
}

#[derive(PartialEq, Eq)]
struct Checkout {
    id: String,
    repo: String,
    path: String,
    branch: String,
    base: String,
    setup: Option<String>,
    created: i64,
}

#[derive(PartialEq, Eq)]
struct Binding {
    grant: String,
    lineage: String,
    // The reservation in dispatches and the actual owned checkout have
    // different identities, including ordinary provisioning and race adoption.
    reserved_worktree: String,
    role: String,
    agent: String,
    spec: String,
    scope: String,
    branch: String,
    checkout: Option<Checkout>,
}

impl Binding {
    fn read(store: &OrchestrationStore, c: &ClaimedDispatch, now: i64) -> Result<Self> {
        if !c.resumed || c.epoch <= 1 || c.attempt_seq <= 0 {
            return Err(stale());
        }
        let mut binding = store
            .conn
            .query_row(
                "SELECT d.grant_set_id,d.worktree_id,t.role,t.agent_id,t.spec_json,
                    t.requested_scope_json,t.branch
                 FROM dispatches d JOIN tasks t ON t.id=d.task_id JOIN runs r ON r.id=t.run_id
                 JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id AND g.run_id=r.id
                 WHERE d.id=?1 AND t.id=?2 AND r.id=?3 AND r.state='active'
                   AND d.attempt_seq=?4 AND t.attempt_count=d.attempt_seq AND d.epoch=?5
                   AND d.state='active' AND d.slot_held=1 AND d.fenced_at IS NULL
                   AND t.active_dispatch_id=d.id AND t.state='running' AND d.agent_id=t.agent_id
                   AND json_valid(t.spec_json) AND json_valid(t.requested_scope_json)
                   AND json_valid(g.actions_json) AND json(g.actions_json)=json(t.requested_scope_json)",
                params![c.dispatch_id, c.task_id, c.run_id, c.attempt_seq, c.epoch],
                |row| {
                    Ok(Self {
                        grant: row.get(0)?,
                        lineage: String::new(),
                        reserved_worktree: row.get(1)?,
                        role: row.get(2)?,
                        agent: row.get(3)?,
                        spec: row.get(4)?,
                        scope: row.get(5)?,
                        branch: row.get(6)?,
                        checkout: None,
                    })
                },
            )
            .map_err(|_| stale())?;
        binding.lineage = grant_lineage::dispatch_binding(store, &c.run_id, &c.dispatch_id, now)?;
        // A checkout is optional for non-repository tasks. Do not infer one
        // from the reserved ID or select one of several ambiguous owned rows.
        let mut stmt = store
            .conn
            .prepare(
                "SELECT id,run_id,task_id,repo_root,worktree_path,branch,base_commit,
                        setup_digest,created_at,quarantined
                 FROM worktrees WHERE owner_dispatch_id=?1 ORDER BY id LIMIT 2",
            )
            .map_err(|_| stale())?;
        let mut rows = stmt.query([&c.dispatch_id]).map_err(|_| stale())?;
        if let Some(row) = rows.next().map_err(|_| stale())? {
            let run: String = row.get(1).map_err(|_| stale())?;
            let task: String = row.get(2).map_err(|_| stale())?;
            let quarantine: i64 = row.get(9).map_err(|_| stale())?;
            if run != c.run_id || task != c.task_id || quarantine != 0 {
                return Err(stale());
            }
            binding.checkout = Some(Checkout {
                id: row.get(0).map_err(|_| stale())?,
                repo: row.get(3).map_err(|_| stale())?,
                path: row.get(4).map_err(|_| stale())?,
                branch: row.get(5).map_err(|_| stale())?,
                base: row.get(6).map_err(|_| stale())?,
                setup: row.get(7).map_err(|_| stale())?,
                created: row.get(8).map_err(|_| stale())?,
            });
            if rows.next().map_err(|_| stale())?.is_some() {
                return Err(stale());
            }
        }
        Ok(binding)
    }
}

/// Captured with the exact committed claim, not refreshed by a later
/// asynchronous launch. An unavailable original witness is a denial for
/// generic resumed prompts, not permission to fall back to the Vault epoch.
pub(super) struct ResumeEnqueue {
    claim: ClaimedDispatch,
    original: Option<Binding>,
}

impl ResumeEnqueue {
    pub(super) fn capture(
        store: &OrchestrationStore,
        claim: &ClaimedDispatch,
        now: i64,
    ) -> Option<Self> {
        claim.resumed.then(|| Self {
            claim: claim.clone(),
            original: Binding::read(store, claim, now).ok(),
        })
    }

    pub(super) fn verify(&self, store: &OrchestrationStore, now: i64) -> Result<()> {
        let original = self.original.as_ref().ok_or_else(stale)?;
        if &Binding::read(store, &self.claim, now)? != original {
            return Err(stale());
        }
        Ok(())
    }
}
