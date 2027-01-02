//! A mailbox acknowledgment only proves receipt. Project an independent
//! disposition for the exact dispatch that acknowledged a diagnostic
//! delivery, never for the recipient task's latest attempt.
use super::{Delivery, OrchestrationStore, Value, json, params, target};
use std::collections::{BTreeMap, BTreeSet};

struct Event {
    sequence: i64,
    at: i64,
    revision: i64,
    payload: Value,
}

impl Event {
    fn precedes(&self, other: &Self) -> bool {
        self.sequence < other.sequence && self.at <= other.at
    }
    fn matches(&self, revision: i64, expected: Value) -> bool {
        self.revision == revision && self.payload == expected
    }
}

struct Reading<'a> {
    id: &'a str,
    dispatch: &'a str,
    field: &'a str,
    action: &'static str,
    reason: &'static str,
    epoch: i64,
    started: i64,
    ended: i64,
}

fn reading<'a>(
    store: &OrchestrationStore,
    row: &'a Delivery,
    source: &Value,
) -> Option<Reading<'a>> {
    let proof = &row.proof;
    let selection = &proof["selection"];
    let fields = selection["fields"].as_array()?;
    let field = fields.last()?.as_str()?;
    let envelope: Value = serde_json::from_str(&row.view.payload).ok()?;
    let item = envelope["items"].as_array()?.last()?;
    let (action, policy, reason) = match (field, item["content"].as_str()?) {
        ("readIssue", "postgresPermissions") => (
            "db.postgres.describe",
            "worker.session.postgres.v1",
            "permissions",
        ),
        ("readIssue", "postgresRoute") => (
            "db.postgres.describe",
            "worker.session.postgres.v1",
            "route",
        ),
        ("mysqlReadIssue", "mysqlPermissions") => (
            "db.mysql.describe",
            "worker.session.mysql.v1",
            "permissions",
        ),
        ("mysqlReadIssue", "mysqlRoute") => {
            ("db.mysql.describe", "worker.session.mysql.v1", "route")
        }
        ("mariadbReadIssue", "mariadbPermissions") => (
            "db.mariadb.describe",
            "worker.session.mariadb.columns.v1",
            "permissions",
        ),
        ("mariadbReadIssue", "mariadbRoute") => (
            "db.mariadb.describe",
            "worker.session.mariadb.columns.v1",
            "route",
        ),
        _ => return None,
    };
    let original = &proof["sourceRead"];
    let id = original["operationId"].as_str()?;
    let dispatch = original["dispatchId"].as_str()?;
    let started = original["startedAtMs"].as_i64()?;
    let ended = original["finishedAtMs"].as_i64()?;
    let created = source["createdAtMs"].as_i64()?;
    let scope = source["requestedScope"].as_array()?;
    if selection["purpose"] != "diagnose"
        || selection["runId"] != source["runId"]
        || selection["sourceTaskId"] != source["id"]
        || selection["fields"] != source["handoff"]["fields"]
        || selection["targetThread"] != source["handoff"]["recipient"]
        || proof["sourceState"] != "running"
        || proof["sender"] != "desktop-human"
        || proof["sourceCreatedAt"] != created
        || item["kind"] != "read_receipt"
        || item["priority"] != 1
        || scope.len() != 2
        || !scope.iter().any(|s| s == action)
        || !scope.iter().any(|s| s == "worktree:read")
        || started <= 0
        || started < created
        || started > ended
        || ended > proof["createdAtMs"].as_i64()?
    {
        return None;
    }
    // Historical evidence only. A later read or lease rotation cannot
    // authorize another delivery or replace this particular failure.
    let epoch = store.conn.query_row(
        "SELECT r.epoch FROM worker_session_receipts r JOIN worker_session_failures f USING(operation_id)
          JOIN audit_log a USING(operation_id) JOIN dispatches d ON d.id=r.dispatch_id AND d.task_id=r.task_id
          WHERE r.operation_id=?1 AND r.generation=?2 AND r.task_id=?3 AND r.dispatch_id=?4
          AND r.epoch>0 AND d.epoch>=r.epoch AND r.action=?5 AND r.state='failed' AND f.reason=?6
          AND r.started_at=?7 AND r.updated_at=?8 AND r.expires_at=?9 AND r.expires_at-r.started_at BETWEEN 1 AND 90000
          AND a.created_at=r.started_at AND a.actor='desktop:main' AND a.policy=?10
          AND a.decision='confirmed' AND a.result=f.reason AND (SELECT COUNT(*) FROM audit_log WHERE operation_id=?1)=1",
        params![
            id, store.generation(), source["id"].as_str()?, dispatch, action, reason,
            started, ended, proof["expiresAtMs"].as_i64()?, policy
        ],
        |r| r.get(0),
    ).ok()?;
    Some(Reading {
        id,
        dispatch,
        field,
        action,
        reason,
        epoch,
        started,
        ended,
    })
}

struct Attempt {
    number: i64,
    epoch: i64,
    branch: String,
    created: i64,
    settled: i64,
    outcome: String,
}

