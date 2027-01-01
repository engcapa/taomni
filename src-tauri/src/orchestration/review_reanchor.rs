//! An owner can close a historical annotation or explicitly move its
//! text into a *new unsent draft*. Neither operation rewrites its original
//! snapshot, range, identifier or delivery batch.
use super::{
    Deserialize, OrchestrationStore, Result, Value, json, params, stale, store_err, store_msg_err,
};
use crate::orchestration::diff_review::ranges;

#[cfg(test)]
#[path = "review_reanchor_tests.rs"]
mod tests;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Resolve {
    generation: String,
    task_id: String,
    id: String,
    revision: String,
    snapshot_id: String,
    current_snapshot_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Original {
    id: String,
    revision: String,
    snapshot_id: String,
    file_path: String,
    base_blob: String,
    reviewed_blob: String,
    start_line: i64,
    end_line: i64,
    body: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Move {
    generation: String,
    task_id: String,
    id: String,
    snapshot_id: String,
    file_path: String,
    base_blob: String,
    reviewed_blob: String,
    start_line: i64,
    end_line: i64,
    reanchor: Original,
}

impl Move {
    fn original(&self) -> Resolve {
        Resolve {
            generation: self.generation.clone(),
            task_id: self.task_id.clone(),
            id: self.reanchor.id.clone(),
            revision: self.reanchor.revision.clone(),
            snapshot_id: self.reanchor.snapshot_id.clone(),
            current_snapshot_id: self.snapshot_id.clone(),
        }
    }
}

fn blob(s: &str, base: bool) -> bool {
    matches!(s.len(), 40 | 64)
        && s.bytes()
            .all(|v| v.is_ascii_hexdigit() && !v.is_ascii_uppercase())
        && (base || s.bytes().any(|v| v != b'0'))
}

impl Resolve {
    fn verify(&self, store: &OrchestrationStore) -> Result<(String, i64)> {
        let revision = self.revision.parse::<i64>().map_err(|_| stale())?;
        if revision < 1
            || revision == i64::MAX
            || revision.to_string() != self.revision
            || self.generation != store.generation()
            || self.current_snapshot_id == self.snapshot_id
        {
            return Err(stale());
        }
        // Older versions saved some snapshots without running remapping.
        // Match the same historical draft/sent predicate as project_reviews.
        let run=store.conn.query_row(
            "SELECT t.run_id FROM reviews a
             JOIN tasks t ON t.id=a.task_id JOIN runs r ON r.id=t.run_id
             JOIN review_snapshots p ON p.snapshot_id=a.snapshot_id AND p.task_id=t.id
                AND p.base_blob=a.base_blob AND p.reviewed_blob=a.reviewed_blob AND p.file_path=a.file_path
             JOIN review_snapshots c ON c.snapshot_id=?5 AND c.task_id=t.id
             WHERE a.task_id=?1 AND a.id=?2 AND a.snapshot_id=?3 AND a.revision=?4
                AND r.state IN ('active','settled') AND r.coordinator_principal='desktop-human'
                AND p.revision>0 AND c.revision>p.revision
                AND NOT EXISTS(SELECT 1 FROM review_snapshots n WHERE n.task_id=t.id
                    AND n.revision>=c.revision AND n.snapshot_id<>c.snapshot_id)
                AND (a.state='outdated' OR (a.state IN ('draft','sent') AND EXISTS(
                    SELECT 1 FROM review_snapshots n WHERE n.task_id=t.id AND n.revision>p.revision
                    AND (n.file_path=p.file_path OR n.old_path=p.file_path))))",
            params![self.task_id,self.id,self.snapshot_id,revision,self.current_snapshot_id],
            |r|r.get::<_,String>(0)).map_err(|_|stale())?;
        Ok((run, revision))
    }
}

fn copy(store: &OrchestrationStore, draft: &Move, revision: i64, now: i64) -> Result<()> {
    let original = &draft.reanchor;
    if draft.id.trim().is_empty()
        || draft.id == original.id
        || original.body.trim().is_empty()
        || original.body.len() > 8192
        || !blob(&draft.base_blob, true)
        || !blob(&draft.reviewed_blob, false)
        || !blob(&original.base_blob, true)
        || !blob(&original.reviewed_blob, false)
        || !ranges::same_file(
            store,
            &draft.task_id,
            &original.snapshot_id,
            &draft.snapshot_id,
        )?
    {
        return Err(stale());
    }
    let (old, current): (String, String) = store
        .conn
        .query_row(
            "SELECT p.diff_lines_json,c.diff_lines_json FROM review_snapshots p
         JOIN review_snapshots c ON c.task_id=p.task_id
         WHERE p.task_id=?1 AND p.snapshot_id=?2 AND c.snapshot_id=?3
           AND c.file_path=?4 AND c.base_blob=?5 AND c.reviewed_blob=?6
           AND p.file_path=?7 AND p.base_blob=?8 AND p.reviewed_blob=?9",
            params![
                draft.task_id,
                original.snapshot_id,
                draft.snapshot_id,
                draft.file_path,
                draft.base_blob,
                draft.reviewed_blob,
                original.file_path,
                original.base_blob,
                original.reviewed_blob
            ],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| stale())?;
    // Explicit line numbers select a particular occurrence even when another
    // occurrence has the same text. Deletion-only and partial ranges fail.
    if ranges::snippet(&old, original.start_line, original.end_line).is_none()
        || ranges::snippet(&current, draft.start_line, draft.end_line).is_none()
    {
        return Err(stale());
    }
    // Copy from the persisted note, never from caller-provided replacement text.
    let changed=store.conn.execute(
        "INSERT INTO reviews(id,task_id,snapshot_id,revision,base_blob,reviewed_blob,file_path,side,
                            start_line,end_line,hunk_hash,body,state,created_at)
         SELECT ?1,task_id,?2,1,?3,?4,?5,'modified',?6,?7,?4,body,'draft',?8
         FROM reviews WHERE task_id=?9 AND id=?10 AND snapshot_id=?11 AND revision=?12
           AND side='modified' AND start_line=?13 AND end_line=?14 AND body=?15
           AND state IN ('outdated','draft','sent') AND NOT EXISTS(SELECT 1 FROM reviews WHERE id=?1)",
        params![draft.id,draft.snapshot_id,draft.base_blob,draft.reviewed_blob,draft.file_path,
            draft.start_line,draft.end_line,now,draft.task_id,original.id,original.snapshot_id,
            revision,original.start_line,original.end_line,original.body]
    ).map_err(|e|store_err("create reanchored draft",e))?;
    if changed != 1 {
        return Err(stale());
    }
    Ok(())
}

pub(super) fn apply(
    store: &mut OrchestrationStore,
    cmd: &str,
    p: &Value,
    subject: &str,
    now: i64,
) -> Result<(String, u64)> {
    // dispatch_cmd verifies the exact main-window actor before idempotency.
    if subject != "desktop-human" {
        return Err(stale());
    }
    if store.conn.is_autocommit() {
        return store.atomic(|s| apply(s, cmd, p, subject, now));
    }
    let (prior, draft): (Resolve, Option<Move>) = match cmd {
        "review.resolve" => (
            serde_json::from_value(p.clone()).map_err(|_| stale())?,
            None,
        ),
        "review.annotate" => {
            let draft: Move = serde_json::from_value(p.clone()).map_err(|_| stale())?;
            (draft.original(), Some(draft))
        }
        _ => return Err(stale()),
    };
    let (run, revision) = prior.verify(store)?;
    if let Some(new) = &draft {
        copy(store, new, revision, now)?;
    }
    let changed=store.conn.execute(
        "UPDATE reviews SET state='resolved',revision=revision+1
         WHERE id=?1 AND task_id=?2 AND snapshot_id=?3 AND revision=?4 AND state IN ('outdated','draft','sent')",
        params![prior.id,prior.task_id,prior.snapshot_id,revision]
    ).map_err(|e|store_err("resolve original review",e))?;
    if changed != 1 {
        return Err(stale());
    }
    let projection = json!({"taskId":prior.task_id,
        "snapshotId":if draft.is_some(){&prior.current_snapshot_id}else{&prior.snapshot_id},
        "originalSnapshotId":prior.snapshot_id,"currentSnapshotId":prior.current_snapshot_id,
        "reanchored":draft.is_some()});
    let seq = store
        .append_event(Some(&run), &prior.task_id, 1, cmd, &projection, now)
        .map_err(|e| store_msg_err(&e))?;
    Ok((prior.task_id, seq))
}
