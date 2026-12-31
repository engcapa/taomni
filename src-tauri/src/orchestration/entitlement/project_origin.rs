//! Match the current owner, project and direct dispatch against their
//! original creation events. Never disclose project paths, task titles,
//! provider-specific models, session IDs, policy names or login keys.
use super::{OrchestrationStore, Result, Statement, changed, fingerprint, json, params};
use crate::orchestration::supervisor_actors::resolve_provider_model;
use serde_json::Value;

#[derive(PartialEq, Eq)]
pub(super) struct Assignment {
    pub project: [u8; 32],
    pub lead: &'static str,
    pub state: String,
    binding: [u8; 32],
}

struct Created {
    seq: i64,
    revision: i64,
    view: Value,
}

fn created(s: &OrchestrationStore, run: &str, id: &str, at: i64, kind: &str) -> Result<Created> {
    // Task promotions can also produce task.ready. Only revision 1 can
    // attest original membership. The claim has its own entity ID.
    let mut q = s
        .conn
        .prepare(
            "SELECT seq,run_id,revision,created_at,
             CASE WHEN length(CAST(projection_json AS BLOB))<=65536 THEN projection_json END
          FROM events WHERE generation=?1 AND entity_id=?2
           AND event_type IN ('run.created','task.created','task.ready','dispatch.claimed')
           AND ((?3='task' AND event_type IN ('task.created','task.ready') AND revision=1)
                OR event_type=?3)
          ORDER BY seq LIMIT 2",
        )
        .map_err(|_| changed())?;
    let mut rows = q
        .query(params![s.generation(), id, kind])
        .map_err(|_| changed())?;
    let row = rows.next().map_err(|_| changed())?.ok_or_else(changed)?;
    let owner: String = row.get(1).map_err(|_| changed())?;
    let when: i64 = row.get(3).map_err(|_| changed())?;
    let raw: String = row.get(4).map_err(|_| changed())?;
    let result = Created {
        seq: row.get(0).map_err(|_| changed())?,
        revision: row.get(2).map_err(|_| changed())?,
        view: serde_json::from_str(&raw).map_err(|_| changed())?,
    };
    if owner != run || when != at || rows.next().map_err(|_| changed())?.is_some() {
        return Err(changed());
    }
    Ok(result)
}

struct Entry {
    project: String,
    lead: String,
    state: String,
    base: String,
    start: i64,
    policy: String,
    task: String,
    agent: String,
    branch: String,
    assigned: i64,
    dispatched: i64,
    attempt: i64,
    binding: String,
}

fn read(s: &OrchestrationStore, run: &str, dispatch: &str) -> Result<Entry> {
    s.conn
        .query_row(
            "SELECT r.project_id,r.lead_agent,r.state,r.base_ref,r.created_at,
           json_array(r.policy_version,r.pinned_repo_root,r.pinned_base_commit,r.settled_at),
           t.id,t.agent_id,t.branch,t.created_at,d.created_at,d.attempt_seq,
           json_array(t.parent_task_id,t.depth,t.role,d.epoch,d.grant_set_id,d.worktree_id)
         FROM runs r JOIN tasks t ON t.run_id=r.id
         JOIN dispatches d ON d.task_id=t.id AND d.agent_id=t.agent_id
         WHERE r.id=?1 AND d.id=?2 AND r.coordinator_principal='desktop-human'
           AND d.environment_id='local' AND
             ((r.state='active' AND r.settled_at IS NULL)
               OR (r.state='settled' AND r.settled_at>=d.created_at))
           AND NOT EXISTS(SELECT 1 FROM automation_run_budgets WHERE run_id=r.id)
           AND NOT EXISTS(SELECT 1 FROM automation_billing_pins WHERE run_id=r.id)
           AND NOT EXISTS(SELECT 1 FROM tasks other WHERE other.run_id=r.id AND (
             json_extract(other.spec_json,'$.kind') IN ('cron','webhook')
             OR json_type(other.spec_json,'$.triggerId') IS NOT NULL
             OR json_type(other.spec_json,'$.slotSec') IS NOT NULL
             OR json_type(other.spec_json,'$.deliveryId') IS NOT NULL))",
            params![run, dispatch],
            |r| {
                Ok(Entry {
                    project: r.get(0)?,
                    lead: r.get(1)?,
                    state: r.get(2)?,
                    base: r.get(3)?,
                    start: r.get(4)?,
                    policy: r.get(5)?,
                    task: r.get(6)?,
                    agent: r.get(7)?,
                    branch: r.get(8)?,
                    assigned: r.get(9)?,
                    dispatched: r.get(10)?,
                    attempt: r.get(11)?,
                    binding: r.get(12)?,
                })
            },
        )
        .map_err(|_| changed())
}

