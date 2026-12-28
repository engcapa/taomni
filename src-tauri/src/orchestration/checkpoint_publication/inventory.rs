//! Quota ownership comes from the publication receipt and the current Git
//! namespace together. An unrecognized entry counts but cannot be pruned.
use super::*;
use refs::{Inventory, PREFIX, Repo};

const OWNED: &str = "checkpoint.owned.v1.";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Prior {
    pub reference: String,
    pub thread: String,
    pub turn: String,
    pub tree: String,
    pub created: i64,
    pub root: String,
    pub completeness: String,
    pub skipped: String,
}

impl Prior {
    fn key(&self) -> String {
        format!(
            "{OWNED}{}",
            hex::encode(Sha256::digest(self.reference.as_bytes()))
        )
    }

    fn binding(&self, s: &OrchestrationStore, repo: &Repo) -> Result<Value> {
        Ok(json!({"generation":s.generation(),"identity":repo.identity,
            "proof":digest(&(repo,self))?}))
    }

    fn owned(&self, s: &OrchestrationStore, repo: &Repo) -> Result<bool> {
        Ok(self.root == checked_path(&repo.root)?
            && self.created >= 0
            && self.reference == name(&self.thread, &self.turn)?
            && matches!(self.completeness.as_str(), "complete" | "partial")
            && read(s, &self.key())? == Some(self.binding(s, repo)?))
    }

    pub(super) fn remove(&self, s: &OrchestrationStore, repo: &Repo) -> Result<()> {
        if !self.owned(s, repo)? {
            return Err(changed());
        }
        let deleted=s.conn.execute(
            "DELETE FROM checkpoints WHERE ref_name=?1 AND tree_oid=?2 AND thread_id=?3
                AND turn_id=?4 AND created_at=?5 AND repo_root=?6 AND completeness=?7 AND skipped_json=?8",
            params![self.reference,self.tree,self.thread,self.turn,self.created,self.root,self.completeness,self.skipped]
        ).map_err(|_|unknown())?;
        if deleted != 1
            || s.conn
                .execute("DELETE FROM settings WHERE key=?1", [self.key()])
                .map_err(|_| unknown())?
                != 1
        {
            return Err(unknown());
        }
        Ok(())
    }

    fn from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            reference: r.get(0)?,
            thread: r.get(1)?,
            turn: r.get(2)?,
            tree: r.get(3)?,
            created: r.get(4)?,
            root: r.get(5)?,
            completeness: r.get(6)?,
            skipped: r.get(7)?,
        })
    }
}

const FIELDS: &str = "SELECT ref_name,thread_id,turn_id,tree_oid,created_at,repo_root,completeness,skipped_json FROM checkpoints";

pub(super) fn replay(s: &OrchestrationStore, repo: &Repo, cp: &CapturedCheckpoint) -> Result<()> {
    let row = s
        .conn
        .query_row(
            &format!("{FIELDS} WHERE ref_name=?1"),
            [&cp.ref_name],
            Prior::from_row,
        )
        .map_err(|_| changed())?;
    if !row.owned(s, repo)?
        || row.tree != cp.tree_oid
        || row.turn != cp.turn_id
        || row.thread != cp.thread_id
        || serde_json::from_str::<Vec<String>>(&row.skipped).map_err(|_| changed())?
            != cp.skipped_files
        || json!(cp.completeness) != row.completeness
    {
        return Err(changed());
    }
    verify_tree(&repo.root, &cp.ref_name, &cp.tree_oid)
}

pub(super) fn attest(
    s: &OrchestrationStore,
    repo: &Repo,
    cp: &CapturedCheckpoint,
    at: i64,
) -> Result<()> {
    let row = s
        .conn
        .query_row(
            &format!("{FIELDS} WHERE ref_name=?1"),
            [&cp.ref_name],
            Prior::from_row,
        )
        .map_err(|_| changed())?;
    if row.tree != cp.tree_oid || row.root != checked_path(&repo.root)? || row.created != at {
        return Err(changed());
    }
    write(s, &row.key(), &row.binding(s, repo)?, at)
}

