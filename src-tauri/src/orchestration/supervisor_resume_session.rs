//! Resolve a managed native wake before any process can receive the answer.
//! The supervisor updates one session in place. A second row does not denote
//! another historical turn and cannot supersede the first by its timestamp.
use super::super::{
    cc_actor::CcLaunchPlan, scheduler::ClaimedDispatch, store::OrchestrationStore,
    supervisor_context::task_requires_git_repo,
};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

type Worktree = (String, String, String, String, String);

pub(super) enum Origin {
    Detached,
    // A clean, verified stop of this resident actor. Missing event evidence
    // cannot be treated as if this were a previously detached process.
    Stopped(Option<String>),
}

pub(super) struct Reopen<'a> {
    pub(super) agent: &'a str,
    pub(super) provider: &'a str,
    pub(super) spec: &'a str,
    pub(super) scope: &'a str,
    pub(super) origin: Origin,
    pub(super) paid: bool,
}

fn missing() -> String {
    "orch.error.resumeContextMissing".to_owned()
}

pub(super) fn lookup(
    store: &OrchestrationStore,
    claim: &ClaimedDispatch,
    request: Reopen<'_>,
) -> Result<(Option<Worktree>, Option<String>), String> {
    if !claim.resumed || claim.epoch <= 1 {
        return Err(missing());
    }
    let spec: Value = serde_json::from_str(request.spec).map_err(|_| missing())?;
    let account: String = store.conn.query_row(
        "SELECT COALESCE(NULLIF(TRIM(json_extract(t.spec_json,'$.accountScope')),''),'default')
         FROM dispatches d JOIN tasks t ON t.id=d.task_id JOIN runs r ON r.id=t.run_id
         WHERE d.id=?1 AND t.id=?2 AND r.id=?3 AND d.epoch=?4 AND d.attempt_seq=?5
           AND d.agent_id=?6 AND t.agent_id=d.agent_id AND t.active_dispatch_id=d.id
           AND r.state='active' AND d.state='active' AND d.slot_held=1 AND d.fenced_at IS NULL
           AND t.state IN ('running','waiting_input') AND t.spec_json=?7 AND t.requested_scope_json=?8",
        params![claim.dispatch_id,claim.task_id,claim.run_id,claim.epoch,claim.attempt_seq,
            request.agent,request.spec,request.scope],
        |r|r.get(0),
    ).map_err(|_| missing())?;

    // Strict reopens retain the idle session row while the supervisor stops
    // its actor. With no such receipt require the completed detach record.
    let (foreground, liveness, original) = match &request.origin {
        Origin::Stopped(Some(session)) => ("idle", "live", Some(session)),
        Origin::Stopped(None) => return Err(missing()),
        Origin::Detached => ("hibernated", "exited_recoverable", None),
    };
    let session: Option<(Option<String>, bool)> = store
        .conn
        .query_row(
            "SELECT native_session_ref, id='sess-'||?1 AND provider=?2 AND profile_ref=?3
           AND context_generation=?4 AND submission='accepted'
           AND workspace_identity='worktree' AND resume_strategy='resume_or_resident'
           AND foreground_state=?5 AND liveness=?6
           AND (SELECT COUNT(*) FROM sessions WHERE dispatch_id=?1)=1
         FROM sessions WHERE dispatch_id=?1",
            params![
                claim.dispatch_id,
                request.provider,
                account,
                claim.epoch - 1,
                foreground,
                liveness
            ],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|_| missing())?;
    let Some((id, bound)) = session else {
        return Ok((None, None));
    };
    if !bound {
        return Err(missing());
    }
    let Some(id) = id else {
        return Ok((None, None));
    };
    let valid = match request.provider {
        "claude-code" => CcLaunchPlan::valid_resume_id(&id),
        // Codex thread IDs are opaque protocol fields, never CLI options.
        "codex" => !id.is_empty() && id.trim() == id && !id.chars().any(char::is_control),
        _ => false,
    };
    if !valid
        || original.is_some_and(|expected| expected != &id)
        || !billing_matches(store, claim, &request, &id)?
    {
        return Err(missing());
    }
    let worktree = worktree(store, claim)?;
    if worktree.is_none() && task_requires_git_repo(&spec, request.scope) {
        return Err(missing());
    }
    Ok((worktree, Some(id)))
}

fn billing_matches(
    store: &OrchestrationStore,
    claim: &ClaimedDispatch,
    request: &Reopen<'_>,
    id: &str,
) -> Result<bool, String> {
    if !request.paid {
        return store
            .conn
            .query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM dispatch_billing_pins WHERE dispatch_id=?1)
               AND NOT EXISTS(SELECT 1 FROM billing_identities WHERE dispatch_id=?1)
               AND NOT EXISTS(SELECT 1 FROM settings WHERE key='provider.slot.v1.'||?1)",
                [&claim.dispatch_id],
                |r| r.get(0),
            )
            .map_err(|_| missing());
    }
    // A paid wake already has its own claim pin. It cannot adopt a formerly
    // anonymous session, another native thread, or a different paid login.
    // Older successful turns legitimately have their own pin per epoch.
    store.conn.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM billing_identities b
           JOIN dispatch_billing_pins prior ON prior.dispatch_id=b.dispatch_id AND prior.epoch=?2-1
           JOIN dispatch_billing_pins next ON next.dispatch_id=b.dispatch_id AND next.epoch=?2
           WHERE b.dispatch_id=?1 AND b.native_session_ref=?3 AND b.profile_generation=?4
             AND json_extract(b.identity_json,'$.provider')=?5
             AND prior.profile_generation=b.profile_generation AND prior.identity_json=b.identity_json
             AND next.profile_generation=b.profile_generation AND next.identity_json=b.identity_json
             AND NOT EXISTS(SELECT 1 FROM dispatch_billing_pins p WHERE p.dispatch_id=?1 AND p.epoch>?2))",
        params![claim.dispatch_id, claim.epoch, id, store.generation(), request.provider],
        |r|r.get(0),
    ).map_err(|_| missing())
}

fn worktree(
    store: &OrchestrationStore,
    claim: &ClaimedDispatch,
) -> Result<Option<Worktree>, String> {
    // An adopted worktree keeps its original ID. Ownership is recorded on
    // the tree itself, independently of the dispatch's provisional ID.
    let mut stmt = store
        .conn
        .prepare(
            "SELECT id,repo_root,worktree_path,base_commit,branch,
                run_id=?2 AND task_id=?3 AND quarantined=0
         FROM worktrees WHERE owner_dispatch_id=?1 LIMIT 2",
        )
        .map_err(|_| missing())?;
    let mut rows = stmt
        .query_map(
            params![claim.dispatch_id, claim.run_id, claim.task_id],
            |r| {
                Ok((
                    (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?),
                    r.get::<_, bool>(5)?,
                ))
            },
        )
        .map_err(|_| missing())?;
    match rows.next().transpose().map_err(|_| missing())? {
        None => Ok(None),
        Some((tree, true)) if rows.next().is_none() => Ok(Some(tree)),
        _ => Err(missing()),
    }
}

#[cfg(test)]
#[path = "supervisor_resume_session_tests.rs"]
mod tests;