pub(super) fn attest(
    s: &OrchestrationStore,
    run: &str,
    statement: &Statement,
) -> Result<(Assignment, [u8; 32], i64)> {
    let dispatch = &statement.dispatch_id;
    let entry = read(s, run, dispatch)?;
    if entry.project.is_empty()
        || entry.project.len() > 4096
        || entry.project.trim() != entry.project
        || entry.project.chars().any(char::is_control)
        || entry.start < 0
        || entry.start > entry.assigned
        || entry.assigned > entry.dispatched
        || entry.dispatched > statement.issued_at_ms
    {
        return Err(changed());
    }
    let lead = if let Some(provider) =
        crate::orchestration::provider_label::owner_provider(&entry.lead)
        && statement.identity.provider == provider
        && s.reviewed_owner_model(provider, Some(run), Some(dispatch))?
    {
        provider
    } else {
        let lead = resolve_provider_model(&entry.lead, None).map_err(|_| changed())?;
        // Report only the canonical, supported lead family. An arbitrary model
        // suffix or adapter label is not authority for a wider project review.
        if !matches!(lead.provider_instance, "claude-code" | "codex") || lead.model.is_some() {
            return Err(changed());
        }
        lead.provider_instance
    };
    let original = created(s, run, run, entry.start, "run.created")?;
    let task = created(s, run, &entry.task, entry.assigned, "task")?;
    let claim = created(s, run, dispatch, entry.dispatched, "dispatch.claimed")?;
    if original.seq >= task.seq
        || task.seq >= claim.seq
        || original.revision != 1
        || claim.revision < 2
        || original.view["runId"] != run
        || original.view["projectId"] != entry.project
        || original.view["leadAgent"] != entry.lead
        || original.view["baseRef"] != entry.base
        || original.view["state"] != "active"
        || task.view["runId"] != run
        || task.view["taskId"] != entry.task
        || task.view["agentId"] != entry.agent
        || task.view["branch"] != entry.branch
        || claim.view["taskId"] != entry.task
        || claim.view["dispatchId"] != *dispatch
        || claim.view["branch"] != entry.branch
        || claim.view["attemptSeq"] != entry.attempt
        || claim.view["slotHeld"] != true
    {
        return Err(changed());
    }
    let binding = fingerprint(&json!([
        "taomni.billing.personal-project.v1",
        s.generation(),
        run,
        entry.project,
        entry.lead,
        entry.base,
        entry.start,
        entry.state,
        entry.policy,
        original.seq,
    ]));
    let origin = fingerprint(&json!([
        "taomni.billing.project-dispatch.v1",
        binding,
        entry.task,
        entry.agent,
        entry.branch,
        task.seq,
        entry.assigned,
        dispatch,
        entry.dispatched,
        entry.attempt,
        entry.binding,
        claim.seq,
        claim.revision,
    ]));
    Ok((
        Assignment {
            project: fingerprint(&json!([
                "taomni.billing.project-alias.v1",
                s.generation(),
                entry.project
            ])),
            lead,
            state: entry.state,
            binding,
        },
        origin,
        claim.seq,
    ))
}
