//! Freeze the receiving task's authority without tying a delivery to a
//! short-lived CLI token. A retry needs a fresh grant and an actual Core
//! takeover of the same task. A mailbox counter alone cannot prove that.
use super::{Result, denied};
use crate::orchestration::{
    authority,
    contract::{AuthenticatedPrincipal, PrincipalRole},
    grant_lineage,
    handoff_rt::review::RECIPIENT,
    store::OrchestrationStore,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub(super) fn digest(value: Value) -> String {
    hex::encode(Sha256::digest(value.to_string().as_bytes()))
}

struct Target {
    agent: String,
    epoch: i64,
    attempt: i64,
    revision: i64,
    binding: Value,
}

fn load(
    store: &OrchestrationStore,
    run: &str,
    task: &str,
    dispatch: &str,
    now: i64,
) -> Result<Target> {
    let (agent, epoch, attempt, revision, created, scope): (String, i64, i64, i64, i64, String) =
        store
            .conn
            .query_row(
                &format!(
                    "SELECT t.agent_id,COALESCE(d.epoch,0),t.attempt_count,t.revision,
                    t.created_at,t.requested_scope_json
                FROM tasks t JOIN runs r ON r.id=t.run_id AND r.state='active'
                LEFT JOIN dispatches d ON d.id=t.active_dispatch_id
                WHERE t.id=?1 AND t.run_id=?2 AND COALESCE(d.id,'new')=?3
                  AND (d.id IS NULL OR (d.attempt_seq=t.attempt_count AND d.attempt_seq>0))
                  AND ({RECIPIENT})"
                ),
                params![task, run, dispatch],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .map_err(|_| denied())?;
    let requested: BTreeSet<String> = serde_json::from_str(&scope).map_err(|_| denied())?;
    let identity = digest(json!([
        store.generation(),
        run,
        task,
        agent,
        created,
        requested
    ]));
    let mut binding = json!({"task":identity,"attempt":attempt});
    if dispatch != "new" {
        let grant = grant_lineage::dispatch_binding(store, run, dispatch, now)?;
        let (version, grant_epoch, actions, labels, destinations): (
            String,
            i64,
            String,
            String,
            String,
        ) = store
            .conn
            .query_row(
                "SELECT g.resource_version,g.epoch,g.actions_json,g.labels_json,g.destinations_json
                 FROM dispatches d JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id
                 WHERE d.id=?1 AND g.run_id=?2",
                params![dispatch, run],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .map_err(|_| denied())?;
        let parse = |v: &str| serde_json::from_str::<BTreeSet<String>>(v).map_err(|_| denied());
        let (actions, labels, destinations) =
            (parse(&actions)?, parse(&labels)?, parse(&destinations)?);
        // A mailbox-only task can have no filesystem actions. It still
        // needs its own live internal label and local destination.
        if requested != actions
            || !labels.contains("internal")
            || !destinations.contains("local:workspace")
        {
            return Err(denied());
        }
        binding["grant"] = json!(grant);
        binding["permissions"] = json!(digest(json!([
            version,
            grant_epoch,
            actions,
            labels,
            destinations
        ])));
    }
    Ok(Target {
        agent,
        epoch,
        attempt,
        revision,
        binding,
    })
}

pub(in crate::orchestration) fn target_authority(
    store: &OrchestrationStore,
    run: &str,
    task: &str,
    dispatch: &str,
    now: i64,
) -> Result<Value> {
    Ok(load(store, run, task, dispatch, now)?.binding)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Origin {
    target_dispatch: String,
    target_revision: String,
}

fn number(value: &Value) -> Result<i64> {
    value
        .as_str()
        .and_then(|s| s.parse().ok())
        .ok_or_else(denied)
}

pub(super) fn verify(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    mailbox: &str,
    consumer: i64,
    proof: &Value,
    pending_seq: i64,
    now: i64,
) -> Result<String> {
    let caller = authority::resolve_bound_caller(store, principal)?;
    let run = &caller.run_id;
    let dispatch = &caller.dispatch_id;
    let selection = &proof["selection"];
    if principal.role != PrincipalRole::Worker
        || caller.task_id != mailbox
        || selection["targetThread"] != mailbox
        || selection["runId"] != *run
    {
        return Err(denied());
    }
    let origin: Origin = serde_json::from_value(selection.clone()).map_err(|_| denied())?;
    let old_epoch = number(&proof["targetEpoch"])?;
    let old_consumer = number(&proof["consumer"])?;
    let old_revision: i64 = origin.target_revision.parse().map_err(|_| denied())?;
    let current = load(store, run, mailbox, dispatch, now)?;
    let ready = origin.target_dispatch == "new";
    let original = origin.target_dispatch == *dispatch;
    if old_consumer < 1
        || old_consumer > consumer
        || old_revision < 1
        || current.revision < old_revision
        || proof["targetAgent"] != current.agent
        || (ready && old_epoch != 0)
        || (!ready && old_epoch < 1)
    {
        return Err(denied());
    }

    // Older, already confirmed reviews contain the dispatch, agent and
    // consumer but no separate grant fingerprint. Their signed fields and
    // all live recipient checks still apply.
    let frozen = proof.get("targetAuthority");
    if let Some(binding) = frozen {
        if binding["task"] != current.binding["task"]
            || (original && binding != &current.binding)
            || (ready && binding["attempt"] != 0)
            || (!ready && binding["permissions"] != current.binding["permissions"])
        {
            return Err(denied());
        }
    }
    let mut initial_epoch = 1;
    if original {
        initial_epoch = old_epoch;
    } else {
        // A ready recipient has no dispatch or grant until the *first*
        // claim. A later attempt must be traceable to this one or to the
        // dispatch that was active when the owner confirmed.
        let initial_attempt:i64=store.conn.query_row(
            "SELECT d.attempt_seq FROM dispatches d
             JOIN events c ON c.entity_id=d.id AND c.generation=?1 AND c.run_id=?2
                 AND c.event_type='dispatch.claimed' AND json_extract(c.projection_json,'$.taskId')=?3
                 AND json_extract(c.projection_json,'$.attemptSeq')=d.attempt_seq
             WHERE d.task_id=?3 AND d.agent_id=?4 AND d.environment_id='local'
               AND ((?5='new' AND d.attempt_seq=1 AND c.seq>?6 AND c.revision=?7)
                 OR (d.id=?5 AND d.epoch>=?8 AND c.seq<?6))",
            params![store.generation(),run,mailbox,current.agent,origin.target_dispatch,
                pending_seq,old_revision.checked_add(1).ok_or_else(denied)?,old_epoch],
            |r|r.get(0),
        ).map_err(|_|denied())?;
        if initial_attempt < 1
            || initial_attempt > current.attempt
            || (!ready && frozen.is_some_and(|v| v["attempt"] != initial_attempt))
        {
            return Err(denied());
        }
        if current.attempt > initial_attempt {
            let takeover:bool=store.conn.query_row(
                "SELECT COUNT(*)=?4-?5 FROM dispatches d
                 JOIN dispatches successor ON successor.task_id=d.task_id AND successor.attempt_seq=d.attempt_seq+1
                 WHERE d.task_id=?1 AND d.agent_id=?2 AND d.attempt_seq>=?5 AND d.attempt_seq<?4
                   AND d.state='settled' AND d.settled_at IS NOT NULL AND d.outcome IS NOT 'succeeded'
                   AND d.environment_id='local' AND EXISTS(
                     SELECT 1 FROM events retry JOIN events claim ON claim.entity_id=successor.id
                      AND claim.generation=retry.generation AND claim.run_id=?3 AND claim.seq>retry.seq
                      AND claim.event_type='dispatch.claimed'
                      AND json_extract(claim.projection_json,'$.taskId')=?1
                      AND json_extract(claim.projection_json,'$.attemptSeq')=successor.attempt_seq
                     WHERE retry.generation=?6 AND retry.entity_id=?1 AND retry.event_type='task.retried'
                       AND retry.seq>?7 AND retry.created_at>=d.settled_at)",
                params![mailbox,current.agent,run,current.attempt,initial_attempt,store.generation(),pending_seq],
                |r|r.get(0),
            ).map_err(|_|denied())?;
            if !takeover || consumer - old_consumer < current.attempt - initial_attempt {
                return Err(denied());
            }
        } else if !ready {
            return Err(denied());
        }
    }
    if current.epoch < initial_epoch {
        return Err(denied());
    }
    if current.epoch > initial_epoch {
        let resumed:bool=store.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE generation=?1 AND run_id=?2 AND entity_id=?3
             AND event_type='dispatch.resumed' AND revision=?4 AND seq>?5
             AND json_extract(projection_json,'$.dispatchId')=?3 AND json_extract(projection_json,'$.epoch')=?4)",
            params![store.generation(),run,dispatch,current.epoch,pending_seq],
            |r|r.get(0),
        ).map_err(|_|denied())?;
        if !resumed || consumer - old_consumer < current.epoch - initial_epoch {
            return Err(denied());
        }
    }
    current.binding["grant"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(denied)
}
