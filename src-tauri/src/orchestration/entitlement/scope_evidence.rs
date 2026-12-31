//! A Run or its own cron budget has no permanent account selector. Discover
//! the closing period only from authenticated invoices for every reserved
//! turn. Never infer an account from a task label or a new login.
use super::super::accepted_charge;
use super::trigger_evidence::Registration;
use super::{Balance, OrchestrationStore, Result, Target, invalid, pair, params, source_boundary};
use crate::orchestration::{
    billing_identity::authenticate, billing_receipts::Statement,
    supervisor_actors::resolve_provider_model,
};
use rusqlite::OptionalExtension;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[path = "account_projects.rs"]
pub(super) mod account_projects;
#[path = "account_runs.rs"]
mod account_runs;
#[path = "scope_turns.rs"]
mod scope_turns;

pub(super) const MAX_TURNS: usize = 128;

pub(super) const MAX_ACCOUNTS: usize = 8;

pub(super) struct Account {
    pub previous: Balance,
    pub current: Balance,
    pub turns: usize,
}

impl Account {
    fn matches(&self, bill: &Statement) -> bool {
        let previous = &self.previous;
        previous.identity.account == bill.identity.account
            && previous.identity.provider == bill.identity.provider
            && previous.identity.issuer == bill.identity.issuer
            && previous.currency == bill.currency
            && previous.cycle_start_ms == bill.cycle_start_ms
            && previous.cycle_end_ms == bill.cycle_end_ms
            && bill
                .subscription
                .as_ref()
                .is_some_and(|v| v.plan_id == previous.plan_id)
    }

    fn same_source(&self, prior: &Account) -> bool {
        self.previous.identity.issuer == prior.previous.identity.issuer
            && self.previous.identity.provider == prior.previous.identity.provider
    }

    fn aligned(&self, prior: &Account) -> bool {
        self.previous.cycle_start_ms == prior.previous.cycle_start_ms
            && self.previous.cycle_end_ms == prior.previous.cycle_end_ms
            && self.current.cycle_start_ms == prior.current.cycle_start_ms
            && self.current.cycle_end_ms == prior.current.cycle_end_ms
    }
}

pub(super) struct Evidence {
    pub accounts: Vec<Account>,
    pub digest: String,
    pub occurrences: Option<usize>,
}

struct Origin {
    lead: String,
    project: String,
    trigger: Option<String>,
    binding: String,
}

fn origin(s: &OrchestrationStore, run: &str, scope: &str) -> Result<Origin> {
    if !super::token(run) {
        return Err(invalid());
    }
    let (lead,project):(String,String)=s.conn.query_row(
        "SELECT lead_agent,project_id FROM runs WHERE id=?1 AND state='active' AND coordinator_principal='desktop-human'",
        [run],|r|Ok((r.get(0)?,r.get(1)?))).map_err(|_|invalid())?;
    // A one-run composite policy has its own scope and its own turn
    // reservations. Never borrow the parallel run budget's usage rows.
    if scope == format!("run:{run}") || super::period_scan::account::selection(scope, run).is_ok() {
        return Ok(Origin {
            lead,
            project,
            trigger: None,
            binding: String::new(),
        });
    }
    let trigger = format!("cron-{run}");
    if scope != format!("trigger:{trigger}") {
        return Err(invalid());
    }
    let binding=s.conn.query_row(
        "SELECT json_array(id,kind,project_id,timezone,schedule,config_json,enabled,updated_at_ms)
          FROM automation_triggers WHERE id=?1 AND owner='desktop-human' AND kind='cron' AND project_id=?2
           AND json_extract(config_json,'$.leadAgent')=?3
           AND (json_type(config_json,'$.budgetScopeKey') IS NULL OR json_extract(config_json,'$.budgetScopeKey')=?4)",
        params![trigger,project,lead,scope],|r|r.get(0)).map_err(|_|invalid())?;
    Ok(Origin {
        lead,
        project,
        trigger: Some(trigger),
        binding,
    })
}

pub(super) struct Turn {
    dispatch: String,
    turn: String,
    agent: Option<String>,
    run: Option<String>,
    trigger: Option<String>,
    envelope: Option<String>,
    revision: Option<i64>,
    received: Option<i64>,
    schedule: Option<String>,
}

impl Origin {
    fn matches(
        &self,
        s: &OrchestrationStore,
        turn: &Turn,
        run: Option<&str>,
        scope: &str,
    ) -> Result<bool> {
        let Some(actual) = turn.run.as_deref() else {
            return Ok(false);
        };
        match self.trigger.as_deref() {
            Some(id) => Ok(Some(actual) != run && turn.trigger.as_deref() == Some(id)),
            None if Some(actual) == run => Ok(true),
            None => {
                // An occurrence can have the original Run's scope explicitly
                // assigned by its owner. A same-project Run alone is insufficient.
                let Some(id) = turn.trigger.as_deref() else {
                    return Ok(false);
                };
                let valid=s.conn.query_row(
                    "SELECT 1 FROM automation_triggers WHERE id=?1 AND owner='desktop-human' AND project_id=?2
                     AND json_extract(config_json,'$.budgetScopeKey')=?3 AND json_extract(config_json,'$.leadAgent')=?4",
                    params![id,self.project,scope,self.lead],|_|Ok(())).optional().map_err(|_|invalid())?;
                Ok(valid.is_some())
            }
        }
    }
}

