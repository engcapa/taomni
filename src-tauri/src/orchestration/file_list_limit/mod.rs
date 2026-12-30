//! The original fs.list grant may be narrowed in place, never enlarged.
//! Control is desktop-only. Existing name-list reads still use the real
//! domain.execute, filesystem and release paths for every caller.
use super::{
    AuthenticatedPrincipal, ErrorCode, LIST, OrchestrationError, OrchestrationStore, Value,
    listing, unix,
};
use crate::orchestration::{
    contract::PrincipalRole, domain_auth::is_desktop_human, grant_lineage, policy::GrantScope,
    service::OrchestrationService, store::now_ms,
};
use rusqlite::params;
use serde_json::json;

mod owner;
mod record;
pub(crate) use owner::{Manager, Request, execute};
pub(super) use record::Record;
use record::{Restriction, digest, valid};

type Result<T> = std::result::Result<T, OrchestrationError>;
const COMMAND: &str = "directory.owner";
fn denied() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.fileListDenied")
}

struct Attempt {
    digest: String,
    expires: i64,
}

fn live_worker(
    owner: &OrchestrationService,
    caller: &AuthenticatedPrincipal,
    selected: &unix::Target,
    now: i64,
) -> Result<Attempt> {
    let (mut principal, identity, expires) = owner.leases.current_worker(
        owner.generation(),
        owner.instance_id(),
        &selected.dispatch,
        u64::try_from(selected.epoch).map_err(|_| denied())?,
        now,
    )?;
    principal.authenticated_at_ms = caller.authenticated_at_ms;
    let trusted = if is_desktop_human(caller) {
        caller == &AuthenticatedPrincipal::desktop_human("main", caller.authenticated_at_ms)
    } else {
        caller == &principal
    };
    if !trusted
        || principal.subject != format!("worker:{}", selected.task)
        || principal.role != PrincipalRole::Worker
        || principal.run_id.as_deref() != Some(selected.run.as_str())
        || principal.dispatch_id.as_deref() != Some(selected.dispatch.as_str())
        || principal.audience != "cli"
        || principal.channel != "local-ipc"
    {
        return Err(denied());
    }
    Ok(Attempt {
        digest: digest(json!([owner.instance_id(), identity, expires])),
        expires,
    })
}

#[derive(PartialEq, Eq)]
struct Access {
    target: unix::Target,
    grant: GrantScope,
    lineage: String,
    registration: String,
    policy: Record,
}

impl Access {
    // Resolve the exact live assignment. The owner may still disable a
    // listing grant after its worker lease or its directory disappears.
    fn load(
        s: &OrchestrationStore,
        principal: &AuthenticatedPrincipal,
        args: &Value,
        vault: u64,
        now: i64,
    ) -> Result<Self> {
        let (target, grant) = unix::target(s, principal, args, now, vault)?;
        unix::authorize(s, &target, &grant, ".", vault, now)?;
        let policy = Record::load(s, &target, now)?;
        let lineage = grant_lineage::dispatch_binding(s, &target.run, &target.dispatch, now)?;
        let registration: String = s
            .conn
            .query_row(
                "SELECT json_array(w.id,w.repo_root,w.branch,w.base_commit,w.created_at,
               t.agent_id,t.branch,t.created_at,r.created_at,d.attempt_seq)
             FROM tasks t JOIN runs r ON r.id=t.run_id
             JOIN dispatches d ON d.id=t.active_dispatch_id AND d.task_id=t.id
             JOIN worktrees w ON w.owner_dispatch_id=d.id AND w.task_id=t.id AND w.run_id=r.id
             WHERE t.id=?1 AND r.id=?2 AND d.id=?3 AND w.worktree_path=?4 AND w.quarantined=0
               AND r.coordinator_principal='desktop-human' AND r.state='active'
               AND t.role='worker' AND json_extract(t.spec_json,'$.approvedBy')='desktop-human'
               AND t.parent_task_id IS NULL AND t.agent_id=d.agent_id",
                params![
                    target.task,
                    target.run,
                    target.dispatch,
                    grant.worktree_root
                ],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        Ok(Self {
            target,
            grant,
            lineage,
            registration,
            policy,
        })
    }

    fn authority(&self, op: &str, vault: u64) -> String {
        digest(json!([
            "directory.approval.v1",
            op,
            vault,
            self.target.run,
            self.target.task,
            self.target.dispatch,
            self.target.epoch,
            self.target.root,
            self.grant,
            self.lineage,
            self.registration
        ]))
    }
}

impl Record {
    pub(super) fn path(&self, path: &str) -> Result<()> {
        if self.withdrawn()
            || self
                .restriction()
                .is_some_and(|(op, r)| r.path != digest(json!(["path", op, path])))
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn inventory(&self, revision: &[u8; 32], entries: usize) -> Result<()> {
        if self.withdrawn()
            || self.restriction().is_some_and(|(op, r)| {
                r.entries != entries || r.snapshot != digest(json!(["snapshot", op, revision]))
            })
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn cursor(&self, ordinary: String) -> String {
        if self.restriction().is_some() {
            digest(json!(["directory.restricted.v1", ordinary, self.receipt]))
        } else {
            ordinary
        }
    }
}

// The ordinary read and release routines enforce the persisted path,
// snapshot and withdrawal. Check the live in-memory authority before even
// reading a restricted directory, and once more after the release read.
pub(in crate::orchestration) fn guard(
    owner: &OrchestrationService,
    s: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    args: &Value,
    vault: u64,
) -> Result<()> {
    let now = s.authorization_now(now_ms());
    let (target, _) = unix::target(s, principal, args, now, vault)?;
    let prior = Record::load(s, &target, now)?;
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(denied)?;
    prior.path(path)?;
    let Some((op, restricted)) = prior.restriction() else {
        return Ok(());
    };
    let access = Access::load(s, principal, args, vault, now)?;
    let lease = live_worker(owner, principal, &target, now)?;
    if !owner.is_primary_writer()
        || owner.is_read_only()
        || owner.is_vault_locked()
        || owner.vault_epoch() != vault
        || owner.generation() != s.generation()
        || access.policy != prior
        || access.target != target
        || restricted.lease != digest(json!(["worker", op, lease.digest]))
        || !prior.matches(&access.authority(op, vault), &target)
    {
        return Err(denied());
    }
    Ok(())
}
