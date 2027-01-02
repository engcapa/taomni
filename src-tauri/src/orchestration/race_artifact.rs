//! Read only the ledger for already verified winner events. Never resolve a
//! path or Git object. Registration says nothing about availability or merge.
use super::*;

pub(super) fn lookup(index: usize, decision: &Decision, candidate: &Candidate) -> Option<Value> {
    let slot = candidate
        .contestants
        .iter()
        .position(|m| m.task_id == decision.winner)?;
    let prefix = decision.race.strip_prefix("race-")?.get(..6)?;
    Some(json!([
        index,
        candidate.run,
        decision.winner,
        candidate.dispatch,
        format!("wt-race-{prefix}-{}", slot + 1)
    ]))
}

// A pre-provisioned checkout can predate the dispatch. Another attempt
// may use a separate checkout. Count BOTH owners and receipts to detect
// duplicates, dangling rows and conflicting IDs without choosing a latest
// row or scanning every worktree separately for every selected task.
const LEDGER: &str = "
WITH wanted AS (
  SELECT value->>0 AS pos, value->>1 AS run, value->>2 AS task, value->>3 AS dispatch,
         value->>4 AS original FROM json_each(?1)
), owners AS (
  SELECT w.owner_dispatch_id AS dispatch, count(*) AS n, min(w.id) AS id,
         max(w.quarantined<>0) AS blocked
  FROM worktrees w JOIN wanted x ON x.dispatch=w.owner_dispatch_id GROUP BY w.owner_dispatch_id
), receipts AS (
  SELECT a.dispatch_id AS dispatch, count(*) AS n, max(w.quarantined<>0) AS blocked
  FROM worktree_artifacts a JOIN wanted x ON x.dispatch=a.dispatch_id
  LEFT JOIN worktrees w ON w.id=a.worktree_id GROUP BY a.dispatch_id
)
SELECT x.pos, o.id AS checkout,
  COALESCE(o.n,0)<=1 AND COALESCE(c.n,0)=(a.worktree_id IS NOT NULL)
    AND (o.id IS NULL OR (
      w.task_id=x.task AND w.run_id=x.run AND w.repo_root=seed.repo_root AND w.base_commit=seed.base_commit
      AND w.worktree_path<>'' AND (w.id=seed.id OR
        (w.id='wt-'||x.dispatch AND w.branch='taomni/'||rtrim(seed.branch,'-')||'/'||substr(x.dispatch,1,12)
         AND w.created_at>=d.created_at AND w.worktree_path<>seed.worktree_path
         AND NOT EXISTS(SELECT 1 FROM worktrees z WHERE z.worktree_path=w.worktree_path AND z.id<>w.id)))
    )) AS consistent_owner,
  a.worktree_id IS NOT NULL AS recorded,
  a.task_id=x.task AND a.dispatch_id=x.dispatch AND w.id=a.worktree_id
    AND d.environment_id='local'
    AND a.artifact_ref='refs/taomni/artifacts/'||x.task||'/'||x.dispatch
    AND a.dirty_preserved IN (0,1) AND typeof(a.preserved_at_ms)='integer'
    AND typeof(w.created_at)='integer' AND w.created_at<=a.preserved_at_ms
    AND a.preserved_at_ms BETWEEN d.created_at AND d.settled_at
    AND (p.key IS NULL OR (p.updated_at=a.preserved_at_ms AND length(CAST(p.value_json AS BLOB))<=256))
    AS consistent_record,
  CASE WHEN json_valid(a.skipped_json) THEN CASE WHEN json_type(a.skipped_json)='array'
    AND NOT EXISTS (SELECT 1 FROM json_each(a.skipped_json) WHERE type<>'text')
    THEN json_array_length(a.skipped_json) END END AS skipped,
  a.completeness, a.tree_oid, w.base_commit, a.status_fingerprint, p.value_json
FROM wanted x
JOIN dispatches d ON d.id=x.dispatch AND d.task_id=x.task
JOIN worktrees seed ON seed.id=x.original AND seed.task_id=x.task AND seed.run_id=x.run
LEFT JOIN worktrees attempt ON attempt.id='wt-'||x.dispatch
  AND attempt.task_id=x.task AND attempt.run_id=x.run
