//! Keyset pages read only from the existing primary connection. No database
//! guard or Vault admission guard spans invoice signature verification.
use super::super::source_boundary;
use super::{
    Context, Coverage, Intent, Lease, MAX, OrchestrationService, OrchestrationStore, PAGE, Result,
    Selection, Stamp, Subject, Target, changed, fingerprint, invalid,
    scope_evidence::{Accumulator, Grouping, MAX_TURNS},
};
use crate::orchestration::store::now_ms;
use rusqlite::params;
use serde_json::{Value, json};

impl Intent {
    pub(super) fn context<'a>(
        &'a self,
        owner: &'a OrchestrationService,
        lease: &Lease,
    ) -> Context<'a> {
        Context {
            instance: owner.instance_id(),
            epoch: lease.epoch,
            scope: &self.scope,
            renewal: &self.renewal,
            target: match &self.subject {
                Subject::Run { run_id } => Target::Run(run_id),
                Subject::Trigger { trigger } => Target::Trigger(trigger),
            },
            include_accounts: !self.account(),
            now: now_ms(),
        }
    }

    pub fn response(&self, status: &str, total: usize) -> Value {
        let mut view = json!({"status":status,"scopeKey":self.scope,"renewalReview":self.renewal,
            "target":self.subject,"turns":total,"limit":MAX});
        if self.idle_windows() {
            view["includeIdleWindows"] = json!(true);
        }
        if self.shared_cycles() {
            view["includeSharedCycles"] = json!(true);
        }
        if self.rotations() {
            view["allRotations"] = json!(true);
        }
        if self.projects() {
            view["allProjects"] = json!(true);
        }
        if self.shared() {
            view["allRuns"] = json!(true);
        }
        if self.account() {
            view["accountScope"] = json!(true);
        }
        if self.separate {
            view["separateSources"] = json!(true);
        }
        view
    }
}

pub(super) fn count(s: &OrchestrationStore, scope: &str, reset: i64) -> Result<usize> {
    s.conn
        .query_row(
            "SELECT COUNT(*) FROM budget_reservations
         WHERE scope_key=?1 AND reset_at_ms=?2 AND dispatch_id!='__policy__'",
            params![scope, reset],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|_| invalid())
        .and_then(|n| usize::try_from(n).map_err(|_| invalid()))
}

pub(super) enum Start {
    Scan(Box<Job>),
    Immediate(Value),
}

pub(super) struct Job {
    initial: Stamp,
    cursor: Stamp,
    pub intent: Intent,
    pub total: usize,
    pub checked: usize,
    reset: i64,
    accumulator: Accumulator,
}

impl Job {
    pub fn start(owner: &OrchestrationService, lease: &Lease, intent: Intent) -> Result<Start> {
        if let Subject::Run { run_id } = &intent.subject
            && intent.scope != format!("run:{run_id}")
        {
            return Err(invalid());
        }
        let s = owner.store_guard()?;
        lease.check(owner)?;
        let context = intent.context(owner, lease);
        let initial = Stamp::current(&s)?;
        let (reset, selected) = context.resolve(&s)?;
        if selected.is_some() {
            return Err(invalid());
        }
        let accumulator = Accumulator::start(&s, context.target, &intent.scope)?;
        let total = count(&s, &intent.scope, reset)?;
        if total > MAX {
            return Ok(Start::Immediate(intent.response("limit", total)));
        }
        if intent.separate && total < 2 {
            return Ok(Start::Immediate(intent.response("absent", total)));
        }
        if !intent.separate && total <= MAX_TURNS {
            return Ok(Start::Immediate(intent.response("standard", total)));
        }
        Ok(Start::Scan(Box::new(Self {
            initial,
            cursor: initial,
            intent,
            total,
            checked: 0,
            reset,
            accumulator,
        })))
    }

    pub fn progress(&self, lease: &Lease) -> Value {
        let mut view = self.intent.response("scanning", self.total);
        lease.attach(&mut view, self.checked);
        view
    }

    pub fn advance(&mut self, owner: &OrchestrationService, lease: &Lease) -> Result<bool> {
        let size = PAGE.min(self.total - self.checked);
        let rows = {
            let s = owner.store_guard()?;
            lease.check(owner)?;
            let current = Stamp::current(&s)?;
            if current != self.cursor {
                let (reset, _) = self.intent.context(owner, lease).resolve(&s)?;
                if reset != self.reset
                    || current.authorities != self.initial.authorities
                    || count(&s, &self.intent.scope, reset)? != self.total
                {
                    return Err(changed());
                }
                self.cursor = current;
            }
            self.accumulator
                .page(&s, &self.intent.scope, self.reset, size)?
        };
        if rows.len() != size || size == 0 {
            return Err(changed());
        }
        for row in rows {
            lease.check(owner)?;
            if row.missing() {
                return Ok(false);
            }
            let bill = row.verify()?;
            // Recheck the current session and accepted charge in small
            // critical sections. The next signature never holds this guard.
            let s = owner.store_guard()?;
            lease.check(owner)?;
            if !self.accumulator.add(
                &s,
                &self.intent.scope,
                self.reset,
                now_ms(),
                if self.intent.separate {
                    Grouping::Separate
                } else {
                    Grouping::Shared
                },
                row,
                bill,
            )? {
                return Ok(false);
            }
            self.checked += 1;
        }
        Ok(self.checked < self.total || self.accumulator.eligible(self.intent.separate))
    }

