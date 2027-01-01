//! Historical facts for one approved implement → verify edge. No caller
//! text, worktree location, snapshot identifier or raw message is portable.
use super::{
    contract::{ErrorCode, OrchestrationError},
    handoff::HandoffItem,
    handoff_release::target_authority,
    policy::SensitivityLabel,
    store::OrchestrationStore,
    supervisor_context::load_upstream_artifacts,
};
use rusqlite::{Params, Row, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

mod plan;
mod recent;
#[cfg(test)]
pub(super) mod tests;

type Result<T> = std::result::Result<T, OrchestrationError>;

/// Do not derive Serialize. The owner proof binds the input fingerprint
/// locally. Only the individually selected items may enter the mailbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Projection {
    pub(super) task: HandoffItem,
    pub(super) decision: HandoffItem,
    pub(super) summary: Option<HandoffItem>,
    pub(super) recent: Vec<HandoffItem>,
    pub(super) earlier: u32,
    pub(super) fingerprint: String,
}

fn item(id: &str, kind: &str, content: &str, priority: u8) -> HandoffItem {
    HandoffItem {
        item_id: id.into(),
        kind: kind.into(),
        label: SensitivityLabel::Internal,
        content: content.into(),
        priority,
    }
}

fn stale() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::PreviewStale, false, "orch.error.previewStale")
}

fn digest(value: Value) -> String {
    hex::encode(Sha256::digest(value.to_string().as_bytes()))
}

