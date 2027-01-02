//! An original OFS review exists only in its exact live main subscription.
//! A durable ticket is not permission to revive a lost or expired decision.
//! Keep the original monotonic time from Inspect through Compare.
use super::*;

pub(in crate::orchestration) struct OfsReview {
    id: String,
    target: String,
    binding: String,
    created: i64,
    expires: i64,
    since: Instant,
}

impl OfsReview {
    fn binding(ticket: &Ticket) -> Result<String> {
        digest(&("retained.conflict.ofs-pack.offer.v1", ticket))
    }

    fn issue(ticket: &Ticket, since: Instant, now: i64) -> Result<Self> {
        let expires = ticket
            .created
            .checked_add(TTL)
            .filter(|_| ticket.created > 0)
            .ok_or_else(changed)?;
        if !valid_token(&ticket.id) || ticket.sample.is_some() {
            return Err(changed());
        }
        let offer = Self {
            id: ticket.id.clone(),
            target: ticket.target.clone(),
            binding: Self::binding(ticket)?,
            created: ticket.created,
            expires,
            since,
        };
        offer.current(now)?;
        Ok(offer)
    }

    fn current(&self, now: i64) -> Result<()> {
        if !(self.created..self.expires).contains(&now)
            || self.since.elapsed().as_millis() >= TTL as u128
        {
            return Err(changed());
        }
        Ok(())
    }

    fn take(slot: &mut Option<Self>, ticket: &Ticket, now: i64) -> Result<Self> {
        let binding = Self::binding(ticket)?;
        if !slot
            .as_ref()
            .is_some_and(|v| v.id == ticket.id && v.target == ticket.target && v.binding == binding)
        {
            return Err(changed());
        }
        // Irreversible even if the wall clock went backwards, the
        // original deadline passed, or subsequent SQLite work rolls back.
        // An unrelated/wrong-scope durable ticket cannot consume this slot.
        let original = slot.take().ok_or_else(changed)?;
        original.current(now)?;
        Ok(original)
    }

    pub(super) fn since(&self) -> Instant {
        self.since
    }
}

// Staged local ticket operations (only OFS). Hold exact epoch and owner
// through COMMIT; install new ephemeral permission only AFTER successful
// COMMIT while the very same owner handle is still pinned.
fn staged<T, U, V>(
    ctx: &Context<'_>,
    write: impl FnOnce(&OrchestrationStore) -> Result<T>,
    fresh: impl FnOnce(&T) -> Result<U>,
    after: impl FnOnce(T, U, &mut Option<OfsReview>) -> V,
) -> Result<V> {
    let sub = ctx.index_owner.ok_or_else(changed)?;
    let service = ctx.service;
    let mut store = service.store_guard()?;
    let mut authority = None;
    let mut owner = None;
    let outcome = store.atomic(|s| {
        drop(service.authority_guard(COMMAND, ctx.epoch)?);
        let value = write(s)?;
        authority = Some(service.authority_guard(COMMAND, ctx.epoch)?);
        owner = Some(service.owner_subscription_guard(sub)?);
        let pending = fresh(&value)?;
        Ok((value, pending))
    });
    let result = match outcome {
        Ok((value, pending)) => owner
            .as_mut()
            .ok_or_else(changed)?
            .with_slot(|slot| after(value, pending, slot)),
        Err(error) => Err(error),
    };
    drop(owner);
    drop(authority);
    result
}

pub(in super::super) fn commit_basis<T>(
    ctx: &Context<'_>,
    basis: Basis,
    fresh: impl FnOnce(&T) -> Result<()>,
    write: impl FnOnce(&OrchestrationStore) -> Result<T>,
) -> Result<T> {
    if basis == Basis::PackedRefConflicts {
        return Err(changed());
    }
    if basis != Basis::PackedOfsConflicts {
        return ctx
            .service
            .commit_admitted(COMMAND, ctx.epoch, |s| write(s));
    }
    staged(ctx, write, fresh, |value, (), _| value)
}

pub(super) fn issue(
    ctx: &Context<'_>,
    since: Instant,
    write: impl FnOnce(&OrchestrationStore) -> Result<(Ticket, Value)>,
) -> Result<Value> {
    let target = Basis::PackedOfsConflicts.target(ctx)?;
    staged(
        ctx,
        write,
        |(ticket, _): &(Ticket, Value)| {
            if ticket.target != target {
                return Err(changed());
            }
            OfsReview::issue(ticket, since, now_ms())
        },
        |(_, view), offer, slot| {
            *slot = Some(offer);
            view
        },
    )
}

// The matching in-memory latch is consumed before the first ticket write,
// not just before COMMIT. A failure cannot resurrect a taken approval.
pub(super) fn consume(
    ctx: &Context<'_>,
    id: &str,
    key: &str,
) -> Result<(Ticket, Value, OfsReview)> {
    let sub = ctx.index_owner.ok_or_else(changed)?;
    let service = ctx.service;
    let mut store = service.store_guard()?;
    let mut authority = None;
    let mut owner = None;
    let outcome = store.atomic(|s| {
        let value = read(s, TICKET)?.ok_or_else(changed)?;
        let ticket: Ticket = serde_json::from_value(value).map_err(|_| changed())?;
        // Target includes exact subscription/generation/instance/run/epoch.
        // Reject wrong owner/mode/id before touching the healthy slot.
        if ticket.id != id
            || ticket.worktree != key
            || ticket.target != Basis::PackedOfsConflicts.target(ctx)?
            || !valid_token(id)
            || ticket.sample.is_some()
        {
            return Err(changed());
        }
        authority = Some(service.authority_guard(COMMAND, ctx.epoch)?);
        owner = Some(service.owner_subscription_guard(sub)?);
        let original = owner
            .as_mut()
            .ok_or_else(changed)?
            .with_slot(|slot| OfsReview::take(slot, &ticket, now_ms()))??;
        let marker = json!({"retainedBusy":id,"target":ticket.target});
        write(s, TICKET, &marker, now_ms())?;
        original.current(now_ms())?;
        Ok((ticket, marker, original))
    });
    drop(owner);
    drop(authority);
    outcome
}

// Expired or interrupted reviews are dismissible without a live ephemeral
// offer; retiring this exact original ID/target cannot consume another.
pub(super) fn dismiss(ctx: &Context<'_>, id: &str) -> Result<Value> {
    staged(
        ctx,
        |s| {
            let raw = read(s, TICKET)?.ok_or_else(changed)?;
            let target = Basis::PackedOfsConflicts.target(ctx)?;
            if !valid_token(id)
                || raw["target"] != target
                || (raw["retainedBusy"] != id
                    && !serde_json::from_value::<Ticket>(raw.clone()).is_ok_and(|t| t.id == id))
            {
                return Err(changed());
            }
            clear(s)?;
            Ok(target)
        },
        |_| Ok(()),
        |target, (), slot| {
            if slot
                .as_ref()
                .is_some_and(|review| review.id == id && review.target == target)
            {
                slot.take();
            }
            json!({"status":"dismissed","review":id})
        },
    )
}

#[cfg(test)]
#[path = "retained_ofs_consent_tests.rs"]
mod tests;
