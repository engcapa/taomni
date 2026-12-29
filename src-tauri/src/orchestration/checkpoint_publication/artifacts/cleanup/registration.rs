//! A one-sided observation preserves an original registration or a
//! retained checkout. Both paths deny recovery of authority, lock release,
//! object removal and completion of cleanup.
use super::*;
#[path = "registration_probe.rs"]
mod probe;
use probe::{Observation, Proof};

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
    side: Side,
    base: Candidate,
    source: String,
    saved: Option<evidence::Saved>,
}

fn protect(key: &str, reason: impl Serialize, time: Option<i64>) -> Value {
    json!({"status":"protected","reason":reason,"worktreeId":key,"previousAtMs":time})
}

impl Source {
    fn load(s: &OrchestrationStore, run: &str, id: &str, now: i64, side: Side) -> Result<Self> {
        if side.opposite().occupied(s, id)? {
            return Err(changed());
        }
        let base = Candidate::source(s, run, id, now)?;
        if side == Side::Unregistered
            && let Some(prior) = &base.prior
            && !prior.exact(s, id)?
        {
            return Err(changed());
        }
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
        let saved = evidence::load(s, &base, now, side)?;
        let source = evidence::stamp(s, &base, side)?;
        Ok(Self {
            side,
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
        if Self::load(s, run, &self.base.item.key, now, self.side)?.revision()?
            != self.revision()?
        {
            return Err(changed());
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    side: Side,
    id: String,
    target: String,
    worktree: String,
    created: i64,
    registration: String,
    source: String,
    witness: Option<String>,
}

fn pending(id: &str, target: &str, side: Side) -> Value {
    match side {
        Side::Registration => json!({"registrationBusy":id,"target":target}),
        Side::Unregistered => json!({"unregisteredBusy":id,"target":target}),
    }
}

fn claim<'a, 'b>(
    ctx: &'a Context<'b>,
    id: String,
    start: i64,
    side: Side,
) -> Result<Claim<'a, 'b>> {
    let marker = pending(&id, &ctx.target()?, side);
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

fn inspect(ctx: &Context<'_>, key: &str, side: Side) -> Result<Value> {
    let wait = claim(ctx, Uuid::new_v4().to_string(), now_ms(), side)?;
    let result = ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        owned(s, ctx.run, wait.start)?;
        write(s, TICKET, &wait.marker, wait.start)?;
        if let Some(issue) = obstruction(s, ctx.run, key)? {
            clear(s)?;
            return Ok(Err(protect(key, issue, None)));
        }
        if side.opposite().occupied(s, key)? {
            clear(s)?;
            return Ok(Err(protect(key, "otherReceipt", None)));
        }
        match Source::load(s, ctx.run, key, wait.start, side) {
            Ok(data)
                if side == Side::Unregistered
                    && data.base.prior.as_ref().is_none_or(|v| v.linked.is_none()) =>
            {
                clear(s)?;
                Ok(Err(protect(key, "noBaseline", None)))
            }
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
    let probe = match Observation::open(&data) {
        Ok(v) => v,
        Err(issue) => return refused(&wait, &data, issue),
    };
    ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        data.current(s, ctx.run, wait.check(s)?)?;
        probe.current(&anchor).map_err(|_| changed())?;
        let approval = Approval {
            side,
            id: wait.id.clone(),
            worktree: key.to_owned(),
            created: wait.start,
            target: ctx.target()?,
            source: data.revision()?,
            registration: probe.stamp().to_owned(),
            witness: None,
        };
        write(s, TICKET, &json!(approval), wait.check(s)?)?;
        probe.inspection(&data, &approval)
    })
}

fn take(ctx: &Context<'_>, id: &str, side: Side) -> Result<Approval> {
    ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        let ticket: Approval =
            serde_json::from_value(read(s, TICKET)?.ok_or_else(changed)?).map_err(|_| changed())?;
        if !valid_token(id)
            || ticket.side != side
            || ticket.id != id
            || ticket.target != ctx.target()?
        {
            return Err(changed());
        }
        write(s, TICKET, &pending(id, &ticket.target, side), now_ms())?;
        Ok(ticket)
    })
}

fn verify(
    ctx: &Context<'_>,
    key: &str,
    id: &str,
    confirmed: bool,
    record: bool,
    side: Side,
) -> Result<Value> {
    let ticket = take(ctx, id, side)?;
    if !confirmed || key != ticket.worktree || ticket.witness.is_some() != record {
        return Err(changed());
    }
    let wait = claim(ctx, id.to_owned(), ticket.created, side)?;
    let data = {
        let s = ctx.service.store_guard()?;
        Source::load(&s, ctx.run, key, wait.check(&s)?, side)?
    };
    if data.revision()? != ticket.source {
        return Err(changed());
    }
    let anchor = data.base.anchor();
    let probe = match Observation::open(&data) {
        Ok(v) => v,
        Err(issue) => return refused(&wait, &data, issue),
    };
    if probe.stamp() != ticket.registration {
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
        if !witness.matched(&data.base) {
            clear(s)?;
            return Ok(protect(key, "filesChanged", data.previous()));
        }
        if record {
            if data.saved.is_some() || ticket.witness.as_deref() != Some(witness.stamp()) {
                return Err(changed());
            }
            clear(s)?;
            return evidence::keep(s, &data.base, &probe, &witness, id, now);
        }
        let locked = probe.locked(&data.base)?;
        let same = data
            .saved
            .as_ref()
            .is_some_and(|v| v.proof == witness.stamp() && v.locked == locked);
        let next = data.saved.is_none().then(|| Uuid::new_v4().to_string());
        if let Some(next) = &next {
            let fresh = Approval {
                id: next.clone(),
                witness: Some(witness.stamp().to_owned()),
                ..ticket
            };
            write(s, TICKET, &json!(fresh), now)?;
        } else {
            clear(s)?;
        }
        probe.result(&data, id, next, wait.start + TTL, same)
    })
}

fn dismiss(ctx: &Context<'_>, id: &str, side: Side) -> Result<Value> {
    ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        let raw = read(s, TICKET)?.ok_or_else(changed)?;
        let target = ctx.target()?;
        if !valid_token(id)
            || (raw != pending(id, &target, side)
                && !serde_json::from_value::<Approval>(raw)
                    .is_ok_and(|t| t.side == side && t.id == id && t.target == target))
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
    side: Side,
) -> Result<Value> {
    match action {
        Action::Inspect { worktree_id } if refs::segment(&worktree_id) => {
            inspect(ctx, &worktree_id, side)
        }
        Action::Verify {
            worktree_id,
            review,
            confirmed,
        } if refs::segment(&worktree_id) => {
            verify(ctx, &worktree_id, &review, confirmed, false, side)
        }
        Action::Record {
            worktree_id,
            review,
            confirmed,
        } if refs::segment(&worktree_id) => {
            verify(ctx, &worktree_id, &review, confirmed, true, side)
        }
        Action::Dismiss { review } => dismiss(ctx, &review, side),
        _ => Err(invalid()),
    }
}
