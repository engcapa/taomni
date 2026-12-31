//! The owner selects one terminal task. Establish settlement from current
//! relations and both events, not a title, a badge, or a worker message.
use super::*;
use crate::orchestration::{
    contract::AuthenticatedPrincipal,
    domain_auth::{authorize_domain_action, dispatch_has_public_code_egress},
    policy::{GrantScope, SensitivityLabel},
};
use rusqlite::params;
use sha2::{Digest, Sha256};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Source {
    pub operation: String,
    pub binding: String,
    run_state: String,
}

fn digest(data: Value) -> String {
    hex::encode(Sha256::digest(data.to_string().as_bytes()))
}

pub(super) fn grant(epoch: u64, expires: i64) -> GrantScope {
    GrantScope {
        actions: [ACTION.into()].into_iter().collect(),
        permitted_labels: [SensitivityLabel::Internal].into_iter().collect(),
        permitted_destinations: ["local:desktop".into()].into_iter().collect(),
        worktree_root: None,
        expires_at_ms: expires,
        vault_epoch: epoch,
    }
}

pub(super) fn scope(store: &OrchestrationStore, epoch: u64, expires: i64) -> Result<()> {
    let now = now_ms();
    let principal = AuthenticatedPrincipal::desktop_human("main", now);
    let exact = grant(epoch, expires);
    if dispatch_has_public_code_egress(store, &principal, &exact)? {
        return Err(denied());
    }
    authorize_domain_action(
        store,
        &exact,
        ACTION,
        &[SensitivityLabel::Internal],
        "local:desktop",
        None,
        epoch,
        now,
    )
}

pub(super) fn load(store: &OrchestrationStore, target: &Target) -> Result<Source> {
    target.check()?;
    let mut statement = store.conn.prepare(
        "SELECT r.project_id,r.base_ref,r.lead_agent,r.policy_version,r.created_at,r.state,
                t.agent_id,t.created_at,t.branch,d.id,d.epoch,d.created_at,d.settled_at,
                c.seq,c.projection_json,e.seq,e.projection_json,
                t.spec_json,t.requested_scope_json,d.grant_set_id,d.worktree_id
         FROM tasks t JOIN runs r ON r.id=t.run_id
         JOIN dispatches d ON d.task_id=t.id AND d.attempt_seq=t.attempt_count
         JOIN events c ON c.entity_id=d.id AND c.event_type='dispatch.claimed'
         JOIN events e ON e.entity_id=d.id AND e.event_type='dispatch.settled'
         WHERE t.id=?1 AND t.run_id=?2 AND t.revision=?3 AND t.attempt_count=?4
           AND t.state=?5 AND t.updated_at=?6 AND t.active_dispatch_id IS NULL
           AND t.parent_task_id IS NULL AND t.depth=0 AND t.role='worker'
           AND COALESCE(json_extract(t.spec_json,'$.planOnly'),0)=0
           AND r.coordinator_principal='desktop-human' AND r.state IN ('active','settled')
           AND r.created_at<=t.created_at AND t.created_at<=d.created_at
           AND d.created_at<=d.settled_at AND d.settled_at=t.updated_at
           AND d.state='settled' AND d.slot_held=0 AND d.fenced_at IS NULL
           AND d.agent_id=t.agent_id AND d.environment_id='local' AND d.depth=0
           AND d.submission='accepted' AND d.epoch>0
           AND ((t.state='completed' AND d.outcome='succeeded') OR
                (t.state='failed' AND d.outcome='failed'))
           AND length(t.spec_json)<=131072 AND length(t.requested_scope_json)<=32768
           AND c.event_type IN ('dispatch.claimed','dispatch.settled')
           AND e.event_type IN ('dispatch.claimed','dispatch.settled')
           AND c.generation=?7 AND c.run_id=r.id AND c.created_at=d.created_at
           AND e.generation=c.generation AND e.run_id=r.id AND e.created_at=d.settled_at
           AND e.revision=2 AND c.revision>0 AND c.revision<t.revision AND c.seq<e.seq
           AND NOT EXISTS(SELECT 1 FROM dispatches other WHERE other.task_id=t.id
             AND other.id<>d.id AND (other.attempt_seq>=d.attempt_seq OR other.slot_held<>0
             OR other.state IN ('starting','active','stopping')))
           AND NOT EXISTS(SELECT 1 FROM effects f WHERE f.dispatch_id=d.id
             AND f.state NOT IN ('confirmed','failed'))
           AND NOT EXISTS(SELECT 1 FROM events x WHERE x.entity_id=d.id
             AND x.event_type IN ('dispatch.claimed','dispatch.settled') AND x.seq NOT IN (c.seq,e.seq))
         LIMIT 2"
    ).map_err(|_| denied())?;
    let mut rows = statement
        .query(params![
            target.task_id,
            target.run_id,
            target.revision.parse::<i64>().map_err(|_| denied())?,
            target.attempt,
            target.state.wire(),
            target.updated_at_ms,
            store.generation()
        ])
        .map_err(|_| denied())?;
    let row = rows.next().map_err(|_| denied())?.ok_or_else(denied)?;
    let text = |i: usize| row.get::<_, String>(i).map_err(|_| denied());
    let number = |i: usize| row.get::<_, i64>(i).map_err(|_| denied());
    let dispatch = text(9)?;
    if !id(&dispatch, "disp-") || target.updated_at_ms > now_ms() {
        return Err(denied());
    }
    let raw_claim = text(14)?;
    let raw_settle = text(16)?;
    if raw_claim.len() > 16_384 || raw_settle.len() > 64_000 {
        return Err(denied());
    }
    let claimed: Value = serde_json::from_str(&raw_claim).map_err(|_| denied())?;
    let settled: Value = serde_json::from_str(&raw_settle).map_err(|_| denied())?;
    if claimed
        != json!({"dispatchId":dispatch,"taskId":target.task_id,
        "attemptSeq":target.attempt,"branch":text(8)?,"slotHeld":true})
        || settled
            != json!({"dispatchId":dispatch,"taskId":target.task_id,
            "taskState":target.state.wire(),"promotedTasks":settled["promotedTasks"]})
        || !settled["promotedTasks"].as_array().is_some_and(|items| {
            items
                .iter()
                .all(|item| item.as_str().is_some_and(|key| id(key, "task-")))
        })
        || claimed.to_string() != raw_claim
        || settled.to_string() != raw_settle
    {
        return Err(denied());
    }
    // A revision change or a substituted dispatch can never mint another
    // operation for the same attempt. The detailed proof still has to match.
    let operation = format!(
        "notice.{}",
        digest(json!([
            "notice.task.v1",
            target.run_id,
            target.task_id,
            target.attempt
        ]))
    );
    let binding = digest(json!([
        "notice.task.status.v1",
        store.generation(),
        target,
        text(0)?,
        text(1)?,
        text(2)?,
        text(3)?,
        number(4)?,
        text(6)?,
        number(7)?,
        text(8)?,
        dispatch,
        number(10)?,
        number(11)?,
        number(12)?,
        number(13)?,
        raw_claim,
        number(15)?,
        raw_settle,
        text(17)?,
        text(18)?,
        text(19)?,
        text(20)?
    ]));
    let run_state = text(5)?;
    if rows.next().map_err(|_| denied())?.is_some() {
        return Err(denied());
    }
    Ok(Source {
        operation,
        binding,
        run_state,
    })
}