// Treat even nested references as dependencies. A completed capture of
// this ref is not a separate consumer. Do not exempt restores or reviews.
const PINNED: &str = r#"
    SELECT EXISTS(SELECT 1 FROM dispatches WHERE
        (task_id=?1 AND (state!='settled' OR slot_held<>0 OR settled_at IS NULL))
        OR instr(evidence_refs_json,?2)>0 OR instr(evidence_refs_json,?3)>0)
    OR EXISTS(SELECT 1 FROM tasks WHERE (id=?1 AND active_dispatch_id IS NOT NULL)
        OR instr(spec_json,?2)>0 OR instr(spec_json,?3)>0)
    OR EXISTS(SELECT 1 FROM reviews WHERE (task_id=?1 AND state!='resolved')
        OR ?2 IN (snapshot_id,base_blob,reviewed_blob) OR ?3 IN (snapshot_id,base_blob,reviewed_blob)
        OR instr(body,?2)>0 OR instr(body,?3)>0)
    OR EXISTS(SELECT 1 FROM review_snapshots WHERE (task_id=?1 AND snapshot_id=?4)
        OR ?2 IN (snapshot_id,base_blob,reviewed_blob,base_commit,viewed_blob)
        OR ?3 IN (snapshot_id,base_blob,reviewed_blob,base_commit,viewed_blob)
        OR instr(diff_lines_json,?2)>0 OR instr(diff_lines_json,?3)>0)
    OR EXISTS(SELECT 1 FROM worktree_artifacts
        WHERE (?5 IS NULL AND tree_oid=?3) OR (artifact_ref=?2 AND worktree_id IS NOT ?5))
    OR EXISTS(SELECT 1 FROM worktrees WHERE task_id=?1 AND quarantined<>0)
    OR EXISTS(SELECT 1 FROM pr_watches WHERE terminated=0 AND (task_id=?1 OR head_oid=?3 OR base_ref=?2))
    OR EXISTS(SELECT 1 FROM approvals WHERE (task_id=?1 AND state IN ('open','allowed') AND consumed_at IS NULL)
        OR instr(preview_json,?2)>0 OR instr(preview_json,?3)>0
        OR instr(canonical_args_json,?2)>0 OR instr(canonical_args_json,?3)>0
        OR instr(action_binding_json,?2)>0 OR instr(action_binding_json,?3)>0)
    OR EXISTS(SELECT 1 FROM effects WHERE (task_id=?1 AND state NOT IN ('confirmed','failed'))
        OR instr(target_ref,?2)>0 OR instr(target_ref,?3)>0 OR instr(evidence_ref,?2)>0
        OR instr(evidence_ref,?3)>0 OR instr(external_ref,?2)>0 OR instr(external_ref,?3)>0)
    OR EXISTS(SELECT 1 FROM handoffs WHERE (delivery_state='pending' AND (source_task_id=?1 OR target_thread=?1))
        OR instr(allowed_item_ids_json,?2)>0 OR instr(allowed_item_ids_json,?3)>0)
    OR EXISTS(SELECT 1 FROM messages WHERE instr(payload_ref,?2)>0 OR instr(payload_ref,?3)>0)
    OR EXISTS(SELECT 1 FROM idempotency_keys WHERE command!='checkpoint.capture'
        AND (instr(receipt_json,?2)>0 OR instr(receipt_json,?3)>0))
"#;

pub(super) fn pinned(s: &OrchestrationStore, row: &Prior) -> Result<bool> {
    s.conn
        .query_row(
            PINNED,
            params![
                row.thread,
                row.reference,
                row.tree,
                row.turn,
                Option::<String>::None
            ],
            |r| r.get(0),
        )
        .map_err(|_| changed())
}

pub(super) fn artifact_pinned(
    s: &OrchestrationStore,
    task: &str,
    reference: &str,
    tree: &str,
    worktree: &str,
) -> Result<bool> {
    let active: bool = s
        .conn
        .query_row(
            PINNED,
            params![task, reference, tree, Option::<String>::None, worktree],
            |r| r.get(0),
        )
        .map_err(|_| changed())?;
    if active {
        return Ok(true);
    }
    // Task dependencies can outlive the producing dispatch. Never drop an
    // input to another run, an open review or an unconsumed snapshot.
    s.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM task_deps e JOIN tasks t ON t.id=e.task_id
           JOIN runs r ON r.id=t.run_id WHERE e.depends_on_task_id=?1 AND
           (r.state!='archived' OR t.active_dispatch_id IS NOT NULL OR t.state NOT IN ('completed','cancelled','failed','circuit_broken')))
          OR EXISTS(SELECT 1 FROM checkpoints WHERE ref_name=?2 OR tree_oid=?3)
          OR EXISTS(SELECT 1 FROM idempotency_keys WHERE command='checkpoint.capture'
            AND (instr(receipt_json,?2)>0 OR instr(receipt_json,?3)>0))
          OR EXISTS(SELECT 1 FROM handoffs WHERE source_task_id=?1 AND delivery_state='pending')",
        params![task,reference,tree],|r|r.get(0)
    ).map_err(|_|changed())
}

pub(super) fn excess(refs: &Inventory, thread: &str, quota: usize) -> Result<usize> {
    if !(1..=REPO_QUOTA).contains(&quota) {
        return Err(invalid());
    }
    let prefix = format!("{PREFIX}{thread}/");
    let count = refs.keys().filter(|key| key.starts_with(&prefix)).count();
    let needed = (count + 1)
        .saturating_sub(quota)
        .max((refs.len() + 1).saturating_sub(REPO_QUOTA));
    if needed > MAX_RETIRE || needed > count {
        return Err(full());
    }
    Ok(needed)
}

pub(super) fn select(
    s: &OrchestrationStore,
    repo: &Repo,
    refs: &Inventory,
    cp: &CapturedCheckpoint,
    quota: usize,
) -> Result<Vec<Prior>> {
    if refs.contains_key(&cp.ref_name)
        || s.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM checkpoints WHERE ref_name=?1)",
                [&cp.ref_name],
                |r| r.get::<_, bool>(0),
            )
            .map_err(|_| changed())?
    {
        return Err(changed());
    }
    let needed = excess(refs, &cp.thread_id, quota)?;
    let mut chosen = Vec::new();
    if needed == 0 {
        return Ok(chosen);
    }
    let mut statement=s.conn.prepare(&format!(
        "{FIELDS} WHERE thread_id=?1 AND repo_root=?2 ORDER BY created_at ASC,rowid ASC LIMIT 501"
    )).map_err(|_|changed())?;
    let mut rows = statement
        .query(params![cp.thread_id, checked_path(&repo.root)?])
        .map_err(|_| changed())?;
    while let Some(r) = rows.next().map_err(|_| changed())? {
        let row = Prior::from_row(r).map_err(|_| changed())?;
        if refs.get(&row.reference) == Some(&row.tree) && row.owned(s, repo)? && !pinned(s, &row)? {
            chosen.push(row);
            if chosen.len() == needed {
                return Ok(chosen);
            }
        }
    }
    Err(full())
}
