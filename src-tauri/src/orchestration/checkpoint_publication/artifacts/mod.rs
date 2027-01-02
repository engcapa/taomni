//! One archived Git artifact per desktop-owner decision. A verification,
//! a registration of old provenance and a retirement are distinct operations.
use super::*;
use crate::orchestration::retention::document_window;

pub(in crate::orchestration) mod cleanup;
mod entry;
mod retirement;
#[cfg(unix)]
pub(in crate::orchestration) mod staging;
mod winner;
#[cfg(unix)]
pub(in crate::orchestration) use cleanup::{OfsReview, RefReview};
use entry::Entry;
pub(in crate::orchestration) use entry::Publication;
pub(in crate::orchestration) use winner::WinnerReview;
#[cfg(test)]
mod tests;

pub(crate) const COMMAND: &str = "orchestration_artifact_retirement";
const PREVIEW: &str = "artifact.retire.v1.preview";
const DAY: i64 = 86_400_000;
const LIMIT: usize = 10;

fn valid_token(text: &str) -> bool {
    Uuid::parse_str(text).is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == text)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Request {
    generation: String,
    run_id: String,
    command: Action,
}

#[derive(Deserialize)]
#[serde(
    deny_unknown_fields,
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Action {
    CompareWinner {
        target: winner::Target,
        #[serde(default)]
        against_run_base: Option<String>,
    },
    InspectWinnerFiles {
        target: winner::Target,
        against_run_base: String,
        #[serde(default)]
        preview_commit: bool,
    },
    ReviewWinnerCommit {
        target: winner::Target,
        against_run_base: String,
        object: String,
    },
    SaveWinnerCommit {
        target: winner::Target,
        against_run_base: String,
        object: String,
        review: String,
        confirmed: bool,
    },
    ReviewWinnerRecovery {
        target: winner::Target,
        against_run_base: String,
        object: String,
    },
    ConfirmWinnerRecovery {
        target: winner::Target,
        against_run_base: String,
        object: String,
        review: String,
        confirmed: bool,
    },
    CheckWinnerCommit {
        target: winner::Target,
        against_run_base: String,
    },
    CheckWinnerBranchResult {
        target: winner::Target,
        against_run_base: String,
    },
    Cleanup {
        operation: cleanup::Operation,
    },
    List {
        after: Option<String>,
    },
    Inspect {
        worktree_id: String,
    },
    Dismiss {
        review: String,
    },
    Apply {
        review: String,
        worktree_id: String,
        decision: Decision,
        confirmed: bool,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Decision {
    Register,
    Remove,
    RecordAbsence,
}

#[derive(Serialize)]
struct Window {
    archived: i64,
    days: i64,
    revision: Option<i64>,
}

struct Context<'a> {
    service: &'a OrchestrationService,
    epoch: u64,
    run: &'a str,
    #[cfg(unix)]
    index_owner: Option<&'a str>,
}

impl Context<'_> {
    fn window(&self, s: &OrchestrationStore, now: i64) -> Result<Window> {
        if self.service.is_frozen()
            || !self.service.is_primary_writer()
            || self.service.is_vault_locked()
            || self.service.vault_epoch() != self.epoch
            || self.service.generation() != s.generation()
        {
            return Err(changed());
        }
        let (archived, days, revision) = document_window(s, self.run, now)?;
        Ok(Window {
            archived,
            days,
            revision,
        })
    }

    fn target(&self) -> Result<String> {
        digest(&(
            "desktop:main",
            self.service.generation(),
            self.service.instance_id(),
            self.epoch,
            self.run,
        ))
    }

    fn page(&self, s: &OrchestrationStore, after: Option<&str>, now: i64) -> Result<Value> {
        let window = self.window(s, now)?;
        if let Some(key) = after {
            if !refs::segment(key)
                || !s
                    .conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM worktrees w WHERE id=?1 AND run_id=?2)",
                        params![key, self.run],
                        |r| r.get::<_, bool>(0),
                    )
                    .map_err(|_| invalid())?
            {
                return Err(invalid());
            }
        }
        let mut items=s.conn.prepare(
            "SELECT w.id,w.task_id,a.preserved_at_ms,a.dirty_preserved,
                    EXISTS(SELECT 1 FROM settings z WHERE z.key='artifact.retire.v1.intent.'||w.id)
             FROM worktrees w JOIN worktree_artifacts a ON a.worktree_id=w.id
             WHERE w.run_id=?1 AND w.id>?2 ORDER BY w.id LIMIT ?3"
        ).and_then(|mut q|q.query_map(params![self.run,after.unwrap_or(""),(LIMIT+1) as i64],|r|{
            Ok(json!({"worktreeId":r.get::<_,String>(0)?,"taskId":r.get::<_,String>(1)?,
                "preservedAtMs":r.get::<_,i64>(2)?,"dirty":r.get::<_,bool>(3)?,"pending":r.get::<_,bool>(4)?}))
        })?.collect::<rusqlite::Result<Vec<Value>>>()).map_err(|_|changed())?;
        let more = items.len() > LIMIT;
        items.truncate(LIMIT);
        Ok(
            json!({"status":"list","items":items,"more":more,"archivedAtMs":window.archived,
            "contentDays":window.days,"backupsChanged":false}),
        )
    }

    fn review(&self, s: &OrchestrationStore, worktree: &str, now: i64) -> Result<Value> {
        let window = self.window(s, now)?;
        let row = Entry::read(s, worktree)?;
        let binding = row.check(s, &window, self.run, now)?;
        let repo = row.repository()?;
        let present = row.present(&repo)?;
        let assessment = retirement::assess(s, &row, &repo, &binding, present)?;
        let id = Uuid::new_v4().to_string();
        let expires = now.checked_add(TTL).ok_or_else(invalid)?;
        let target = self.target()?;
        let seal = digest(&(&target, &window, &binding, &assessment))?;
        write(
            s,
            PREVIEW,
            &json!({"id":id,"target":target,"created":now,"expires":expires,
            "worktree":worktree,"seal":seal,"decision":assessment.decision}),
            now,
        )?;
        Ok(
            json!({"status":"review","worktreeId":worktree,"taskId":row.task,
            "review":id,"expiresAtMs":expires,"decision":assessment.decision,"pending":assessment.intent.is_some(),
            "repoRoot":row.root,"reference":row.reference,"treeOid":row.tree,"dirty":row.dirty,
            "preservedAtMs":row.preserved,"backupsChanged":false}),
        )
    }

    fn consume(&self, s: &OrchestrationStore, id: &str) -> Result<Value> {
        let value = read(s, PREVIEW)?.ok_or_else(changed)?;
        if !valid_token(id) || value["id"] != id || value["target"] != self.target()? {
            return Err(changed());
        }
        if s.conn
            .execute("DELETE FROM settings WHERE key=?1", [PREVIEW])
            .map_err(|_| changed())?
            != 1
        {
            return Err(changed());
        }
        Ok(value)
    }

    fn handle(&self, action: Action) -> Result<Value> {
        let service = self.service;
        match action {
            Action::CompareWinner {
                target,
                against_run_base,
            } => winner::compare(
                self,
                &target,
                against_run_base.as_deref(),
                winner::View::Counts,
            ),
            Action::InspectWinnerFiles {
                target,
                against_run_base,
                preview_commit,
            } => winner::compare(
                self,
                &target,
                Some(&against_run_base),
                if preview_commit {
                    winner::View::Candidate
                } else {
                    winner::View::Files
                },
            ),
            Action::ReviewWinnerCommit {
                target,
                against_run_base,
                object,
            } => winner::save(
                self,
                &target,
                &against_run_base,
                winner::Step::Review(&object),
            ),
            Action::SaveWinnerCommit {
                target,
                against_run_base,
                object,
                review,
                confirmed: true,
            } => winner::save(
                self,
                &target,
                &against_run_base,
                winner::Step::Save(&object, &review),
            ),
            Action::ReviewWinnerRecovery {
                target,
                against_run_base,
                object,
            } => winner::save(
                self,
                &target,
                &against_run_base,
                winner::Step::ReviewRecovery(&object),
            ),
            Action::ConfirmWinnerRecovery {
                target,
                against_run_base,
                object,
                review,
                confirmed: true,
            } => winner::save(
                self,
                &target,
                &against_run_base,
                winner::Step::Recover(&object, &review),
            ),
            Action::CheckWinnerCommit {
                target,
                against_run_base,
            } => winner::save(self, &target, &against_run_base, winner::Step::Check),
            Action::CheckWinnerBranchResult {
                target,
                against_run_base,
            } => winner::save(
                self,
                &target,
                &against_run_base,
                winner::Step::CheckBranchResult,
            ),
            Action::Cleanup { operation } => cleanup::execute(self, operation),
            Action::List { after } => {
                let s = service.store_guard()?;
                self.page(&s, after.as_deref(), now_ms())
            }
            Action::Inspect { worktree_id } if refs::segment(&worktree_id) => {
                service.commit_admitted(COMMAND, self.epoch, |s| {
                    // A failed replacement preview cannot resurrect a previous decision.
                    s.conn
                        .execute("DELETE FROM settings WHERE key=?1", [PREVIEW])
                        .map_err(|_| changed())?;
                    let now = now_ms();
                    self.window(s, now)?;
                    match self.review(s, &worktree_id, now) {
                        Ok(view) => Ok(view),
                        Err(e) if e.message_key == "orch.error.checkpointProtected" => {
                            Ok(json!({"status":"protected","worktreeId":worktree_id}))
                        }
                        Err(_) => Ok(json!({"status":"unverified","worktreeId":worktree_id})),
                    }
                })
            }
            Action::Dismiss { review } => service.commit_admitted(COMMAND, self.epoch, |s| {
                self.consume(s, &review)?;
                Ok(json!({"status":"dismissed","review":review}))
            }),
            Action::Apply {
                review,
                worktree_id,
                decision,
                confirmed: true,
            } if refs::segment(&worktree_id) => self.apply(&worktree_id, &review, decision),
            _ => Err(invalid()),
        }
    }
}

