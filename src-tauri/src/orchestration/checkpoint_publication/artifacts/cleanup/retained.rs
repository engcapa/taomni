//! An owner can verify a retained, quarantined checkout, keep a single
//! local baseline and compare it again. No cleanup command is issued.
use super::*;
use crate::orchestration::git_branch_read::retained::{
    Anchor, Issue, MAX_BYTES, MAX_ENTRIES, Probe, Sample,
};
use std::{cell::Cell, time::Instant};
#[path = "retained_ofs_consent.rs"]
mod ofs_consent;
pub(in crate::orchestration) use ofs_consent::OfsReview;
pub(super) use ofs_consent::commit_basis;
#[path = "retained_ref_consent.rs"]
mod ref_consent;
pub(in crate::orchestration) use ref_consent::RefReview;
#[path = "retained_ref_observation.rs"]
mod ref_observation;
pub(super) use ref_observation::execute_ref;

#[path = "retained_index.rs"]
mod index;
pub(in crate::orchestration) use index::ReviewedEntry;
pub(super) use index::recovery;
#[path = "retained_tree.rs"]
mod tree;
pub(super) use tree::Basis;
#[path = "retained_record.rs"]
mod record;
#[path = "registration.rs"]
pub(super) mod registration;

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
    Compare {
        worktree_id: String,
        review: String,
        confirmed: bool,
    },
    Keep {
        worktree_id: String,
        review: String,
        confirmed: bool,
    },
    Dismiss {
        review: String,
    },
}

/// No Keep, restoration or object selection can be supplied on the packed
/// observation wire. Every approval is independently reviewed and consumed.
#[derive(Deserialize)]
#[serde(
    tag = "type",
    deny_unknown_fields,
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(in crate::orchestration) enum PackedAction {
    Inspect {
        worktree_id: String,
    },
    Compare {
        worktree_id: String,
        review: String,
        confirmed: bool,
    },
    Dismiss {
        review: String,
    },
}

pub(super) fn execute_packed(ctx: &Context<'_>, action: PackedAction) -> Result<Value> {
    packed_action(ctx, action, Basis::PackedConflicts)
}

// The OFS route has its own purpose and cannot reuse a loose or direct
// approval. Same narrow action shape, but no generic Keep or file choice.
pub(super) fn execute_packed_ofs(ctx: &Context<'_>, action: PackedAction) -> Result<Value> {
    packed_action(ctx, action, Basis::PackedOfsConflicts)
}

fn packed_action(ctx: &Context<'_>, action: PackedAction, basis: Basis) -> Result<Value> {
    let action = match action {
        PackedAction::Inspect { worktree_id } => Action::Inspect { worktree_id },
        PackedAction::Compare {
            worktree_id,
            review,
            confirmed,
        } => Action::Compare {
            worktree_id,
            review,
            confirmed,
        },
        PackedAction::Dismiss { review } => Action::Dismiss { review },
    };
    execute(ctx, action, basis)
}

struct Candidate {
    index: Option<index::Evidence>,
    artifact: Option<Entry>,
    item: Item,
    generation: String,
    run: String,
    fingerprint: String,
    prior: Option<record::Saved>,
}

fn protected(id: &str, reason: impl Serialize) -> Value {
    json!({"status":"protected","worktreeId":id,"reason":reason})
}

