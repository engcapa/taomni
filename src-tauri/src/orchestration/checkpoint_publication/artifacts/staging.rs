//! Optional observation of the original, ordinary linked-checkout index
//! at the two boundaries of an already-authorized artifact capture.
//! Legacy artifacts cannot be upgraded by reading their current index.
use super::*;
use crate::orchestration::{
    git_branch_read::retained::IndexWitness, worktree_mgr::ProvisionedWorktree,
};

const PREFIX: &str = "artifact.retire.v1.index.";
const POLICY: &str = "worktree.preserved.index.v1";

#[derive(PartialEq, Eq)]
pub(in crate::orchestration) struct Capture {
    epoch: u64,
    origin: String,
    proof: IndexWitness,
    // Private in-memory lifecycle, never a persisted receipt field.
    // New REF and mixed originals may not publish before the matching second
    // boundary, even if an internal caller invokes record too early.
    paired: bool,
    // Only the matching original mixed Capture may carry this exact
    // artifact target into record. Never infer it from a later row.
    mixed_publication: Option<(String, String)>,
}

fn owner(
    s: &OrchestrationStore,
    id: &str,
    task: &str,
    dispatch: &str,
    repo: &str,
    checkout: &str,
    branch: &str,
    base: &str,
) -> Result<String> {
    if !refs::segment(id)
        || id != format!("wt-{dispatch}")
        || !refs::segment(task)
        || !refs::segment(dispatch)
        || base.len() != 40
        || !refs::oid(base)
    {
        return Err(changed());
    }
    let identity:String=s.conn.query_row(
        "SELECT json_array(w.id,w.run_id,w.task_id,w.owner_dispatch_id,w.repo_root,w.worktree_path,
            w.branch,w.base_commit,w.setup_digest,w.created_at,d.epoch,d.attempt_seq,d.agent_id)
         FROM worktrees w JOIN tasks t ON t.id=w.task_id AND t.run_id=w.run_id
          JOIN dispatches d ON d.id=w.owner_dispatch_id AND d.task_id=t.id AND d.agent_id=t.agent_id
          JOIN runs r ON r.id=w.run_id AND r.coordinator_principal='desktop-human'
         WHERE w.id=?1 AND w.task_id=?2 AND w.owner_dispatch_id=?3 AND d.environment_id='local'
          AND w.repo_root=?4 AND w.worktree_path=?5 AND w.branch=?6 AND w.base_commit=?7
          AND (r.pinned_repo_root IS NULL OR r.pinned_repo_root=w.repo_root)
          AND (r.pinned_base_commit IS NULL OR r.pinned_base_commit=w.base_commit)
          AND NOT EXISTS(SELECT 1 FROM worktrees x WHERE x.id<>w.id AND
            (x.owner_dispatch_id=d.id OR x.worktree_path=w.worktree_path COLLATE NOCASE
              OR (x.repo_root=w.repo_root COLLATE NOCASE AND x.branch=w.branch COLLATE NOCASE)))",
        params![id,task,dispatch,repo,checkout,branch,base], |r| r.get(0)
    ).map_err(|_|changed())?;
    digest(&("worktree.index.owner.v1", s.generation(), identity))
}

fn entry_owner(s: &OrchestrationStore, row: &Entry) -> Result<String> {
    owner(
        s,
        &row.worktree,
        &row.task,
        &row.dispatch,
        &row.root,
        &row.checkout,
        &row.branch,
        &row.base,
    )
}

fn audit_id(s: &OrchestrationStore, id: &str) -> Result<String> {
    digest(&(POLICY, s.generation(), id))
}

fn seal(s: &OrchestrationStore, row: &Entry, proof: &IndexWitness) -> Result<String> {
    let published = read(s, &row.owned_key())?.ok_or_else(changed)?;
    digest(&(POLICY, entry_owner(s, row)?, row, published, proof))
}

impl Capture {
    pub(in crate::orchestration) fn start(
        service: &OrchestrationService,
        wt: &ProvisionedWorktree,
        task: &str,
        dispatch: &str,
    ) -> Option<Self> {
        Self::boundary(service, wt, task, dispatch, None).map(|(proof, _)| proof)
    }