impl Turn {
    pub(super) fn verify(&self) -> Result<Statement> {
        authenticate(self.envelope.as_deref().ok_or_else(invalid)?)
    }
    pub(super) fn missing(&self) -> bool {
        self.envelope.is_none()
    }
}

// Accumulate account totals and authenticated fingerprints. Only the last
// key, at most eight pairs and the occurrence proof set survive a page.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Grouping {
    Single,
    Shared,
    Separate,
}

pub(super) struct Accumulator {
    origin: Origin,
    run: Option<String>,
    registration: Option<Registration>,
    roster: Option<account_projects::Book>,
    accounts: BTreeMap<String, Account>,
    digest: Sha256,
    position: Option<(String, String)>,
}

impl Accumulator {
    pub(super) fn start(s: &OrchestrationStore, target: Target<'_>, scope: &str) -> Result<Self> {
        let (origin, run, registration) = match target {
            Target::Run(run) => (origin(s, run, scope)?, Some(run.to_owned()), None),
            Target::Trigger(trigger) => {
                let live = trigger.registration(s, scope)?;
                let origin = Origin {
                    lead: live.lead.clone(),
                    project: trigger.project_id.clone(),
                    trigger: Some(trigger.id.clone()),
                    binding: live.binding.clone(),
                };
                (origin, None, Some(live))
            }
        };

        let mut digest = Sha256::new();
        digest.update(b"taomni.subscription.signed-turns.v1\0");
        digest.update(serde_json::json!([origin.lead, origin.project, origin.binding]).to_string());
        Ok(Self {
            origin,
            run,
            registration,
            roster: None,
            digest,
            accounts: BTreeMap::new(),
            position: None,
        })
    }

    pub(super) fn for_account_runs(
        s: &OrchestrationStore,
        anchor: &str,
        projects: bool,
        rotations: Option<super::period_scan::rotation::Book>,
    ) -> Result<Self> {
        let mut source = Self::start(s, Target::Run(anchor), &format!("run:{anchor}"))?;
        if rotations.as_ref().is_some_and(|book| book.shared_cycles()) {
            source
                .digest
                .update(b"taomni.subscription.account-shared-cycles.v1");
        } else if rotations.is_some() {
            source
                .digest
                .update(b"taomni.subscription.account-project-rotations.v1");
        } else if projects {
            source
                .digest
                .update(b"taomni.subscription.account-projects.v1");
        } else {
            source.digest.update(b"taomni.subscription.account-runs.v1");
        }
        source.roster = Some(account_projects::Book::new(
            anchor,
            s.generation(),
            projects,
            rotations,
        ));
        Ok(source)
    }

    pub(super) fn page(
        &self,
        s: &OrchestrationStore,
        scope: &str,
        reset: i64,
        limit: usize,
    ) -> Result<Vec<Turn>> {
        scope_turns::turns(
            s,
            scope,
            reset,
            &self.origin,
            self.position.as_ref(),
            limit,
            self.roster
                .as_ref()
                .is_some_and(account_projects::Book::across_projects),
        )
    }

    // Every comparison uses the full independent-source ownership check,
    // including the dispatch login witness. The signed calendar itself is
    // checked against the exact account report in the read-only collector.
    pub(super) fn track_window(
        &mut self,
        s: &OrchestrationStore,
        scope: &str,
        now: i64,
        turn: Turn,
        bill: &Statement,
    ) -> Result<Option<u128>> {
        self.track(s, scope, now, Grouping::Separate, turn, bill)
    }

    pub(super) fn window_proof(
        self,
    ) -> Result<(String, Option<usize>, Option<account_projects::Ledger>)> {
        Ok((
            hex::encode(self.digest.finalize()),
            self.registration.map(|r| r.count()),
            self.roster
                .map(account_projects::Book::complete)
                .transpose()?,
        ))
    }

