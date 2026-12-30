//! A separate owner-only operation. The ordinary index reports and their
//! preservation decisions never grant access to a blob or create a file.
use super::*;

#[path = "recovery_file.rs"]
mod files;
#[path = "recovery_ledger.rs"]
mod ledger;
#[path = "recovery_reconcile.rs"]
mod reconcile;
#[path = "recovery_site.rs"]
mod site;
use crate::orchestration::git_branch_read::retained::ConflictSide;
use ledger::Record;
use site::{Checked, Site};

#[derive(Deserialize)]
#[serde(
    tag = "type",
    deny_unknown_fields,
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(in crate::orchestration) enum Action {
    Reconcile {
        worktree_id: String,
        operation_id: String,
        decision: reconcile::Decision,
    },
    Inspect {
        worktree_id: String,
    },
    Review {
        worktree_id: String,
        review: String,
        position: u16,
        confirmed: bool,
    },
    Save {
        worktree_id: String,
        review: String,
        operation_id: String,
        position: u16,
        confirmed: bool,
        acknowledge_public: bool,
        acknowledge_private_copy: bool,
    },
    Dismiss {
        review: String,
    },
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Plan {
    operation: String,
    content: String,
    bytes: usize,
    only_staged: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Approval {
    id: String,
    target: String,
    worktree: String,
    created: i64,
    position: u16,
    challenge: String,
    stored: Option<String>,
    copy: Option<Plan>,
}

fn target(ctx: &Context<'_>, side: Option<ConflictSide>) -> Result<String> {
    let sub = ctx.index_owner.ok_or_else(changed)?;
    ctx.service.with_owner_subscription(sub, || Ok(()))?;
    match side {
        Some(part) => digest(&("conflict.private.review.v1", ctx.target()?, sub, part)),
        None => digest(&("staged.private.review.v1", ctx.target()?, sub)),
    }
}

fn marker(id: &str, target: &str) -> Value {
    json!({"stagedCopyBusy":id,"target":target})
}

fn guard<T>(ctx: &Context<'_>, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let _guard = ctx.service.authority_guard(COMMAND, ctx.epoch)?;
    ctx.service
        .with_owner_subscription(ctx.index_owner.ok_or_else(changed)?, f)
}

fn inspect(ctx: &Context<'_>, key: &str, side: Option<ConflictSide>) -> Result<Value> {
    let id = Uuid::new_v4().to_string();
    let target = target(ctx, side)?;
    let claim = Claim {
        context: ctx,
        marker: marker(&id, &target),
        id: id.clone(),
        start: now_ms(),
        since: Instant::now(),
    };
    ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        owned(s, ctx.run, claim.start)?;
        guard(ctx, || write(s, TICKET, &claim.marker, claim.start))
    })?;
    let site = match Site::open(&claim, key, side) {
        Ok(site) => site,
        Err(_) => {
            return ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
                claim.check(s)?;
                clear(s)?;
                Ok(json!({"status":"unavailable","worktreeId":key}))
            });
        }
    };
    ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        let now = claim.check(s)?;
        site.current(s, &claim, now)?;
        let prior = Record::load(s, site.slot(), &site.source, now)?;
        if let Some(saved) = &prior
            && saved.stored.is_none()
        {
            clear(s)?;
            return Ok(
                json!({"status":"uncertain","worktreeId":key,"operationId":saved.operation}),
            );
        }
        let ticket = Approval {
            id,
            target,
            worktree: key.to_owned(),
            created: claim.start,
            position: site.position,
            challenge: site.challenge(claim.start, prior.as_ref())?,
            stored: prior.map(|r| r.operation),
            copy: None,
        };
        let now = claim.check(s)?;
        guard(ctx, || write(s, TICKET, &json!(ticket), now))?;
        site.scope(&ticket)
    })
}

fn consume<'a, 'b>(
    ctx: &'a Context<'b>,
    id: &str,
    key: &str,
    position: u16,
    save: bool,
    side: Option<ConflictSide>,
) -> Result<(Claim<'a, 'b>, Approval)> {
    let target = target(ctx, side)?;
    let busy = marker(id, &target);
    let ticket = ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        let raw = read(s, TICKET)?.ok_or_else(changed)?;
        let ticket: Approval = serde_json::from_value(raw).map_err(|_| changed())?;
        let now = now_ms();
        if ticket.id != id
            || ticket.target != target
            || !valid_token(id)
            || ticket.worktree != key
            || ticket.position != position
            || ticket.copy.is_some() != save
            || (save && ticket.stored.is_some())
            || !(ticket.created..ticket.created.saturating_add(TTL)).contains(&now)
        {
            return Err(changed());
        }
        guard(ctx, || write(s, TICKET, &busy, now))?;
        Ok(ticket)
    })?;
    let claim = Claim {
        context: ctx,
        marker: busy,
        id: id.to_owned(),
        start: ticket.created,
        since: Instant::now(),
    };
    Ok((claim, ticket))
}

