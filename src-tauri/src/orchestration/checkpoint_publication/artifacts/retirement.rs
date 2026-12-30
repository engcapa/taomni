//! The prior intent survives an unacknowledged Git operation. A new review
//! can record absence only, or request another conditional deletion if the
//! exact reviewed object still exists. No automatic retry or repository GC.
use super::*;

#[derive(Serialize)]
pub(super) struct Assessment {
    pub decision: Decision,
    pub intent: Option<String>,
    provenance: String,
}

pub(super) fn assess(
    s: &OrchestrationStore,
    row: &Entry,
    repo: &Repo,
    binding: &str,
    present: bool,
) -> Result<Assessment> {
    let seal = row.seal(s, repo)?;
    let owner = read(s, &row.owned_key())?;
    if owner.as_ref().is_some_and(|old| *old != seal) || journal::load(s, repo)?.is_some() {
        return Err(changed());
    }
    let provenance = digest(&(binding, seal))?;
    let intent = read(s, &row.intent_key())?
        .map(|v| {
            let id = v["id"]
                .as_str()
                .filter(|id| valid_token(id))
                .ok_or_else(changed)?;
            if v["provenance"] != provenance || owner.is_none() {
                return Err(changed());
            }
            Ok(id.to_owned())
        })
        .transpose()?;
    let decision = match (owner.is_some(), present, intent.is_some()) {
        (false, true, false) => Decision::Register,
        (true, true, _) => Decision::Remove,
        (true, false, true) => Decision::RecordAbsence,
        _ => return Err(changed()),
    };
    Ok(Assessment {
        decision,
        intent,
        provenance,
    })
}

struct Reserved {
    row: Entry,
    repo: Repo,
    binding: String,
    window: String,
    review: String,
    operation: String,
    intent: Value,
    expires: i64,
}

enum Preparation {
    Finished(Value),
    Remove(Reserved),
}

fn audit(s: &OrchestrationStore, row: &Entry, id: &str, result: &str, now: i64) -> Result<()> {
    s.conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         VALUES(?1,'desktop:main','artifact.retire.v1','ownerConfirmed',?2,?3)",
            params![id, result, now],
        )
        .map_err(|_| changed())?;
    s.append_event(
        Some(&row.run),
        &row.dispatch,
        0,
        "artifact.retirement",
        &json!({"worktreeId":row.worktree,"operationId":id,"result":result}),
        now,
    )
    .map_err(|_| changed())?;
    Ok(())
}

fn receipt(
    s: &OrchestrationStore,
    row: &Entry,
    review: &str,
    id: &str,
    status: &str,
    now: i64,
) -> Result<Value> {
    if status != "registered" {
        let removed=s.conn.execute(
            "DELETE FROM worktree_artifacts WHERE worktree_id=?1 AND task_id=?2 AND dispatch_id=?3
              AND artifact_ref=?4 AND tree_oid=?5",
            params![row.worktree,row.task,row.dispatch,row.reference,row.tree]).map_err(|_|unknown())?;
        #[cfg(unix)]
        staging::forget(s, row).map_err(|_| unknown())?;
        if removed != 1
            || s.conn
                .execute(
                    "DELETE FROM settings WHERE key IN (?1,?2)",
                    params![row.owned_key(), row.intent_key()],
                )
                .map_err(|_| unknown())?
                != 2
        {
            return Err(unknown());
        }
    }
    audit(s, row, id, status, now)?;
    Ok(
        json!({"status":status,"review":review,"operationId":id,"worktreeId":row.worktree,
        "reference":row.reference,"treeOid":row.tree,"backupsChanged":false}),
    )
}

impl Context<'_> {
    fn prepare(
        &self,
        s: &OrchestrationStore,
        worktree: &str,
        review: &str,
        decision: Decision,
        ticket: Value,
        now: i64,
    ) -> Result<Preparation> {
        let expires = ticket["expires"].as_i64().ok_or_else(changed)?;
        if ticket["worktree"] != worktree
            || ticket["decision"] != json!(decision)
            || ticket["created"]
                .as_i64()
                .is_none_or(|t| t > now || t.checked_add(TTL) != Some(expires))
            || now >= expires
        {
            return Err(changed());
        }
        let window = self.window(s, now)?;
        let row = Entry::read(s, worktree)?;
        let binding = row.check(s, &window, self.run, now)?;
        let repo = row.repository()?;
        let present = row.present(&repo)?;
        let state = assess(s, &row, &repo, &binding, present)?;
        if state.decision != decision
            || ticket["seal"] != digest(&(self.target()?, &window, &binding, &state))?
            || now_ms() >= expires
        {
            return Err(changed());
        }
        let operation = Uuid::new_v4().to_string();
        match decision {
            Decision::Register => {
                write(s, &row.owned_key(), &row.seal(s, &repo)?, now)?;
                Ok(Preparation::Finished(receipt(
                    s,
                    &row,
                    review,
                    &operation,
                    "registered",
                    now,
                )?))
            }
            Decision::RecordAbsence => {
                let previous = state.intent.ok_or_else(changed)?;
                Ok(Preparation::Finished(receipt(
                    s,
                    &row,
                    review,
                    &previous,
                    "absenceRecorded",
                    now,
                )?))
            }
            Decision::Remove => {
                let intent = json!({"id":operation,"provenance":state.provenance});
                write(s, &row.intent_key(), &intent, now)?;
                audit(s, &row, &operation, "pending", now)?;
                Ok(Preparation::Remove(Reserved {
                    row,
                    repo,
                    binding,
                    window: digest(&window)?,
                    review: review.into(),
                    operation,
                    intent,
                    expires,
                }))
            }
        }
    }

    pub(super) fn apply(&self, worktree: &str, review: &str, decision: Decision) -> Result<Value> {
        let ticket = self
            .service
            .commit_admitted(COMMAND, self.epoch, |s| self.consume(s, review))?;
        let prepared = self.service.commit_admitted(COMMAND, self.epoch, |s| {
            self.prepare(s, worktree, review, decision, ticket, now_ms())
        })?;
        let reserved = match prepared {
            Preparation::Finished(view) => return Ok(view),
            Preparation::Remove(plan) => plan,
        };
        let mut guard = None;
        let result = self.service.commit(|s| {
            let row = &reserved.row;
            let repo = &reserved.repo;
            let check = || -> Result<()> {
                let now = now_ms();
                let window = self.window(s, now)?;
                if now >= reserved.expires
                    || reserved.window != digest(&window)?
                    || Entry::read(s, &row.worktree)? != *row
                    || row.check(s, &window, self.run, now)? != reserved.binding
                    || read(s, &row.intent_key())?.as_ref() != Some(&reserved.intent)
                    || read(s, &row.owned_key())? != Some(row.seal(s, repo)?)
                    || journal::load(s, repo)?.is_some()
                    || !row.present(repo)?
                {
                    return Err(changed());
                }
                Ok(())
            };
            check()?;
            refs::retire_artifact(repo, &row.reference, &row.tree, || {
                check()?;
                guard = Some(self.service.authority_guard(COMMAND, self.epoch)?);
                if now_ms() >= reserved.expires {
                    return Err(changed());
                }
                Ok(())
            })?;
            if row.present(repo).map_err(|_| unknown())? {
                return Err(unknown());
            }
            receipt(
                s,
                row,
                &reserved.review,
                &reserved.operation,
                "removed",
                now_ms(),
            )
            .map_err(|_| unknown())
        });
        drop(guard);
        result
    }
}