    fn track(
        &mut self,
        s: &OrchestrationStore,
        scope: &str,
        now: i64,
        grouping: Grouping,
        turn: Turn,
        bill: &Statement,
    ) -> Result<Option<u128>> {
        let digest = &mut self.digest;
        let origin = &self.origin;
        let (Some(raw), Some(agent), Some(revision), Some(received)) = (
            turn.envelope.as_deref(),
            turn.agent.as_deref(),
            turn.revision,
            turn.received,
        ) else {
            return Ok(None);
        };
        if self.roster.is_none() && !origin.matches(s, &turn, self.run.as_deref(), scope)? {
            return Ok(None);
        }
        if bill.profile_generation != s.generation()
            || bill.dispatch_id != turn.dispatch
            || bill.reservation_turn_id != turn.turn
            || bill.revision != revision
            || bill.issued_at_ms > now
            || !if let Some(expected) =
                crate::orchestration::provider_label::owner_agent(&bill.identity.provider)
            {
                agent == expected
                    && origin.lead == agent
                    && origin.trigger.is_none()
                    && turn.run.is_some()
                    && s.reviewed_owner_model(
                        &bill.identity.provider,
                        turn.run.as_deref(),
                        Some(&turn.dispatch),
                    )?
            } else {
                resolve_provider_model(agent, None)
                    .is_ok_and(|m| m.provider_instance == bill.identity.provider)
                    && resolve_provider_model(&origin.lead, None).is_ok_and(|m| {
                        if grouping == Grouping::Separate {
                            matches!(m.provider_instance, "codex" | "claude-code")
                        } else {
                            m.provider_instance == bill.identity.provider
                        }
                    })
            }
        {
            return Ok(None);
        }
        let (_, amount) = bill.validate(s, received)?;
        if !accepted_charge(s, bill, amount)? {
            return Ok(None);
        }
        if let Some(live) = &mut self.registration {
            let Some(proof) =
                live.verify(s, turn.run.as_deref().ok_or_else(invalid)?, bill, scope)?
            else {
                return Ok(None);
            };
            digest.update(proof.as_bytes());
        } else if grouping == Grouping::Separate {
            // Run sponsorship alone is not the identity of an occurrence.
            // A different Run must be reviewed under its own exact target.
            let actual = turn.run.as_deref().ok_or_else(invalid)?;
            if let Some(roster) = &mut self.roster {
                if let Some(ownership) = roster.record(s, actual, bill)? {
                    digest.update(ownership);
                }
            } else if self.run.as_deref() != Some(actual) {
                return Ok(None);
            }
            let Some(proof) = source_boundary::run_proof(s, actual, bill)? else {
                return Ok(None);
            };
            digest.update(proof);
        }
        self.position = Some((turn.dispatch, turn.turn));
        digest.update(
            serde_json::json!([
                turn.run,
                turn.trigger,
                turn.schedule,
                received,
                hex::encode(Sha256::digest(raw.as_bytes()))
            ])
            .to_string(),
        );

        Ok(Some(amount))
    }

    pub(super) fn add(
        &mut self,
        s: &OrchestrationStore,
        scope: &str,
        reset: i64,
        now: i64,
        grouping: Grouping,
        turn: Turn,
        bill: Statement,
    ) -> Result<bool> {
        if bill.cycle_end_ms != reset || self.track(s, scope, now, grouping, turn, &bill)?.is_none()
        {
            return Ok(false);
        }
        let accounts = &mut self.accounts;
        let alias = bill.identity.account_alias(s.generation());
        if !accounts.contains_key(&alias) {
            if accounts.len() >= MAX_ACCOUNTS
                || (grouping == Grouping::Single && !accounts.is_empty())
            {
                return Ok(false);
            }
            let Some((previous, current)) = pair(
                s,
                &bill.identity.account,
                &bill.identity.provider,
                reset,
                now,
            )?
            else {
                return Ok(false);
            };
            let incoming = Account {
                previous,
                current,
                turns: 0,
            };
            if accounts.values().next().is_some_and(|base| {
                !incoming.aligned(base)
                    || (grouping != Grouping::Separate && !incoming.same_source(base))
            }) {
                return Ok(false);
            }
            accounts.insert(alias.clone(), incoming);
        }
        let account = accounts.get_mut(&alias).ok_or_else(invalid)?;
        if !account.matches(&bill) {
            return Ok(false);
        }
        account.turns += 1;
        Ok(true)
    }

    pub(super) fn eligible(&self, separate: bool) -> bool {
        let Some(first) = self.accounts.values().next() else {
            return false;
        };
        let mixed = self.accounts.values().any(|a| !a.same_source(first));
        if separate != mixed {
            return false;
        }
        let mut reports = BTreeSet::new();
        self.accounts.len() == 1
            || self.accounts.values().all(|account| {
                reports.insert(&account.previous.report_id)
                    && reports.insert(&account.current.report_id)
            })
    }

    pub(super) fn finish(self, separate: bool) -> Result<Option<Evidence>> {
        if !self.eligible(separate) {
            return Ok(None);
        }
        let Self {
            accounts,
            digest,
            registration,
            ..
        } = self;
        Ok(Some(Evidence {
            accounts: accounts.into_values().collect(),
            digest: hex::encode(digest.finalize()),
            occurrences: registration.map(|verified| verified.count()),
        }))
    }
}

pub(super) fn signed(
    s: &OrchestrationStore,
    target: Target<'_>,
    scope: &str,
    reset: i64,
    now: i64,
    include_accounts: bool,
) -> Result<Option<Evidence>> {
    let mut accumulator = Accumulator::start(s, target, scope)?;
    let grouping = if include_accounts {
        Grouping::Shared
    } else {
        Grouping::Single
    };
    let rows = accumulator.page(s, scope, reset, MAX_TURNS + 1)?;
    if rows.is_empty() || rows.len() > MAX_TURNS {
        return Ok(None);
    }
    for turn in rows {
        if turn.missing() {
            return Ok(None);
        }
        let verified = turn.verify()?;
        if !accumulator.add(s, scope, reset, now, grouping, turn, verified)? {
            return Ok(None);
        }
    }
    accumulator.finish(false)
}
