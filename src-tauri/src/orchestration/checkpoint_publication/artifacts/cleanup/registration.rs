//! One local observation of a checkout name missing under its original
//! parent while the original Git registration remains. No file removal,
//! recovery of authority, lock release or completion of cleanup.
use super::*;
use crate::orchestration::git_branch_read::retained::{Registration, Witness};

#[path = "registration_record.rs"]
mod evidence;

#[derive(Deserialize)]
#[serde(
    tag = "type",
    deny_unknown_fields,
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(in crate::orchestration) enum Action {
    Inspect {
        worktree_id: String,
    },
    Verify {
        worktree_id: String,
        review: String,
        confirmed: bool,
    },
    Record {
        worktree_id: String,
        review: String,
        confirmed: bool,
    },
    Dismiss {
        review: String,
    },
}

struct Source {
    base: Candidate,
    source: String,
    saved: Option<evidence::Saved>,
}

fn protect(key: &str, reason: impl Serialize, time: Option<i64>) -> Value {
    json!({"status":"protected","reason":reason,"worktreeId":key,"previousAtMs":time})
}

impl Source {
    fn load(s: &OrchestrationStore, run: &str, id: &str, now: i64) -> Result<Self> {
        let base = Candidate::source(s, run, id, now)?;
        let o = &base.item.receipt.origin;
        // The checkout's original ownership must not have been claimed
        // by a different task, intent or locally preserved object.
        // dispatches.worktree_id is a scheduling placeholder. The
        // provisioned worktree is linked by owner_dispatch_id.
        let sole:bool=s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM worktrees w JOIN dispatches d ON d.id=w.owner_dispatch_id
             WHERE w.id=?1 AND d.task_id=w.task_id AND NOT EXISTS(
              SELECT 1 FROM worktrees u WHERE u.id<>w.id AND
              (u.worktree_path=w.worktree_path COLLATE NOCASE OR
              (u.repo_root=w.repo_root COLLATE NOCASE AND u.branch=w.branch COLLATE NOCASE)))
             AND NOT EXISTS(SELECT 1 FROM settings x WHERE x.key GLOB 'artifact.retire.v1.checkout.*'
              AND x.key<>'artifact.retire.v1.checkout.'||w.id AND CASE WHEN json_valid(x.value_json) THEN
              json_extract(x.value_json,'$.origin.object')=?2 OR json_extract(x.value_json,'$.origin.adminId')=?3
              ELSE 0 END))",
            params![id,o.object,o.admin_id],|r|r.get(0)
        ).map_err(|_|changed())?;
        if !sole {
            return Err(changed());
        }
        let saved = evidence::load(s, &base, now)?;
        let source = evidence::stamp(s, &base)?;
        Ok(Self {
            base,
            saved,
            source,
        })
    }
    fn previous(&self) -> Option<i64> {
        self.saved.as_ref().map(|s| s.time)
    }
    fn retained(&self) -> Option<i64> {
        self.base.prior.as_ref().map(|s| s.time)
    }
    fn revision(&self) -> Result<String> {
        digest(&(&self.source, &self.saved))
    }
    fn current(&self, s: &OrchestrationStore, run: &str, now: i64) -> Result<()> {
        if Self::load(s, run, &self.base.item.key, now)?.revision()? != self.revision()? {
            return Err(changed());
        }
        Ok(())
    }
    fn view(&self, probe: &Registration, ticket: &Approval) -> Value {
        let item = &self.base.item;
        let o = &item.receipt.origin;
        json!({
            "status":"registrationInspection","worktreeId":item.key,"taskId":item.task,
            "dispatchId":item.dispatch,"checkout":o.checkout,"repoRoot":o.repo.root,
            "head":o.head,"branch":o.branch,"startedAtMs":item.created,
            "quarantined":true,"gitLocked":probe.locked,"retainedAtMs":self.retained(),
            "previousAtMs":self.previous(),"review":ticket.id,"expiresAtMs":ticket.created+TTL,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    id: String,
    target: String,
    worktree: String,
    created: i64,
    registration: String,
    source: String,
    witness: Option<String>,
}

fn pending(id: &str, target: &str) -> Value {
    json!({"registrationBusy":id,"target":target})
}

fn claim<'a, 'b>(ctx: &'a Context<'b>, id: String, start: i64) -> Result<Claim<'a, 'b>> {
    let marker = pending(&id, &ctx.target()?);
    Ok(Claim {
        context: ctx,
        id,
        marker,
        start,
        since: Instant::now(),
    })
}

fn refused(wait: &Claim<'_, '_>, source: &Source, issue: Issue) -> Result<Value> {
    if issue == Issue::Interrupted {
        return Err(changed());
    }
    let ctx = wait.context;
    ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        source.current(s, ctx.run, wait.check(s)?)?;
        clear(s)?;
        Ok(protect(&source.base.item.key, issue, source.previous()))
    })
}