LEFT JOIN owners o ON o.dispatch=x.dispatch
LEFT JOIN receipts c ON c.dispatch=x.dispatch
LEFT JOIN worktrees w ON w.id=o.id
LEFT JOIN worktree_artifacts a ON a.worktree_id=COALESCE(o.id,seed.id)
LEFT JOIN settings p ON p.key='artifact.retire.v1.owned.'||COALESCE(o.id,seed.id)
WHERE seed.quarantined=0 AND COALESCE(o.blocked,0)=0
  AND COALESCE(attempt.quarantined,0)=0 AND COALESCE(c.blocked,0)=0";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Publication {
    scope: String,
}

fn hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value.bytes().any(|b| b != b'0')
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn status(row: &rusqlite::Row<'_>) -> Option<&'static str> {
    if !row.get::<_, bool>("consistent_owner").ok()? {
        return None;
    }
    if !row.get::<_, bool>("recorded").ok()? {
        return row
            .get::<_, Option<String>>("value_json")
            .ok()?
            .is_none()
            .then_some("missing");
    }
    if !row.get::<_, bool>("consistent_record").ok()? {
        return None;
    }
    let base = row.get::<_, String>("base_commit").ok()?;
    let tree = row.get::<_, String>("tree_oid").ok()?;
    let fingerprint = row.get::<_, String>("status_fingerprint").ok()?;
    let skipped = row.get::<_, i64>("skipped").ok()?;
    if !matches!(base.len(), 40 | 64)
        || !hex(&base, base.len())
        || !hex(&tree, base.len())
        || (!fingerprint.is_empty() && !hex(&fingerprint, 64))
    {
        return None;
    }
    let published = row.get::<_, Option<String>>("value_json").ok()?;
    if let Some(raw) = &published {
        let stamp: Publication = serde_json::from_str(raw).ok()?;
        if !hex(&stamp.scope, 64) {
            return None;
        }
    }
    // Old migrations defaulted completeness to complete. A missing witness
    // is not enough for a complete registration. Never infer the live tree.
    match row.get::<_, String>("completeness").ok()?.as_str() {
        "complete" if skipped == 0 => Some(if published.is_some() && !fingerprint.is_empty() {
            "complete"
        } else {
            "partial"
        }),
        "partial" if published.is_none() => Some("partial"),
        _ => None,
    }
}

/// Re-resolve the exact ledger row on an explicit owner request. The
/// snapshot's status label is never accepted as a publication witness.
pub(in crate::orchestration) fn winner_tree(
    store: &OrchestrationStore,
    run: &str,
    race: &str,
    task: &str,
    dispatch: &str,
    event: &str,
) -> Result<String> {
    let decision = store
        .conn
        .query_row(DECISIONS, params![store.generation(), race], Decision::read)
        .optional()
        .map_err(|_| corrupt())?
        .ok_or_else(corrupt)?;
    if decision.winner != task || decision.seq.to_string() != event {
        return Err(corrupt());
    }
    let (candidate, _) = decision.verified(store)?;
    if candidate.run != run || candidate.dispatch != dispatch {
        return Err(corrupt());
    }
    let key = lookup(0, &decision, &candidate).ok_or_else(corrupt)?;
    let (id, complete): (String, bool) = store
        .conn
        .query_row(LEDGER, [json!([key]).to_string()], |row| {
            Ok((row.get("checkout")?, status(row) == Some("complete")))
        })
        .map_err(|_| corrupt())?;
    if !complete {
        return Err(corrupt());
    }
    Ok(id)
}

pub(super) fn project(store: &OrchestrationStore, rows: &mut [Value], keys: &[Value]) {
    if keys.is_empty() {
        return;
    }
    let Ok(mut statement) = store.conn.prepare_cached(LEDGER) else {
        return;
    };
    let Ok(mut result) = statement.query([Value::Array(keys.to_vec()).to_string()]) else {
        return;
    };
    while let Ok(Some(record)) = result.next() {
        let Some(index) = record
            .get::<_, i64>("pos")
            .ok()
            .and_then(|n| usize::try_from(n).ok())
        else {
            continue;
        };
        let Some(row) = rows.get_mut(index) else {
            continue;
        };
        let selected = &row["raceSelection"];
        let evidence = json!({
            "generation":store.generation(),"runId":row["runId"],"taskId":row["id"],
            "raceId":selected["raceId"],"dispatchId":selected["dispatchId"],"eventSeq":selected["eventSeq"],
            "status":status(record).unwrap_or("conflict")
        });
        row["raceArtifact"] = evidence;
    }
}

#[cfg(test)]
#[path = "race_artifact_tests.rs"]
mod tests;