fn validate(
    s: &OrchestrationStore,
    claim: &Claim<'_, '_>,
    ticket: &Approval,
    site: &Site,
    observed: &Checked,
    reserved: Option<&Record>,
) -> Result<(i64, Option<Record>)> {
    let now = claim.check(s)?;
    site.current(s, claim, now)?;
    if site.position != ticket.position {
        return Err(changed());
    }
    let prior = Record::load(s, site.slot(), &site.source, now)?;
    let current = if let Some(saved) = reserved {
        if prior.as_ref() != Some(saved) || saved.stored.is_some() || ticket.stored.is_some() {
            return Err(changed());
        }
        None
    } else {
        prior.as_ref()
    };
    if current.map(|r| &r.operation) != ticket.stored.as_ref()
        || ticket.challenge != site.challenge(ticket.created, current)?
    {
        return Err(changed());
    }
    observed.recheck(site)?;
    Ok((claim.check(s)?, prior))
}

fn review(
    ctx: &Context<'_>,
    key: &str,
    id: &str,
    position: u16,
    side: Option<ConflictSide>,
) -> Result<Value> {
    let (claim, mut ticket) = consume(ctx, id, key, position, false, side)?;
    let site = Site::open(&claim, key, side)?;
    let observed = site.read(&claim)?;
    let operation = ticket
        .stored
        .clone()
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let plan = observed.plan(&site, &operation)?;
    ctx.service.commit_admitted(COMMAND,ctx.epoch,|s|{
        let (_,record) = validate(s,&claim,&ticket,&site,&observed,None)?;
        let mut view = json!({
            "status":"preview","worktreeId":key,"position":position,"format":site.format,
            "inspection":id,"review":Value::Null,"operationId":operation,"expiresAtMs":ticket.created+TTL,
            "onlyStaged":plan.only_staged,"bytes":plan.bytes,"text":observed.blob.text.as_str(),
            "quarantined":true, "storedAtMs":Value::Null
        });
        if let Some(record)=record {
            record.verify_existing(&site.home,&plan,observed.blob.text.as_bytes(),false)?;
            view["status"]=json!("opened");
            view["storedAtMs"]=json!(record.stored.as_ref().ok_or_else(changed)?.at);
            observed.recheck(&site)?;
            claim.check(s)?;
            clear(s)?;
        } else {
            ticket.id=Uuid::new_v4().to_string();
            ticket.copy=Some(plan);
            view["review"]=json!(ticket.id);
            let now=claim.check(s)?;
            guard(ctx,||write(s,TICKET,&json!(ticket),now))?;
        }
        Ok(view)
    })
}

// The same final guarded transaction records a first receipt or an
// independently acknowledged recovery. Retiring the pending ticket must
// not change the original publication, quarantine, receipt or evidence.
fn complete(
    s: &OrchestrationStore,
    claim: &Claim<'_, '_>,
    site: &Site,
    observed: &Checked,
    plan: &Plan,
    row: &Record,
    decision: Option<String>,
) -> Result<i64> {
    let now = claim.check(s)?;
    guard(claim.context, || {
        let completed = row.finish(s, site.slot(), now, decision)?;
        clear(s)?;
        if read(s, TICKET)?.is_some()
            || Record::load(s, site.slot(), &site.source, now)?.as_ref() != Some(&completed)
        {
            return Err(changed());
        }
        site.current(s, claim, now)?;
        completed.verify_existing(&site.home, plan, observed.blob.text.as_bytes(), false)?;
        observed.recheck(site)?;
        if !(claim.start..claim.start.saturating_add(TTL)).contains(&now_ms())
            || claim.since.elapsed().as_millis() >= TTL as u128
        {
            return Err(changed());
        }
        Ok(now)
    })
}

