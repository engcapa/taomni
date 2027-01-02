//! Compare immutable trees. Checking the registered branch and reading full
//! text require separate owner requests. No working files or index are read.
use super::*;
use crate::orchestration::races::selection::winner_tree;
use std::time::{Duration, Instant};

mod branch;
mod candidate;
mod changes;
mod files;
#[cfg(test)]
mod hosted;
mod objects;
mod occupancy;
mod publication;
mod receipt;
mod save;

pub(in crate::orchestration) use save::WinnerReview;
pub(super) use save::{Step, save};

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Target {
    pub(super) subscription_id: String,
    race_id: String,
    task_id: String,
    revision: String,
    dispatch_id: String,
    event_seq: String,
}

impl Target {
    fn validate(&self) -> Result<()> {
        if ![
            &self.subscription_id,
            &self.race_id,
            &self.task_id,
            &self.dispatch_id,
        ]
        .iter()
        .all(|s| refs::segment(s))
            || ![&self.event_seq, &self.revision].iter().all(|s| {
                s.parse::<i64>()
                    .is_ok_and(|n| n > 0 && n.to_string() == **s)
            })
        {
            return Err(invalid());
        }
        Ok(())
    }

    fn ledger(&self, s: &OrchestrationStore, run: &str) -> Result<(Entry, Value)> {
        let id = winner_tree(
            s,
            run,
            &self.race_id,
            &self.task_id,
            &self.dispatch_id,
            &self.event_seq,
        )?;
        let row = Entry::read(s, &id)?;
        if row.run != run
            || row.task != self.task_id
            || row.dispatch != self.dispatch_id
            || row.reference
                != format!(
                    "refs/taomni/artifacts/{}/{}",
                    self.task_id, self.dispatch_id
                )
            || !refs::oid(&row.base)
            || !refs::oid(&row.tree)
            || row.base.len() != row.tree.len()
            || read(s, &row.intent_key())?.is_some()
        {
            return Err(changed());
        }
        // An optional run pin may narrow the recorded project and base.
        // A partial pin may not be replaced with a guessed branch or HEAD.
        let bound: bool = s
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM runs r JOIN tasks t ON t.run_id=r.id
             WHERE r.id=?1 AND t.id=?2 AND CAST(t.revision AS TEXT)=?3 AND r.project_id=?4
               AND t.state='completed'
               AND ((r.pinned_repo_root IS NULL AND r.pinned_base_commit IS NULL)
                 OR (r.pinned_repo_root=?4 AND r.pinned_base_commit=?5)))",
                params![run, self.task_id, self.revision, row.root, row.base],
                |r| r.get(0),
            )
            .map_err(|_| changed())?;
        if !bound {
            return Err(changed());
        }
        let seal = read(s, &row.owned_key())?.ok_or_else(changed)?;
        Ok((row, seal))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum View {
    Counts,
    Files,
    Candidate,
    Receipt,
}

pub(super) fn compare(
    ctx: &Context<'_>,
    target: &Target,
    against: Option<&str>,
    view: View,
) -> Result<Value> {
    target.validate()?;
    let branch_ref = against.map(branch::local_ref).transpose()?;
    let started = Instant::now();
    let check = || {
        if started.elapsed() >= Duration::from_secs(12) {
            return Err(changed());
        }
        ctx.service
            .check_race_review(&target.subscription_id, ctx.epoch)
    };
    check()?;
    let ledger = |store: &OrchestrationStore| {
        let original = target.ledger(store, ctx.run)?;
        if let Some(reference) = against {
            branch::verify_run(store, ctx.run, reference)?;
        }
        Ok::<_, OrchestrationError>(original)
    };
    let original = {
        let store = ctx.service.store_guard()?;
        check()?;
        ledger(&store)?
    };
    let (entry, seal) = &original;
    // Reconstruct the publication identity without asking Git to discover
    // a root. No process may start before the writer's seal has matched.
    let repo = objects::repository(&entry.root)?;
    let recheck = || {
        let store = ctx.service.store_guard()?;
        check()?;
        if ledger(&store)? != original || entry.seal(&store, &repo)? != *seal {
            return Err(changed());
        }
        Ok(())
    };
    recheck()?;
    let outcome = objects::compare(&repo, entry, branch_ref.as_deref(), view, ctx.epoch, check)?;
    recheck()?;
    let mut result = json!({
        "status":"compared","raceId":target.race_id,"taskId":target.task_id,
        "revision":target.revision,"dispatchId":target.dispatch_id,"eventSeq":target.event_seq,
        "changes":outcome.counts
    });
    if let (Some(expected), Some(outcome)) = (against, outcome.branch) {
        result["againstRunBase"] = json!(expected);
        result["branchReview"] = json!(outcome);
    }
    if let Some(files) = outcome.files {
        result["status"] = json!("inspected");
        result["files"] = json!(files);
    }
    if let Some(candidate) = outcome.candidate {
        result["status"] = json!("planned");
        result["candidate"] = json!(candidate);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r2781_compare_accepts_identifiers_but_no_path_ref_or_write_request() {
        let raw = json!({"subscriptionId":"sub-owner","raceId":"race-1","taskId":"task-1",
            "dispatchId":"dispatch-1","eventSeq":"9","revision":"3"});
        let accepts =
            |v: Value| serde_json::from_value::<Target>(v).is_ok_and(|v| v.validate().is_ok());
        assert!(accepts(raw.clone()));
        for (key, value) in [
            ("root", json!("/tmp")),
            ("reference", json!("main")),
            ("confirmed", json!(true)),
            ("raceId", json!("../other")),
            ("taskId", json!("refs/heads/main")),
            ("subscriptionId", json!("")),
            ("eventSeq", json!(9)),
            ("eventSeq", json!("09")),
            ("revision", json!("0")),
            ("revision", json!("9223372036854775808")),
        ] {
            let mut invalid = raw.clone();
            invalid[key] = value;
            assert!(!accepts(invalid), "{key}");
        }
    }
}