    pub fn finish(self, owner: &OrchestrationService, lease: &Lease) -> Result<Candidate> {
        let s = owner.store_guard()?;
        lease.check(owner)?;
        let context = self.intent.context(owner, lease);
        let (reset, _) = context.resolve(&s)?;
        if self.checked != self.total
            || reset != self.reset
            || count(&s, &self.intent.scope, reset)? != self.total
            || !self
                .accumulator
                .page(&s, &self.intent.scope, reset, 1)?
                .is_empty()
        {
            return Err(changed());
        }
        let evidence = self
            .accumulator
            .finish(self.intent.separate)?
            .ok_or_else(changed)?;
        let coverage = evidence.occurrences.map(|occurrences| Coverage {
            occurrences,
            turns: self.total,
        });
        let mut selection = context
            .assemble(
                &s,
                reset,
                evidence.accounts,
                Some(evidence.digest),
                coverage,
            )?
            .ok_or_else(changed)?;
        let end = selection.primary()?.current.cycle_end_ms;
        if end <= now_ms() {
            return Err(changed());
        }
        selection.digest = hex::encode(fingerprint(&json!([
            if self.intent.separate {
                "taomni.subscription.independent-sources.v1"
            } else {
                "taomni.subscription.large-period.v1"
            },
            selection.digest,
            lease.id,
            self.total,
            hex::encode(self.initial.authorities),
        ])));
        let final_stamp = Stamp::current(&s)?;
        if final_stamp.authorities != self.initial.authorities {
            return Err(changed());
        }
        drop(s);
        let mut response = self.intent.response("ready", self.total);
        lease.attach(&mut response, self.total);
        let mut choice = decision(&selection, &self.intent, lease, self.total);
        let mut audit: Value =
            serde_json::from_str(&selection.audit(&self.intent.scope, reset, end)?)
                .map_err(|_| changed())?;
        audit["verifiedTurns"] = json!(self.total);
        if self.intent.separate {
            source_boundary::project(&selection, &mut response, &mut choice, &mut audit)?;
        } else {
            response["boundary"] = selection.view()?;
            if let Some(members) = selection.members() {
                choice["accounts"] = json!(members);
            }
        }
        Ok(Candidate {
            initial: self.initial,
            local: None,
            rotation: None,
            version: final_stamp,
            scope: self.intent,
            choice,
            response,
            reset,
            end,
            audit: audit.to_string(),
        })
    }
}

fn decision(selection: &Selection, intent: &Intent, lease: &Lease, total: usize) -> Value {
    let mut choice = json!({"confirmed":true,"review":selection.digest,
        "batch":{"ticket":lease.id,"turns":total}});
    match &intent.subject {
        Subject::Run { run_id } => choice["runId"] = json!(run_id),
        Subject::Trigger { trigger } => {
            choice["trigger"] = json!(trigger);
            choice["coverage"] = json!(selection.coverage);
        }
    }
    choice
}

// No raw envelopes survive page verification. A completed ticket retains
// only the exact approved projection and audit, never issuer secrets.
#[derive(Clone)]
pub(super) struct Candidate {
    pub initial: Stamp,
    pub local: Option<super::Terms>,
    pub rotation: Option<super::rotation::Gate>,
    pub version: Stamp,
    pub scope: Intent,
    pub choice: Value,
    pub response: Value,
    pub reset: i64,
    pub end: i64,
    pub audit: String,
}

impl Candidate {
    pub fn recheck(mut self, owner: &OrchestrationService, lease: &Lease) -> Result<Self> {
        // A private login replacement does not change the SQLite stamp.
        // Reopen the active credential outside both writer gates, even
        // when the budget and signed report rows are unchanged.
        if let Some(gate) = &self.rotation {
            lease.check(owner)?;
            gate.refresh(owner)?;
            lease.check(owner)?;
        }
        // Retry once if another write raced the background recheck. Changes
        // in other scopes are harmless when the complete proof is identical.
        for _ in 0..2 {
            lease.check(owner)?;
            let version = {
                let s = owner.store_guard()?;
                Stamp::current(&s)?
            };
            if version.authorities != self.initial.authorities || now_ms() >= self.end {
                return Err(changed());
            }
            if self.initial == self.version && self.version == version {
                return Ok(self);
            }
            let fresh = if let Some(terms) = &self.local {
                super::Scan::rebuild(owner, lease, self.scope.clone(), terms.clone())?
            } else {
                let Start::Scan(mut job) = Job::start(owner, lease, self.scope.clone())? else {
                    return Err(changed());
                };
                while job.checked < job.total {
                    if !job.advance(owner, lease)? {
                        return Err(changed());
                    }
                }
                job.finish(owner, lease)?
            };
            if fresh.choice != self.choice
                || fresh.response != self.response
                || fresh.audit != self.audit
            {
                return Err(changed());
            }
            if fresh.initial == fresh.version {
                return Ok(fresh);
            }
            self = fresh;
        }
        Err(changed())
    }
}