fn inspect(ctx: &Context<'_>, key: &str) -> Result<Value> {
    let wait = claim(ctx, Uuid::new_v4().to_string(), now_ms())?;
    let result = ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        owned(s, ctx.run, wait.start)?;
        write(s, TICKET, &wait.marker, wait.start)?;
        if let Some(issue) = obstruction(s, ctx.run, key)? {
            clear(s)?;
            return Ok(Err(protect(key, issue, None)));
        }
        match Source::load(s, ctx.run, key, wait.start) {
            Ok(data) => Ok(Ok(data)),
            Err(_) => {
                clear(s)?;
                Ok(Err(protect(key, "unverified", None)))
            }
        }
    })?;
    let data = match result {
        Ok(data) => data,
        Err(blocked) => return Ok(blocked),
    };
    if !wait.live() {
        return Err(changed());
    }
    let anchor = data.base.anchor();
    let probe = match anchor.registration() {
        Ok(v) => v,
        Err(issue) => return refused(&wait, &data, issue),
    };
    ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        data.current(s, ctx.run, wait.check(s)?)?;
        probe.current(&anchor).map_err(|_| changed())?;
        let approval = Approval {
            id: wait.id.clone(),
            worktree: key.to_owned(),
            created: wait.start,
            target: ctx.target()?,
            source: data.revision()?,
            registration: probe.stamp.clone(),
            witness: None,
        };
        write(s, TICKET, &json!(approval), wait.check(s)?)?;
        Ok(data.view(&probe, &approval))
    })
}

fn take(ctx: &Context<'_>, id: &str) -> Result<Approval> {
    ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        let ticket: Approval =
            serde_json::from_value(read(s, TICKET)?.ok_or_else(changed)?).map_err(|_| changed())?;
        if !valid_token(id) || ticket.id != id || ticket.target != ctx.target()? {
            return Err(changed());
        }
        write(s, TICKET, &pending(id, &ticket.target), now_ms())?;
        Ok(ticket)
    })
}

fn verify(ctx: &Context<'_>, key: &str, id: &str, confirmed: bool, record: bool) -> Result<Value> {
    let ticket = take(ctx, id)?;
    if !confirmed || key != ticket.worktree || ticket.witness.is_some() != record {
        return Err(changed());
    }
    let wait = claim(ctx, id.to_owned(), ticket.created)?;
    let data = {
        let s = ctx.service.store_guard()?;
        Source::load(&s, ctx.run, key, wait.check(&s)?)?
    };
    if data.revision()? != ticket.source {
        return Err(changed());
    }
    let anchor = data.base.anchor();
    let probe = match anchor.registration() {
        Ok(v) => v,
        Err(issue) => return refused(&wait, &data, issue),
    };
    if probe.stamp != ticket.registration {
        return Err(changed());
    }
    let witness = match probe.verify(&anchor, &mut || wait.live()) {
        Ok(v) => v,
        Err(issue) => return refused(&wait, &data, issue),
    };
    ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        data.current(s, ctx.run, wait.check(s)?)?;
        witness.recheck(&anchor, &probe).map_err(|_| changed())?;
        let now = wait.check(s)?;
        if record {
            if data.saved.is_some() || ticket.witness.as_ref() != Some(&witness.stamp) {
                return Err(changed());
            }
            clear(s)?;
            return evidence::keep(s, &data.base, &probe, &witness, id, now);
        }
        let (status, next) = match &data.saved {
            Some(prior) if prior.proof == witness.stamp && prior.locked == probe.locked => {
                ("registrationSame", None)
            }
            Some(_) => ("registrationChanged", None),
            None => ("registrationReady", Some(Uuid::new_v4().to_string())),
        };
        if let Some(next) = &next {
            let fresh = Approval {
                id: next.clone(),
                witness: Some(witness.stamp),
                ..ticket
            };
            write(s, TICKET, &json!(fresh), now)?;
        } else {
            clear(s)?;
        }
        Ok(json!({
            "status":status,"inspection":id,"worktreeId":key,"gitLocked":probe.locked,
            "quarantined":true,"checkoutMissingHere":true,"adminPresent":true,
            "retainedAtMs":data.retained(),"previousAtMs":data.previous(),
            "review":next,"expiresAtMs":wait.start+TTL,
        }))
    })
}

fn dismiss(ctx: &Context<'_>, id: &str) -> Result<Value> {
    ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        let raw = read(s, TICKET)?.ok_or_else(changed)?;
        let target = ctx.target()?;
        if !valid_token(id)
            || (raw != pending(id, &target)
                && !serde_json::from_value::<Approval>(raw)
                    .is_ok_and(|t| t.id == id && t.target == target))
        {
            return Err(changed());
        }
        clear(s)?;
        Ok(json!({"status":"dismissed","review":id}))
    })
}

pub(in crate::orchestration::checkpoint_publication::artifacts::cleanup) fn execute(
    ctx: &Context<'_>,
    action: Action,
) -> Result<Value> {
    match action {
        Action::Inspect { worktree_id } if refs::segment(&worktree_id) => {
            inspect(ctx, &worktree_id)
        }
        Action::Verify {
            worktree_id,
            review,
            confirmed,
        } if refs::segment(&worktree_id) => verify(ctx, &worktree_id, &review, confirmed, false),
        Action::Record {
            worktree_id,
            review,
            confirmed,
        } if refs::segment(&worktree_id) => verify(ctx, &worktree_id, &review, confirmed, true),
        Action::Dismiss { review } => dismiss(ctx, &review),
        _ => Err(invalid()),
    }
}