    fn boundary(
        service: &OrchestrationService,
        wt: &ProvisionedWorktree,
        task: &str,
        dispatch: &str,
        publication: Option<(&str, &str)>,
    ) -> Option<(Self, Option<String>)> {
        let epoch = service.vault_epoch();
        let live = || {
            service.is_primary_writer()
                && !service.is_frozen()
                && !service.is_vault_locked()
                && service.vault_epoch() == epoch
        };
        if !live() {
            return None;
        }
        let origin = {
            let store = service.store_guard().ok()?;
            if store.generation() != service.generation()
                || read(&store, &format!("worktree.cleanup.v1.{}", wt.worktree_id))
                    .ok()?
                    .is_some()
            {
                return None;
            }
            let current: bool = store
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM worktrees WHERE id=?1 AND quarantined=0)",
                    [&wt.worktree_id],
                    |r| r.get(0),
                )
                .ok()?;
            if !current {
                return None;
            }
            owner(
                &store,
                &wt.worktree_id,
                task,
                dispatch,
                wt.repo_root.to_str()?,
                wt.worktree_path.to_str()?,
                &wt.branch,
                &wt.base_commit,
            )
            .ok()?
        };
        let (proof, published) = IndexWitness::capture_for(
            &wt.repo_root,
            &wt.worktree_path,
            &wt.branch,
            &mut || live(),
            publication,
        )
        .ok()?;
        live().then_some((
            Self {
                origin,
                epoch,
                proof,
                paired: false,
                mixed_publication: None,
            },
            published,
        ))
    }

    pub(in crate::orchestration) fn matched(
        mut self,
        service: &OrchestrationService,
        wt: &ProvisionedWorktree,
        task: &str,
        dispatch: &str,
        reference: &str,
        tree: &str,
    ) -> Option<Self> {
        let mixed = self.proof.mixed_conflicts();
        if mixed
            && (reference != format!("{}{task}/{dispatch}", refs::ARTIFACTS)
                || tree.len() != 40
                || !refs::oid(tree))
        {
            return None;
        }
        let (after, publication) =
            Self::boundary(service, wt, task, dispatch, Some((reference, tree)))?;
        if after.epoch != self.epoch
            || after.origin != self.origin
            || !self.proof.pair(&after.proof, publication)
        {
            return None;
        }
        self.paired = true;
        if mixed {
            self.mixed_publication = Some((reference.to_owned(), tree.to_owned()));
        }
        Some(self)
    }

    pub(in crate::orchestration) fn record(
        &self,
        service: &OrchestrationService,
        s: &OrchestrationStore,
        id: &str,
        at: i64,
    ) -> Result<()> {
        if service.generation() != s.generation()
            || !service.is_primary_writer()
            || service.is_frozen()
            || service.is_vault_locked()
            || service.vault_epoch() != self.epoch
        {
            return Ok(());
        }
        if (self.proof.ref_conflicts() && (!self.paired || !self.proof.ref_receipt_ready()))
            || (self.proof.mixed_conflicts() && (!self.paired || !self.proof.mixed_receipt_ready()))
        {
            return Err(changed());
        }
        let row = Entry::read(s, id)?;
        if !row.dirty || row.preserved != at || entry_owner(s, &row)? != self.origin {
            return Err(changed());
        }
        if self.proof.mixed_conflicts() {
            publish_bound(
                s,
                &row,
                &self.proof,
                self.mixed_publication
                    .as_ref()
                    .map(|(reference, tree)| (reference.as_str(), tree.as_str())),
            )
        } else {
            publish(s, &row, &self.proof)
        }
    }
}

pub(super) fn publish(s: &OrchestrationStore, row: &Entry, proof: &IndexWitness) -> Result<()> {
    // Preserve the older internal helper, but no caller may publish a
    // mixed receipt without the actual original Capture lifecycle.
    publish_bound(s, row, proof, None)
}

fn publish_bound(
    s: &OrchestrationStore,
    row: &Entry,
    proof: &IndexWitness,
    matched_mixed: Option<(&str, &str)>,
) -> Result<()> {
    if (proof.ref_conflicts() && !proof.ref_receipt_ready())
        || (proof.mixed_conflicts()
            && (!proof.mixed_receipt_ready()
                || matched_mixed != Some((row.reference.as_str(), row.tree.as_str()))))
    {
        return Err(changed());
    }
    let op = audit_id(s, &row.worktree)?;
    let digest = seal(s, row, proof)?;
    let raw = json!({"proof":proof,"seal":digest}).to_string();
    if (proof.ref_conflicts() || proof.mixed_conflicts()) && raw.len() > 512 {
        return Err(changed());
    }
    let saved = s
        .conn
        .execute(
            "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
            params![format!("{PREFIX}{}", row.worktree), raw, row.preserved],
        )
        .map_err(|_| changed())?;
    let audit = s
        .conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
          SELECT ?1,'core:checkpoint',?2,'captured',?3,?4 WHERE NOT EXISTS
          (SELECT 1 FROM audit_log WHERE operation_id=?1)",
            params![op, POLICY, digest, row.preserved],
        )
        .map_err(|_| changed())?;
    if (saved, audit) != (1, 1) {
        return Err(changed());
    }
    Ok(())
}

