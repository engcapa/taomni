//! REF-only owner observation of a newly paired original publication.
//! No caller object/path, Keep, recovery, or generic comparison fallback.
use super::*;

pub(in super::super) fn execute_ref(ctx: &Context<'_>, action: PackedAction) -> Result<Value> {
    match action {
        PackedAction::Inspect { worktree_id } if refs::segment(&worktree_id) => {
            inspect(ctx, &worktree_id)
        }
        PackedAction::Compare {
            worktree_id,
            review,
            confirmed: true,
        } if refs::segment(&worktree_id) => compare(ctx, &review, &worktree_id),
        PackedAction::Dismiss { review } => ref_consent::dismiss(ctx, &review),
        // A nonpositive or malformed decision never consumes a healthy
        // original approval or opens a private packed object.
        _ => Err(invalid()),
    }
}

fn inspect(ctx: &Context<'_>, key: &str) -> Result<Value> {
    let basis = Basis::PackedRefConflicts;
    let claim = Claim::new(ctx, Uuid::new_v4().to_string(), now_ms(), basis)?;
    let initial = claim.commit(|s| {
        owned(s, ctx.run, claim.start)?;
        let sub = ctx.index_owner.ok_or_else(changed)?;
        // Use the already shared durable review slot; a fresh inspection
        // replaces that decision, never creates parallel write authority.
        ctx.service
            .with_owner_subscription(sub, || write(s, TICKET, &claim.marker, claim.start))?;
        if let Some(reason) = obstruction(s, ctx.run, key)? {
            clear(s)?;
            return Ok(Err(protected(key, reason)));
        }
        if registered(s, key)? {
            clear(s)?;
            return Ok(Err(protected(key, "otherReceipt")));
        }
        match Candidate::load(s, ctx.run, key, claim.start, basis) {
            Ok(candidate) => Ok(Ok(candidate)),
            Err(_) => {
                clear(s)?;
                Ok(Err(protected(key, "unverified")))
            }
        }
    })?;
    let candidate = match initial {
        Ok(value) => value,
        Err(protected) => return Ok(protected),
    };
    let probe = match candidate.anchor().verify(&mut || claim.live()) {
        Ok(probe) => probe,
        Err(issue) => return claim.reject(&candidate, issue),
    };
    // Bind *only* the original REF permission and exact complete protected
    // location/graph at inspection, without decoding any private member.
    let original = match index::inspect_ref_origin(&candidate, &probe, &mut || claim.live()) {
        Ok(original) => original,
        Err(issue) => return claim.reject(&candidate, issue),
    };
    let stamp = candidate.stamp(&probe)?;
    ref_consent::issue(ctx, claim.since, |s| {
        let now = claim.check(s)?;
        candidate.current(s, ctx.run, now, &probe, &stamp)?;
        original.recheck(&probe).map_err(|_| changed())?;
        let ticket = Ticket {
            id: claim.id.clone(),
            target: basis.target(ctx)?,
            worktree: key.to_owned(),
            created: claim.start,
            stamp,
            sample: None,
        };
        write(s, TICKET, &json!(ticket), now)?;
        let deadline = ticket.created.checked_add(TTL).ok_or_else(changed)?;
        let mut local = candidate.view(&probe, &ticket.id, deadline);
        // Exact worktree/task/dispatch scope and numbered conflict counts
        // suffice for this owner. Do not project paths, head or branch.
        let fields = local.as_object_mut().ok_or_else(changed)?;
        for field in ["checkout", "repoRoot", "branch", "head"] {
            fields.remove(field);
        }
        let view = candidate.project(local, None);
        Ok((ticket, view))
    })
}

fn compare(ctx: &Context<'_>, id: &str, key: &str) -> Result<Value> {
    let (ticket, marker, original) = ref_consent::consume(ctx, id, key)?;
    let basis = Basis::PackedRefConflicts;
    let mut claim = Claim::new(ctx, id.to_owned(), ticket.created, basis)?;
    // New invocation cannot restart the approved monotonic deadline.
    claim.since = original.since();
    claim.timely()?;
    if claim.marker != marker || ticket.worktree != key || ticket.sample.is_some() {
        return Err(changed());
    }
    let candidate = {
        let s = ctx.service.store_guard()?;
        Candidate::load(&s, ctx.run, key, claim.check(&s)?, basis)?
    };
    let source = candidate.anchor();
    let probe = match source.verify(&mut || claim.live()) {
        Ok(probe) => probe,
        Err(issue) => return claim.reject(&candidate, issue),
    };
    if candidate.stamp(&probe)? != ticket.stamp {
        return Err(changed());
    }
    // Only this exact consumed positive REF decision may reconstruct the
    // complete private original typed closure, then recheck and report
    // redacted numbered rows. There is no Keep or recovery decision.
    index::compare_ref(&candidate, &source, &probe, &claim, &ticket)
}