fn save(
    ctx: &Context<'_>,
    key: &str,
    id: &str,
    operation: &str,
    position: u16,
    side: Option<ConflictSide>,
) -> Result<Value> {
    let (claim, ticket) = consume(ctx, id, key, position, true, side)?;
    let expected = ticket.copy.as_ref().ok_or_else(changed)?;
    if expected.operation != operation || !valid_token(operation) {
        return Err(changed());
    }
    let site = Site::open(&claim, key, side)?;
    let observed = site.read(&claim)?;
    let plan = observed.plan(&site, operation)?;
    if &plan != expected {
        return Err(changed());
    }
    // A durable authorization precedes the first filesystem mutation.
    // Loss of authority or an uncertain write after this point can never
    // create a second copy on refresh, unlock, profile restart or retry.
    let reserved = ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        let (now, prior) = validate(s, &claim, &ticket, &site, &observed, None)?;
        if prior.is_some() {
            return Err(changed());
        }
        guard(ctx, || Record::reserve(s, site.slot(), &site, &plan, now))
    })?;
    let body = observed.blob.text.as_bytes();
    let created = {
        let s = ctx.service.store_guard()?;
        validate(&s, &claim, &ticket, &site, &observed, Some(&reserved))?;
        guard(ctx, || {
            if !(ticket.created..ticket.created.saturating_add(TTL)).contains(&now_ms()) {
                return Err(changed());
            }
            observed.recheck(&site)?;
            site.home.create(operation, body)
        })?
    };
    // Never block the store, Vault or subscription on a disk flush.
    let witness = created.flush(&site.home, operation, body)?;
    // Crashes, a failed transaction or lost authority before this commit
    // leave an ordinary uncertain reservation, with no reconciliation right.
    let verified = ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        validate(s, &claim, &ticket, &site, &observed, Some(&reserved))?;
        site.home.verify_witness(operation, body, &witness)?;
        let now = claim.check(s)?;
        guard(ctx, || {
            let written = reserved.flushed(s, site.slot(), witness, now)?;
            site.current(s, &claim, now)?;
            written.verify_existing(&site.home, &plan, body, true)?;
            observed.recheck(&site)?;
            if read(s, TICKET)?.as_ref() != Some(&claim.marker)
                || !(claim.start..claim.start.saturating_add(TTL)).contains(&now_ms())
            {
                return Err(changed());
            }
            Ok(written)
        })
    })?;
    ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        validate(s, &claim, &ticket, &site, &observed, Some(&verified))?;
        verified.verify_existing(&site.home, &plan, body, true)?;
        let now = complete(s, &claim, &site, &observed, &plan, &verified, None)?;
        Ok(json!({
            "status": "saved", "worktreeId": key, "format": site.format,
            "position": position, "review": id, "operationId": operation,
            "onlyStaged": plan.only_staged, "bytes": plan.bytes, "storedAtMs": now,
            "quarantined": true, "sourceChanged": false
        }))
    })
}

fn dismiss(ctx: &Context<'_>, id: &str, side: Option<ConflictSide>) -> Result<Value> {
    let expected = target(ctx, side)?;
    ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        let current = read(s, TICKET)?.ok_or_else(changed)?;
        if current != marker(id, &expected) {
            let pending: Approval = serde_json::from_value(current).map_err(|_| changed())?;
            if pending.target != expected || pending.id != id {
                return Err(changed());
            }
        }
        clear(s)?;
        Ok(json!({"status":"dismissed","review":id}))
    })
}

pub(in super::super::super) fn execute(ctx: &Context<'_>, action: Action) -> Result<Value> {
    run(ctx, action, None)
}

pub(in super::super::super) fn for_conflict(
    ctx: &Context<'_>,
    side: ConflictSide,
    action: Action,
) -> Result<Value> {
    let mut response = run(ctx, action, Some(side))?;
    response["side"] = json!(side);
    Ok(response)
}

fn run(ctx: &Context<'_>, action: Action, side: Option<ConflictSide>) -> Result<Value> {
    match action {
        Action::Reconcile {
            worktree_id,
            operation_id,
            decision,
        } if refs::segment(&worktree_id) && valid_token(&operation_id) => {
            reconcile::run(ctx, &worktree_id, &operation_id, side, decision)
        }
        Action::Inspect { worktree_id: key } if refs::segment(&key) => inspect(ctx, &key, side),
        Action::Review {
            worktree_id: key,
            review: id,
            position,
            confirmed: true,
        } if refs::segment(&key) && valid_token(&id) => review(ctx, &key, &id, position, side),
        Action::Save {
            worktree_id: key,
            review: id,
            position,
            operation_id,
            confirmed: true,
            acknowledge_public: true,
            acknowledge_private_copy: true,
        } if refs::segment(&key) && valid_token(&id) => {
            save(ctx, &key, &id, &operation_id, position, side)
        }
        Action::Dismiss { review: id } if valid_token(&id) => dismiss(ctx, &id, side),
        _ => Err(invalid()),
    }
}
