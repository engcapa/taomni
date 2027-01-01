//! Owner-only facts for the task feed. A gate can block a future claim, but
//! does not revoke an action already issued. No decision or grant is inferred.
use crate::orchestration::contract::TaskState;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[cfg(test)]
#[path = "task_barriers_tests.rs"]
mod tests;

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Flow {
    blocked_downstream: u32,
    // Failed, cancelled and circuit-broken predecessors are a subset of
    // waiting_on. A retry can still change their outcome.
    waiting_on: u32,
    failed_dependencies: u32,
    gates: Gates,
}

#[derive(Default, Serialize)]
struct Gates {
    open: u32,
    denied: u32,
    expired: u32,
    approved: u32,
}

struct Node<'a> {
    run: &'a str,
    state: Option<TaskState>,
    dependencies: &'a [Value],
}

fn key(value: &Value) -> Option<&str> {
    value.as_str().filter(|value| !value.is_empty())
}

fn counts(conn: &Connection, tasks: &[Value], now: i64) -> Option<Vec<Option<Flow>>> {
    // Each other task can contribute at most once to each dependency count.
    u32::try_from(tasks.len()).ok()?;
    let mut index = HashMap::with_capacity(tasks.len());
    let mut nodes = Vec::with_capacity(tasks.len());
    let mut flows = Vec::with_capacity(tasks.len());
    for (i, task) in tasks.iter().enumerate() {
        if index.insert(key(&task["id"])?, i).is_some() {
            return None;
        }
        let state = TaskState::deserialize(&task["state"]).ok();
        nodes.push(Node {
            run: key(&task["runId"])?,
            state,
            dependencies: task["dependsOn"].as_array()?,
        });
        flows.push(state.map(|_| Flow::default()));
    }

    // Snapshot rows contain all task_deps before any UI filtering. Match the
    // pending states promoted by dispatch settlement, never parentage, order
    // in the plan, or transitive descendants.
    for (i, task) in nodes.iter().enumerate() {
        let mut seen = HashSet::with_capacity(task.dependencies.len());
        for dependency in task.dependencies {
            let Some(&j) = index.get(key(dependency)?) else {
                flows[i] = None;
                continue;
            };
            if !seen.insert(j) {
                continue;
            }
            let source = &nodes[j];
            if i == j || task.run != source.run || task.state.is_none() || source.state.is_none() {
                flows[i] = None;
                flows[j] = None;
                continue;
            }
            if !matches!(
                task.state,
                Some(TaskState::Pending | TaskState::BlockedDependency)
            ) || source.state == Some(TaskState::Completed)
            {
                continue;
            }
            if let Some(flow) = &mut flows[j] {
                flow.blocked_downstream += 1;
            }
            if let Some(flow) = &mut flows[i] {
                flow.waiting_on += 1;
                if matches!(
                    source.state,
                    Some(TaskState::Failed | TaskState::Cancelled | TaskState::CircuitBroken)
                ) {
                    flow.failed_dependencies += 1;
                }
            }
        }
    }

    // Claim and resume inspect every gate for the target ID. Filtering the
    // SQL by run would hide conflicting rows and could report a false zero.
    let mut stmt = conn
        .prepare(
            "SELECT target_id,run_id,
            count(*) FILTER (WHERE state='open' AND (expires_at IS NULL OR expires_at>?1)),
            count(*) FILTER (WHERE state='denied'),
            count(*) FILTER (WHERE state='expired' OR (state='open' AND expires_at<=?1)),
            count(*) FILTER (WHERE state='approved'),
            count(*) FILTER (WHERE state NOT IN ('open','denied','expired','approved')
                                OR typeof(expires_at) NOT IN ('null','integer'))
         FROM gates GROUP BY target_id,run_id",
        )
        .ok()?;
    let mut rows = stmt.query([now]).ok()?;
    while let Some(row) = rows.next().ok()? {
        let target = row.get_ref(0).ok()?.as_str().ok()?;
        let Some(&i) = index.get(target) else {
            continue;
        };
        if row.get_ref(1).ok()?.as_str().ok()? != nodes[i].run || row.get::<_, i64>(6).ok()? != 0 {
            flows[i] = None;
        } else if let Some(flow) = &mut flows[i] {
            flow.gates = Gates {
                open: row.get(2).ok()?,
                denied: row.get(3).ok()?,
                expired: row.get(4).ok()?,
                approved: row.get(5).ok()?,
            };
        }
    }
    Some(flows)
}

pub(super) fn project(conn: &Connection, tasks: &mut Value, now: i64) {
    let Some(rows) = tasks.as_array_mut() else {
        return;
    };
    for row in rows.iter_mut().filter_map(Value::as_object_mut) {
        row.remove("flow");
    }
    if rows.is_empty() {
        return;
    }
    // An unavailable feed detail must not hide existing recovery controls.
    // Publish the complete set of counts or omit it, including after errors.
    if let Some(flows) = counts(conn, rows, now) {
        for (task, flow) in rows.iter_mut().zip(flows) {
            if let Some(flow) = flow {
                task["flow"] = serde_json::json!(flow);
            }
        }
    }
}