// A missing half, duplicate decision, stale source or changed epoch is
// a damaged proof. Only the absence of both allows the legacy comparison.
pub(super) fn load(s: &OrchestrationStore, row: &Entry) -> Result<Option<IndexWitness>> {
    let op = audit_id(s, &row.worktree)?;
    let raw: Option<(String, i64)> = s
        .conn
        .query_row(
            "SELECT value_json,updated_at FROM settings WHERE key=?1",
            [format!("{PREFIX}{}", row.worktree)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|_| changed())?;
    let count: i64 = s
        .conn
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE operation_id=?1",
            [&op],
            |r| r.get(0),
        )
        .map_err(|_| changed())?;
    let Some((raw, at)) = raw else {
        if count == 0 {
            return Ok(None);
        }
        return Err(changed());
    };
    if raw.len() > 512 || count != 1 || row.preserved != at {
        return Err(changed());
    }
    let data: Value = serde_json::from_str(&raw).map_err(|_| changed())?;
    let proof: IndexWitness =
        serde_json::from_value(data["proof"].clone()).map_err(|_| changed())?;
    if (proof.ref_conflicts() && !proof.ref_receipt_ready())
        || (proof.mixed_conflicts() && !proof.mixed_receipt_ready())
    {
        return Err(changed());
    }
    let digest = seal(s, row, &proof)?;
    if json!({"proof":proof,"seal":digest}).to_string() != raw {
        return Err(changed());
    }
    let bound:bool=s.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?1 AND actor='core:checkpoint'
          AND policy=?2 AND decision='captured' AND result=?3 AND created_at=?4)",
        params![op,POLICY,digest,at],|r|r.get(0)
    ).map_err(|_|changed())?;
    if !bound {
        return Err(changed());
    }
    Ok(Some(proof))
}

// A later external rewrite to v2 cannot make a previously witnessed
// v3 or v4 attempt eligible for removal. Absence of both halves preserves
// legacy behavior. Damage to either half cannot supply clearance.
pub(in crate::orchestration) fn requires_hold(s: &OrchestrationStore, id: &str) -> Result<bool> {
    let recorded: bool = s
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1)
             OR EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?2)",
            params![format!("{PREFIX}{id}"), audit_id(s, id)?],
            |row| row.get(0),
        )
        .map_err(|_| changed())?;
    if !recorded {
        return Ok(false);
    }
    let row = Entry::read(s, id)?;
    let proof = load(s, &row)?.ok_or_else(changed)?;
    Ok(proof.v3() || proof.v4() || proof.conflicted())
}

// Generic retained observations must not treat a REF or mixed original as
// an older absent/index-only witness, including a missing hold marker.
// Canonical load is read-only. Valid older originals and actual absence
// of both ledger halves keep their existing behavior; damaged evidence
// cannot authorize a generic file comparison or Keep.
pub(in crate::orchestration) fn blocks_unadvertised_ref(
    s: &OrchestrationStore,
    id: &str,
) -> Result<bool> {
    let recorded: bool = s
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1)
         OR EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?2)",
            params![format!("{PREFIX}{id}"), audit_id(s, id)?],
            |row| row.get(0),
        )
        .map_err(|_| changed())?;
    if !recorded {
        return Ok(false);
    }
    let row = Entry::retained(s, id)?;
    let proof = load(s, &row)?.ok_or_else(changed)?;
    Ok(proof.ref_conflicts() || proof.mixed_conflicts())
}

// Called only by the pre-existing, separately approved artifact retirement.
pub(super) fn forget(s: &OrchestrationStore, row: &Entry) -> Result<()> {
    // Never discard damaged or unbound evidence as a side effect of
    // retiring a different resource. It is not a removal credential.
    let closed:bool=s.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM worktrees w JOIN settings c ON c.key='worktree.cleanup.v1.'||w.id
           WHERE w.id=?1 AND w.quarantined=0 AND w.owner_dispatch_id=?2 AND w.task_id=?3
             AND json_extract(c.value_json,'$.state')='removed'
             AND json_type(c.value_json,'$.stageHold') IS NULL
             AND json_type(c.value_json,'$.detached') IS NULL
             AND json_extract(c.value_json,'$.dispatch')=?2
             AND json_extract(c.value_json,'$.fingerprint')=?4
             AND json_extract(c.value_json,'$.generation')=?5)",
        params![row.worktree,row.dispatch,row.task,row.fingerprint,s.generation()],|r|r.get(0)
    ).map_err(|_|changed())?;
    if !closed {
        return Ok(());
    }
    let Ok(Some(proof)) = load(s, row) else {
        return Ok(());
    };
    let digest = seal(s, row, &proof)?;
    let raw = json!({"proof":proof,"seal":digest}).to_string();
    let removed = s
        .conn
        .execute(
            "DELETE FROM settings WHERE key=?1 AND value_json=?2 AND updated_at=?3",
            params![format!("{PREFIX}{}", row.worktree), raw, row.preserved],
        )
        .map_err(|_| changed())?;
    if removed != 1 {
        return Err(changed());
    }
    Ok(())
}