// Do not even open a directory for a copied, unauthorized, unrelated or
// pre-upgrade record. Distinguish the remedy without exposing its path.
fn obstruction(s: &OrchestrationStore, run: &str, id: &str) -> Result<Option<&'static str>> {
    s.conn.query_row(
      "SELECT CASE
       WHEN c.key IS NULL OR NOT json_valid(c.value_json) THEN 'noOrigin'
       WHEN json_type(c.value_json,'$.detached') IS NOT NULL
         OR json_extract(c.value_json,'$.generation') IS NOT ?3 THEN 'detached'
       WHEN z.key IS NOT NULL OR json_extract(c.value_json,'$.state') IS NOT 'pending' THEN 'otherReceipt'
       WHEN a.key IS NULL OR NOT json_valid(a.value_json) THEN 'noOrigin'
       WHEN json_type(a.value_json,'$.verifiedAtMs') IS NOT 'null' THEN 'otherReceipt'
       WHEN w.quarantined!=1 THEN 'notQuarantined'
       WHEN d.id IS NULL OR d.environment_id!='local' OR d.agent_id!=t.agent_id
         OR EXISTS(SELECT 1 FROM tasks u WHERE u.run_id=w.run_id
              AND (u.active_dispatch_id IS NOT NULL OR u.state NOT IN ('completed','failed','cancelled','circuit_broken')))
         OR EXISTS(SELECT 1 FROM dispatches x JOIN tasks y ON x.task_id=y.id WHERE y.run_id=w.run_id AND
             (x.state!='settled' OR x.settled_at IS NULL OR x.slot_held!=0
             OR EXISTS(SELECT 1 FROM budget_reservations b WHERE b.dispatch_id=x.id AND b.state NOT IN ('settled','released'))
             OR EXISTS(SELECT 1 FROM questions q WHERE q.dispatch_id=x.id AND q.status='open')
             OR EXISTS(SELECT 1 FROM approvals p WHERE p.dispatch_id=x.id AND p.state IN ('open','allowed') AND p.consumed_at IS NULL)))
         OR EXISTS(SELECT 1 FROM effects e WHERE e.run_id=w.run_id AND e.state NOT IN ('confirmed','failed'))
         OR EXISTS(SELECT 1 FROM pr_watches p WHERE p.run_id=w.run_id AND p.terminated=0)
         OR EXISTS(SELECT 1 FROM handoffs h JOIN tasks u ON u.id=h.source_task_id
              WHERE u.run_id=w.run_id AND h.delivery_state='pending') THEN 'dependency'
       ELSE NULL END
       FROM worktrees w JOIN tasks t ON t.id=w.task_id AND t.run_id=w.run_id
       LEFT JOIN dispatches d ON d.id=w.owner_dispatch_id AND d.task_id=t.id
       LEFT JOIN settings c ON c.key='worktree.cleanup.v1.'||w.id
       LEFT JOIN settings a ON a.key='artifact.retire.v1.checkout.'||w.id
       LEFT JOIN settings z ON z.key='artifact.retire.v1.observed.'||w.id
       WHERE w.id=?1 AND w.run_id=?2",
       params![id,run,s.generation()],|r|r.get::<_,Option<String>>(0)
    ).map_err(|_|changed()).and_then(|reason|match reason.as_deref(){
        None=>Ok(None),
        Some("noOrigin")=>Ok(Some("noOrigin")),
        Some("detached")=>Ok(Some("detached")),
        Some("otherReceipt")=>Ok(Some("otherReceipt")),
        Some("notQuarantined")=>Ok(Some("notQuarantined")),
        Some("dependency")=>Ok(Some("dependency")),
        _=>Err(changed()),
    })
}

impl Candidate {
    fn load(s: &OrchestrationStore, run: &str, key: &str, now: i64, basis: Basis) -> Result<Self> {
        if registered(s, key)? {
            return Err(changed());
        }
        Self::read_source(s, run, key, now, basis)
    }
    fn source(s: &OrchestrationStore, run: &str, key: &str, now: i64) -> Result<Self> {
        Self::read_source(s, run, key, now, Basis::Fingerprint)
    }
    fn read_source(
        s: &OrchestrationStore,
        run: &str,
        key: &str,
        now: i64,
        basis: Basis,
    ) -> Result<Self> {
        if obstruction(s, run, key)?.is_some() {
            return Err(changed());
        }
        let mut item = Item::bound(s, run, key, now, true)?;
        let source = &item.receipt.origin;
        if !item.quarantine
            || item.receipt.verified_at_ms.is_some()
            || !refs::segment(&source.admin)
            || source.branch.len() > 256
            || !source.branch.split('/').all(refs::segment)
            || !refs::oid(&source.head)
        {
            return Err(changed());
        }
        let raw: Intent = serde_json::from_str(&item.raw).map_err(|_| changed())?;
        if !basis.staging()
            && (raw.stage_hold.is_some()
                || crate::orchestration::artifact_retirement::staging::blocks_unadvertised_ref(
                    s, key,
                )?)
        {
            return Err(changed());
        }
        let artifact = match basis {
            Basis::Fingerprint => None,
            Basis::Checkpoint
            | Basis::Index
            | Basis::IndexV3
            | Basis::IndexV4
            | Basis::Conflicts
            | Basis::PackedConflicts
            | Basis::PackedOfsConflicts
            | Basis::PackedRefConflicts => {
                Some(tree::original(s, run, &mut item, &raw.fingerprint)?)
            }
        };
        let prior = record::load(s, &item, now, artifact.as_ref().map(|v| v.preserved))?;
        let mut candidate = Self {
            index: None,
            artifact,
            item,
            generation: s.generation().to_owned(),
            run: run.to_owned(),
            fingerprint: raw.fingerprint,
            prior,
        };
        if basis.staging() {
            candidate.index = Some(index::Evidence::load(
                s,
                &candidate,
                raw.stage_hold,
                basis,
                now,
            )?);
        }
        Ok(candidate)
    }