pub(crate) fn execute(
    service: &OrchestrationService,
    actor: &AuthenticatedPrincipal,
    epoch: u64,
    raw: Value,
) -> Result<Value> {
    authorize(actor)?;
    let req: Request = serde_json::from_value(raw).map_err(|_| invalid())?;
    #[cfg(unix)]
    if matches!(
        &req.command,
        Action::Cleanup {
            operation: cleanup::Operation::Retained { .. }
                | cleanup::Operation::RetainedTree { .. }
                | cleanup::Operation::RetainedIndex { .. }
                | cleanup::Operation::RetainedIndexV3 { .. }
                | cleanup::Operation::RetainedIndexV4 { .. }
                | cleanup::Operation::RetainedConflicts { .. }
                | cleanup::Operation::RetainedPackedConflicts { .. }
                | cleanup::Operation::RetainedPackedOfsConflicts { .. }
                | cleanup::Operation::RetainedPackedRefConflicts { .. }
                | cleanup::Operation::StageRecovery { .. }
                | cleanup::Operation::ConflictRecovery { .. }
                | cleanup::Operation::Registration { .. }
                | cleanup::Operation::Unregistered { .. }
        }
    ) && (actor.device_id.as_deref() != Some("local-desktop")
        || actor.run_id.is_some()
        || actor.dispatch_id.is_some()
        || actor.epoch.is_some()
        || service.is_frozen())
    {
        return Err(changed());
    }
    if !refs::segment(&req.run_id)
        || req.generation != service.generation()
        || !service.is_primary_writer()
    {
        return Err(changed());
    }
    #[cfg(unix)]
    let subscriber = match &req.command {
        Action::Cleanup {
            operation:
                cleanup::Operation::RetainedIndexV3 {
                    subscription_id, ..
                }
                | cleanup::Operation::RetainedIndexV4 {
                    subscription_id, ..
                }
                | cleanup::Operation::RetainedConflicts {
                    subscription_id, ..
                }
                | cleanup::Operation::RetainedPackedConflicts {
                    subscription_id, ..
                }
                | cleanup::Operation::RetainedPackedOfsConflicts {
                    subscription_id, ..
                }
                | cleanup::Operation::RetainedPackedRefConflicts {
                    subscription_id, ..
                }
                | cleanup::Operation::StageRecovery {
                    subscription_id, ..
                }
                | cleanup::Operation::ConflictRecovery {
                    subscription_id, ..
                },
        } => {
            if subscription_id.is_empty() || subscription_id.len() > 128 {
                return Err(invalid());
            }
            service.with_owner_subscription(subscription_id, || Ok(()))?;
            Some(subscription_id.clone())
        }
        _ => None,
    };
    let winner_owner = if let Action::CompareWinner { target, .. }
    | Action::InspectWinnerFiles { target, .. }
    | Action::ReviewWinnerCommit { target, .. }
    | Action::SaveWinnerCommit { target, .. }
    | Action::CheckWinnerCommit { target, .. }
    | Action::CheckWinnerBranchResult { target, .. }
    | Action::ReviewWinnerRecovery { target, .. }
    | Action::ConfirmWinnerRecovery { target, .. } = &req.command
    {
        if actor.device_id.as_deref() != Some("local-desktop")
            || actor.run_id.is_some()
            || actor.dispatch_id.is_some()
            || actor.epoch.is_some()
        {
            return Err(changed());
        }
        Some(target.subscription_id.clone())
    } else {
        None
    };
    let ctx = Context {
        #[cfg(unix)]
        index_owner: subscriber.as_deref(),
        service,
        epoch,
        run: &req.run_id,
    };
    drop(service.authority_guard(COMMAND, epoch)?);
    let mut view = ctx.handle(req.command)?;
    let _release = service.authority_guard(COMMAND, epoch)?;
    #[cfg(unix)]
    if let Some(sub) = subscriber {
        service.with_owner_subscription(&sub, || Ok(()))?;
        view["subscriptionId"] = json!(sub);
    }
    if let Some(id) = winner_owner {
        service.check_race_review(&id, epoch)?;
        view["subscriptionId"] = json!(id);
    }
    view["runId"] = json!(req.run_id);
    view["generation"] = json!(req.generation);
    Ok(view)
}