fn hex_id(value: &str, size: usize) -> bool {
    value.len() == size
        && value.bytes().any(|b| b != b'0')
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// An ambiguous join (two approvals, duplicate witnesses or two registered
// owners) is not evidence for choosing either row.
fn one<T>(
    store: &OrchestrationStore,
    sql: &str,
    parameters: impl Params,
    read: impl FnOnce(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<T> {
    let mut statement = store.conn.prepare(sql).map_err(|_| stale())?;
    let mut rows = statement.query(parameters).map_err(|_| stale())?;
    let value = read(rows.next().map_err(|_| stale())?.ok_or_else(stale)?).map_err(|_| stale())?;
    if rows.next().map_err(|_| stale())?.is_some() {
        return Err(stale());
    }
    Ok(value)
}

pub(super) fn collect(
    store: &OrchestrationStore,
    run: &str,
    source: &str,
    target: &str,
    now: i64,
) -> Result<Projection> {
    if source == target || now <= 0 {
        return Err(stale());
    }
    let plan = plan::approved(store, run, now)?;
    let analysis = plan.phase(store, &plan.analysis, "analyze", None, 1)?;
    let implementation = plan.phase(store, source, "implement", Some(&plan.analysis), 2)?;
    let verification = plan.phase(store, target, "verify", Some(source), 3)?;
    let first = plan.settlement(store, &analysis, &implementation)?;
    let done = plan.settlement(store, &implementation, &verification)?;
    let authority =
        target_authority(store, run, target, &verification.dispatch, now).map_err(|_| stale())?;
    let (artifact, registered) = artifact(store, &plan, &implementation, &verification, &done)?;
    let messages = recent::read(store, run, source, done.seq, now)?;
    let commit = digest(json!([
        "taomni.portable.source.v1",
        store.generation(),
        run,
        plan.proof,
        analysis.proof,
        implementation.proof,
        verification.proof,
        first.proof,
        done.proof,
        authority,
        artifact,
        messages.proof,
        messages.earlier
    ]));
    let decision = if plan.write {
        "planChangeApproved"
    } else {
        "planReadApproved"
    };
    Ok(Projection {
        task: item("task", "task", "implementToVerify", 4),
        decision: item("decision", "decision", decision, 3),
        summary: registered.then(|| item("summary", "summary", "artifactPreserved", 2)),
        recent: messages.items,
        earlier: messages.earlier,
        fingerprint: commit,
    })
}

fn artifact(
    store: &OrchestrationStore,
    plan: &plan::Plan,
    source: &plan::Phase,
    target: &plan::Phase,
    done: &plan::Settlement,
) -> Result<(String, bool)> {
    let upstreams = load_upstream_artifacts(store, &target.task).map_err(|_| stale())?;
    let [upstream] = upstreams.as_slice() else {
        return Err(stale());
    };
    if upstream.task_id != source.task
        || upstream.integrity_error.is_some()
        || upstream.state != "completed"
    {
        return Err(stale());
    }
    // dispatches.worktree_id is a scheduler placeholder. The managed
    // checkout is registered under its owner_dispatch_id at provisioning.
    // Its on-disk directory may already have been safely removed.
    let (reference,tree,status,record,registration):(String,String,String,String,Option<String>)=one(store,
        "SELECT a.artifact_ref,a.tree_oid,a.status_fingerprint,
            json_array(a.worktree_id,a.dirty_preserved,a.snapshot_id,a.preserved_at_ms,
                       w.worktree_path,w.branch,w.created_at,w.setup_digest,
                       v.id,v.worktree_path,v.branch,v.created_at,v.setup_digest),k.value_json
         FROM worktree_artifacts a JOIN worktrees w ON w.id=a.worktree_id
             AND w.task_id=a.task_id AND w.owner_dispatch_id=a.dispatch_id
         JOIN worktrees v ON v.run_id=w.run_id AND v.task_id=?4 AND v.owner_dispatch_id=?5
         LEFT JOIN settings k ON k.key='artifact.retire.v1.owned.'||w.id
         WHERE w.run_id=?1 AND w.task_id=?2 AND w.owner_dispatch_id=?3
           AND w.id='wt-'||?3 AND v.id='wt-'||?5 AND w.quarantined=0 AND v.quarantined=0
           AND w.base_commit=?6 AND v.base_commit=?6 AND w.repo_root=?7 AND v.repo_root=?7
           AND w.worktree_path<>v.worktree_path AND length(w.worktree_path)>0 AND length(v.worktree_path)>0
           AND w.branch='taomni/task/'||?1||'/implement/'||substr(?3,1,12)
           AND v.branch='taomni/task/'||?1||'/verify/'||substr(?5,1,12)
           AND w.created_at>=?8 AND w.created_at<=a.preserved_at_ms AND a.preserved_at_ms<=?9
           AND v.created_at>=?10 AND v.created_at<=?11
           AND a.completeness='complete' AND json(a.skipped_json)='[]' AND a.dirty_preserved IN (0,1)
           AND (k.key IS NULL OR k.updated_at=a.preserved_at_ms)
           AND NOT EXISTS(SELECT 1 FROM worktrees x WHERE
                (x.owner_dispatch_id=?3 AND x.id<>w.id) OR (x.owner_dispatch_id=?5 AND x.id<>v.id))
           AND NOT EXISTS(SELECT 1 FROM worktree_artifacts other WHERE
                other.dispatch_id=?3 AND other.worktree_id<>w.id)",
        params![plan.run,source.task,source.dispatch,target.task,target.dispatch,plan.base_oid,plan.repo,
            source.claimed_at,done.at,target.claimed_at,plan.now],
        |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
    if reference != format!("refs/taomni/artifacts/{}/{}", source.task, source.dispatch)
        || upstream.artifact_ref.as_ref() != Some(&reference)
        || upstream.tree_oid.as_ref() != Some(&tree)
        || !hex_id(&tree, plan.base_oid.len())
        || !hex_id(&status, 64)
    {
        return Err(stale());
    }
    // Publication.record runs only after the writer has verified the
    // preserved tree. It is historical evidence, not a live Git inspection.
    if let Some(raw) = &registration {
        let value: Value = serde_json::from_str(raw).map_err(|_| stale())?;
        if !value["scope"].as_str().is_some_and(|v| hex_id(v, 64)) {
            return Err(stale());
        }
    }
    Ok((
        digest(json!([record, reference, tree, status, registration])),
        registration.is_some(),
    ))
}