    fn anchor(&self) -> Anchor<'_> {
        let source = &self.item.receipt.origin;
        Anchor {
            repo: &source.repo.root,
            common: &source.repo.common,
            checkout: &source.checkout,
            repo_id: &source.repo.location,
            common_digest: &source.repo.identity,
            parent_id: &source.parent,
            checkout_id: &source.object,
            admin: &source.admin,
            admin_id: &source.admin_id,
            branch: &source.branch,
            head: &source.head,
        }
    }

    fn current(
        &self,
        s: &OrchestrationStore,
        run: &str,
        now: i64,
        probe: &Probe,
        expected: &str,
    ) -> Result<()> {
        let fresh = Self::load(s, run, &self.item.key, now, self.basis())?;
        let loaded = self.anchor().open().map_err(|_| changed())?;
        if fresh.item.stamp != self.item.stamp
            || fresh.prior != self.prior
            || fresh.index != self.index
            || loaded.stamp != probe.stamp
            || self.stamp(&loaded)? != expected
        {
            return Err(changed());
        }
        Ok(())
    }

    fn stamp(&self, probe: &Probe) -> Result<String> {
        let plain = digest(&(
            "worktree.retained.review.v1",
            self.witness(probe).map_err(|_| changed())?,
            &self.item.stamp,
            &probe.stamp,
            &self.prior,
        ))?;
        match &self.index {
            None => Ok(plain),
            Some(evidence) => digest(&("worktree.retained.index.review.v1", plain, evidence)),
        }
    }

    fn view(&self, probe: &Probe, review: &str, deadline: i64) -> Value {
        let origin = &self.item.receipt.origin;
        json!({"status":"inspection","worktreeId":self.item.key,"taskId":self.item.task,
            "dispatchId":self.item.dispatch,"quarantined":true,"startedAtMs":self.item.created,
            "review":review,"expiresAtMs":deadline,"previousAtMs":self.prior.as_ref().map(|p|p.time),
            "checkout":origin.checkout,"repoRoot":origin.repo.root,"branch":origin.branch,"head":origin.head,
            "gitLocked":probe.locked,"limitEntries":MAX_ENTRIES,"limitBytes":MAX_BYTES})
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ticket {
    id: String,
    target: String,
    worktree: String,
    created: i64,
    stamp: String,
    // A second and separately confirmed ticket pins the measured file set.
    sample: Option<String>,
}

struct Claim<'a, 'b> {
    context: &'a Context<'b>,
    id: String,
    marker: Value,
    basis: Basis,
    start: i64,
    since: Instant,
    expired: Cell<bool>,
}

impl<'a, 'b> Claim<'a, 'b> {
    fn new(context: &'a Context<'b>, id: String, start: i64, basis: Basis) -> Result<Self> {
        let marker = json!({"retainedBusy":id,"target":basis.target(context)?});
        Ok(Self {
            context,
            id,
            marker,
            basis,
            start,
            since: Instant::now(),
            expired: Cell::new(false),
        })
    }
    fn timely_at(&self, now: i64) -> Result<()> {
        let elapsed = !(self.start..self.start.saturating_add(TTL)).contains(&now)
            || self.since.elapsed().as_millis() >= TTL as u128;
        if matches!(
            self.basis,
            Basis::PackedOfsConflicts | Basis::PackedRefConflicts
        ) && (elapsed || self.expired.get())
        {
            self.expired.set(true);
            return Err(changed());
        }
        if elapsed {
            return Err(changed());
        }
        Ok(())
    }

    fn timely(&self) -> Result<()> {
        self.timely_at(now_ms())
    }

    fn commit<T>(&self, write: impl FnOnce(&OrchestrationStore) -> Result<T>) -> Result<T> {
        if self.basis == Basis::PackedRefConflicts {
            return ref_consent::commit(self.context, |_| self.timely(), write);
        }
        commit_basis(self.context, self.basis, |_| self.timely(), write)
    }

    fn check(&self, s: &OrchestrationStore) -> Result<i64> {
        let now = now_ms();
        let owner = self.context.service;
        if let Some(sub) = self.context.index_owner {
            owner.with_owner_subscription(sub, || Ok(()))?;
        }
        self.timely_at(now)?;
        if owner.is_vault_locked()
            || owner.vault_epoch() != self.context.epoch
            || owner.is_frozen()
            || !owner.is_primary_writer()
            || owner.generation() != s.generation()
            || read(s, TICKET)?.as_ref() != Some(&self.marker)
        {
            return Err(changed());
        }
        Ok(now)
    }
    fn live(&self) -> bool {
        self.context
            .service
            .store_guard()
            .is_ok_and(|s| self.check(&s).is_ok())
    }
    fn reject(&self, candidate: &Candidate, issue: Issue) -> Result<Value> {
        if issue == Issue::Interrupted {
            return Err(changed());
        }
        self.commit(|s| {
            let now = self.check(s)?;
            let key = &candidate.item.key;
            let fresh = Candidate::load(s, self.context.run, key, now, candidate.basis())?;
            if fresh.item.stamp != candidate.item.stamp
                || fresh.prior != candidate.prior
                || fresh.index != candidate.index
            {
                return Err(changed());
            }
            clear(s)?;
            if issue == Issue::Missing && candidate.prior.is_some() {
                return Ok(protected(key, "baselineMissing"));
            }
            Ok(protected(key, issue))
        })
    }
}

fn clear(s: &OrchestrationStore) -> Result<()> {
    if s.conn
        .execute("DELETE FROM settings WHERE key=?1", [TICKET])
        .map_err(|_| changed())?
        != 1
    {
        return Err(changed());
    }
    Ok(())
}

fn inspect(ctx: &Context<'_>, key: &str, basis: Basis) -> Result<Value> {
    if basis == Basis::PackedRefConflicts {
        return Err(invalid());
    }
    let claim = Claim::new(ctx, Uuid::new_v4().to_string(), now_ms(), basis)?;
    let initial = claim.commit(|s| {
        owned(s, ctx.run, claim.start)?;
        if let Some(sub) = ctx.index_owner {
            ctx.service
                .with_owner_subscription(sub, || write(s, TICKET, &claim.marker, claim.start))?;
        } else {
            write(s, TICKET, &claim.marker, claim.start)?;
        }
        if let Some(reason) = obstruction(s, ctx.run, key)? {
            clear(s)?;
            return Ok(Err(protected(key, reason)));
        }
        // Do not reveal a later observation before proving the selected
        // checkout belongs to this very archived run.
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
        Ok(item) => item,
        Err(blocked) => return Ok(blocked),
    };
    let probe = match candidate.anchor().verify(&mut || claim.live()) {
        Ok(probe) => probe,
        Err(issue) => return claim.reject(&candidate, issue),
    };
    if let Err(issue) = candidate.witness(&probe) {
        return claim.reject(&candidate, issue);
    }
    let ofs = if basis == Basis::PackedOfsConflicts {
        match index::inspect_ofs_origin(&candidate, &probe, &mut || claim.live()) {
            Ok(original) => Some(original),
            Err(issue) => return claim.reject(&candidate, issue),
        }
    } else {
        None
    };
    let stamp = candidate.stamp(&probe)?;
    let finish = |s: &OrchestrationStore| {
        let now = claim.check(s)?;
        candidate.current(s, ctx.run, now, &probe, &stamp)?;
        if let Some(original) = &ofs {
            original.recheck(&probe).map_err(|_| changed())?;
        }

        let ticket = Ticket {
            id: claim.id.clone(),
            worktree: key.to_owned(),
            target: basis.target(ctx)?,
            created: claim.start,
            stamp,
            sample: None,
        };
        write(s, TICKET, &json!(ticket), now)?;
        let view = candidate.project(
            candidate.view(&probe, &ticket.id, ticket.created + TTL),
            None,
        );
        Ok((ticket, view))
    };
    if basis == Basis::PackedOfsConflicts {
        ofs_consent::issue(ctx, claim.since, finish)
    } else {
        claim.commit(|s| finish(s).map(|(_, view)| view))
    }
}

fn consume(
    ctx: &Context<'_>,
    id: &str,
    key: &str,
    basis: Basis,
) -> Result<(Ticket, Value, Option<OfsReview>)> {
    if basis == Basis::PackedRefConflicts {
        return Err(invalid());
    }
    if basis == Basis::PackedOfsConflicts {
        let (ticket, marker, original) = ofs_consent::consume(ctx, id, key)?;
        return Ok((ticket, marker, Some(original)));
    }
    let (ticket, marker) = commit_basis(
        ctx,
        basis,
        |(ticket, _): &(Ticket, Value)| {
            if !(ticket.created..ticket.created.saturating_add(TTL)).contains(&now_ms()) {
                return Err(changed());
            }
            Ok(())
        },
        |s| {
            let value = read(s, TICKET)?.ok_or_else(changed)?;
            let ticket: Ticket = serde_json::from_value(value).map_err(|_| changed())?;
            if ticket.id != id || ticket.target != basis.target(ctx)? || !valid_token(id) {
                return Err(changed());
            }
            let marker = json!({"retainedBusy":id,"target":ticket.target});
            write(s, TICKET, &marker, now_ms())?;
            Ok((ticket, marker))
        },
    )?;
    Ok((ticket, marker, None))
}

fn sample(
    ctx: &Context<'_>,
    id: &str,
    key: &str,
    confirmed: bool,
    keep: bool,
    basis: Basis,
    reviewed: Option<&[ReviewedEntry]>,
) -> Result<Value> {
    if basis == Basis::PackedRefConflicts {
        return Err(invalid());
    }
    let (ticket, marker, original) = consume(ctx, id, key, basis)?;
    if !confirmed
        || ticket.worktree != key
        || ticket.sample.is_some() != keep
        || (basis == Basis::IndexV4 && keep) != reviewed.is_some()
        || reviewed.is_some_and(|items| items.len() > 2 * MAX_ENTRIES)
    {
        return Err(changed());
    }
    let mut claim = Claim::new(ctx, id.to_owned(), ticket.created, basis)?;
    if basis == Basis::PackedOfsConflicts {
        // The original approval's monotonic clock, never this invocation.
        claim.since = original.ok_or_else(changed)?.since();
        claim.timely()?;
    }
    if claim.marker != marker {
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
    let measured = match basis {
        Basis::Fingerprint => probe.sample(source.head, &mut || claim.live()),
        Basis::Checkpoint => probe.sample_tree(source.head, &mut || claim.live()),
        Basis::Conflicts | Basis::PackedConflicts | Basis::PackedOfsConflicts => {
            return index::compare_conflicts(&candidate, &source, &probe, &claim, &ticket);
        }
        Basis::Index | Basis::IndexV3 | Basis::IndexV4 => {
            return index::compare(&candidate, &source, &probe, &claim, &ticket, reviewed);
        }
        Basis::PackedRefConflicts => return Err(invalid()),
    };
    let sample = match measured {
        Ok(sample) => sample,
        Err(issue) => return claim.reject(&candidate, issue),
    };
    // Recheck all linked names after content IO, outside the writer.
    if source
        .verify(&mut || claim.live())
        .map_err(|_| changed())?
        .stamp
        != probe.stamp
    {
        return Err(changed());
    }
    ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        let now = claim.check(s)?;
        candidate.current(s, ctx.run, now, &probe, &ticket.stamp)?;
        sample.recheck(&probe).map_err(|_| changed())?;
        let now = claim.check(s)?;
        let seal = digest(&(
            &sample.metadata,
            &sample.content,
            sample.bytes,
            sample.files,
        ))?;
        let matched = candidate.matches(&sample)?;
        if keep {
            if !matched || candidate.prior.is_some() || ticket.sample.as_ref() != Some(&seal) {
                return Err(changed());
            }
            clear(s)?;
            return record::keep(s, &candidate, &probe, &sample, id, now);
        }
        let (status, next) = if !matched {
            ("different", None)
        } else if let Some(original) = &candidate.prior {
            (
                if !original.matches(&sample) {
                    "attributesChanged"
                } else if original.locked != probe.locked {
                    "lockChanged"
                } else {
                    "same"
                },
                None,
            )
        } else {
            ("matched", Some(Uuid::new_v4().to_string()))
        };
        if let Some(review) = next.as_ref() {
            let approval = Ticket {
                id: review.clone(),
                sample: Some(seal),
                ..ticket
            };
            write(s, TICKET, &json!(approval), now)?;
        } else {
            clear(s)?;
        }
        Ok(candidate.project(
            json!({"status":status,"worktreeId":key,"inspection":id,"review":next,
            "expiresAtMs":claim.start+TTL,"files":sample.files,"bytes":sample.bytes,
            "gitLocked":probe.locked,"previousAtMs":candidate.prior.as_ref().map(|p|p.time),
            "quarantined":true}),
            Some(sample.omitted),
        ))
    })
}

fn dismiss(ctx: &Context<'_>, id: &str, basis: Basis) -> Result<Value> {
    if basis == Basis::PackedRefConflicts {
        return Err(invalid());
    }
    if basis == Basis::PackedOfsConflicts {
        return ofs_consent::dismiss(ctx, id);
    }
    commit_basis(
        ctx,
        basis,
        |_| Ok(()),
        |s| {
            let raw = read(s, TICKET)?.ok_or_else(changed)?;
            if !valid_token(id)
                || raw["target"] != basis.target(ctx)?
                || (raw["retainedBusy"] != id
                    && !serde_json::from_value::<Ticket>(raw.clone()).is_ok_and(|t| t.id == id))
            {
                return Err(changed());
            }
            clear(s)?;
            Ok(json!({"status":"dismissed","review":id}))
        },
    )
}

pub(super) fn compressed(
    ctx: &Context<'_>,
    action: Action,
    reviewed: Option<&[ReviewedEntry]>,
) -> Result<Value> {
    match action {
        Action::Keep {
            worktree_id,
            review,
            confirmed,
        } if refs::segment(&worktree_id) => sample(
            ctx,
            &review,
            &worktree_id,
            confirmed,
            true,
            Basis::IndexV4,
            reviewed,
        ),
        other if reviewed.is_none() => execute(ctx, other, Basis::IndexV4),
        _ => Err(invalid()),
    }
}

pub(super) fn execute(ctx: &Context<'_>, action: Action, basis: Basis) -> Result<Value> {
    if basis == Basis::PackedRefConflicts {
        // REF uses its dedicated strict action, original monotonic latch
        // and owner gate. No generic compare, Keep or dismiss fallback.
        return Err(invalid());
    }
    match action {
        Action::Inspect { worktree_id } if refs::segment(&worktree_id) => {
            inspect(ctx, &worktree_id, basis)
        }
        Action::Compare {
            worktree_id,
            review,
            confirmed,
        } if refs::segment(&worktree_id) => {
            sample(ctx, &review, &worktree_id, confirmed, false, basis, None)
        }
        Action::Keep {
            worktree_id,
            review,
            confirmed,
        } if !matches!(
            basis,
            Basis::Index | Basis::Conflicts | Basis::PackedConflicts | Basis::PackedOfsConflicts
        ) && refs::segment(&worktree_id) =>
        {
            sample(ctx, &review, &worktree_id, confirmed, true, basis, None)
        }
        Action::Dismiss { review } => dismiss(ctx, &review, basis),
        _ => Err(invalid()),
    }
}