fn receiver(
    store: &OrchestrationStore,
    row: &Delivery,
    run: &str,
    task: &str,
    now: i64,
) -> Option<Attempt> {
    let dispatch = row.dispatch.as_deref()?;
    let ack = row.acked_at?;
    let actor = row.actor.as_deref()?;
    let lease = row.lease.as_ref()?;
    let (attempt, agent, created, scope): (Attempt, String, i64, String) = store.conn.query_row(
        "SELECT d.attempt_seq,d.epoch,t.branch,d.created_at,d.settled_at,d.outcome,t.agent_id,t.created_at,t.requested_scope_json
           FROM dispatches d JOIN tasks t ON t.id=d.task_id AND t.agent_id=d.agent_id
           JOIN mailboxes b ON b.id=t.id AND b.owner_id=t.id AND b.address_kind='direct' AND b.run_id=t.run_id
           JOIN handoffs h ON h.id=?1 AND h.recipient_dispatch_id=d.id AND h.target_thread=t.id
           WHERE d.id=?2 AND t.id=?3 AND t.run_id=?4 AND t.parent_task_id IS NULL AND t.role='worker'
             AND t.agent_id IN ('Codex','Claude Code','ACP · Gemini') AND COALESCE(json_extract(t.spec_json,'$.planOnly'),0)=0
             AND typeof(b.next_seq)='integer' AND b.next_seq>=?7
             AND h.recipient_ack_at=?5 AND h.updated_at=h.recipient_ack_at AND h.delivery_state='injected'
             AND d.submission='accepted' AND d.state='settled' AND d.slot_held=0 AND d.fenced_at IS NULL
             AND d.attempt_seq BETWEEN 1 AND t.attempt_count AND d.epoch>0 AND d.environment_id='local'
             AND d.created_at BETWEEN t.created_at AND ?5 AND d.settled_at BETWEEN ?5 AND ?6
             AND t.updated_at>=d.settled_at AND t.attempt_count=(SELECT MAX(attempt_seq) FROM dispatches WHERE task_id=t.id)
             AND (t.attempt_count>d.attempt_seq OR (t.active_dispatch_id IS NULL AND t.state=CASE d.outcome
               WHEN 'succeeded' THEN 'completed' WHEN 'failed' THEN 'failed' WHEN 'cancelled' THEN 'cancelled' END))
             AND NOT EXISTS(SELECT 1 FROM tasks v WHERE v.active_dispatch_id=d.id)
             AND NOT EXISTS(SELECT 1 FROM dispatches v WHERE v.task_id=t.id AND v.attempt_seq=d.attempt_seq AND v.id<>d.id)
             AND NOT EXISTS(SELECT 1 FROM effects f WHERE f.dispatch_id=d.id AND f.state IN ('unknown','prepared','dispatched'))
             AND NOT EXISTS(SELECT 1 FROM worktrees w WHERE w.task_id=t.id AND w.quarantined=1)",
        params![row.id, dispatch, task, run, ack, now, row.view.mailbox_seq],
        |r| {
            let attempt = Attempt {
                number: r.get(0)?,
                epoch: r.get(1)?,
                branch: r.get(2)?,
                created: r.get(3)?,
                settled: r.get(4)?,
                outcome: r.get(5)?,
            };
            Ok((attempt, r.get(6)?, r.get(7)?, r.get(8)?))
        },
    ).ok()?;
    let actions: BTreeSet<String> = serde_json::from_str(&scope).ok()?;
    let identity = target::digest(json!([
        store.generation(),
        run,
        task,
        agent,
        created,
        actions
    ]));
    if actor != format!("worker:{task}")
        || row.proof["targetAgent"] != agent
        || row.proof["targetAuthority"]["task"] != identity
        || lease.dispatch != target::digest(json!(dispatch))
        || lease.principal != target::digest(json!([actor, run, attempt.epoch, "cli"]))
        || row.confirmed_generation != Some(i64::try_from(row.view.consumer_generation).ok()?)
        || row.attempt < 1
        || row.view.mailbox_seq < 1
        || row.pending
    {
        return None;
    }
    Some(attempt)
}

#[path = "handoff_outcome_events.rs"]
mod events;
pub(in crate::orchestration) use events::index_receipts;

fn outcome(store: &OrchestrationStore, source: &Value, now: i64) -> Option<Value> {
    let summary = &source["handoff"];
    let task = summary["recipient"].as_str()?;
    let delivery = summary["deliveryId"].as_str()?;
    let run = source["runId"].as_str()?;
    if summary["deliveryState"] != "injected"
        || source["handoffSource"] != true
        || summary["sourceTaskId"] != source["id"]
        || summary["omittedCount"] != 0
        || !matches!(
            summary["fields"].as_array()?.last()?.as_str()?,
            "readIssue" | "mysqlReadIssue" | "mariadbReadIssue"
        )
    {
        return None;
    }
    let row = Delivery::load(store, task, delivery).ok()??;
    if summary["handoffId"] != row.id {
        return None;
    }
    let read = reading(store, &row, source)?;
    let attempt = receiver(store, &row, run, task, now)?;
    let (received, settled) = events::check(store, &row, &read, &attempt)?;
    Some(json!({
        "generation":store.generation(),"runId":run,"sourceTaskId":source["id"],
        "handoffId":row.id,"deliveryId":delivery,"recipient":task,"field":read.field,
        "attempt":attempt.number,"outcome":attempt.outcome,
        "receivedAtMs":row.acked_at,"settledAtMs":attempt.settled,
        "receivedSeq":received.to_string(),"settledSeq":settled.to_string()
    }))
}

/// Called only by the unlocked, writable main-window subscription. An
/// unverifiable attempt must never change the existing receipt projection.
pub(in crate::orchestration) fn project(store: &OrchestrationStore, tasks: &mut Value, now: i64) {
    let Some(tasks) = tasks.as_array_mut() else {
        return;
    };
    for source in tasks {
        if let Some(receipt) = outcome(store, source, now) {
            source["handoffSettlement"] = receipt;
        }
    }
}
