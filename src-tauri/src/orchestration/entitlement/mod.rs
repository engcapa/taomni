//! A signed provider balance is a point-in-time statement about a plan.
//! It cannot price a request, release a reservation, or authorize a new one.
pub(in crate::orchestration) mod boundary;
mod comparison;
mod comparison_scan;

#[cfg(test)]
pub(super) use boundary::period_scan::windows::independent::limits::issue_test_limit;
mod inbox;
mod ledger;
mod scan;

use super::{
    Statement, amount, authenticate, currency, invalid, token,
    trust::{self, Identity, Signed},
};
use crate::orchestration::{
    contract::{ErrorCode, OrchestrationError},
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::Instant;

pub(crate) use ledger::migrate;

type Result<T> = std::result::Result<T, OrchestrationError>;
pub(crate) const COMMAND: &str = "orchestration_subscription_balance";
const TTL_MS: i64 = 120_000;
const LAST_MS: i64 = 8_640_000_000_000_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Balance {
    identity: Identity,
    profile_generation: String,
    dispatch_id: String,
    plan_id: String,
    report_id: String,
    revision: i64,
    currency: String,
    cycle_start_ms: i64,
    cycle_end_ms: i64,
    observed_at_ms: i64,
    issued_at_ms: i64,
    granted_nano: String,
    used_nano: String,
    remaining_nano: String,
}

impl Signed for Balance {
    fn identity(&self) -> &Identity {
        &self.identity
    }
    const DOMAIN: &'static [u8] = trust::SUBSCRIPTION_DOMAIN;
}

fn fingerprint(value: &Value) -> [u8; 32] {
    Sha256::digest(value.to_string().as_bytes()).into()
}

// A valid envelope alone does not establish that this is the one
// accepted charge for this provider receipt and native turn. The writer
// binds both unique keys on import even if the exit is still unknown.
pub(super) fn accepted_charge(
    s: &OrchestrationStore,
    bill: &Statement,
    amount: u128,
) -> Result<bool> {
    s.conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM fenced_turn_final_costs
          WHERE dispatch_id=?1 AND reservation_turn_id=?2 AND provider_instance=?3
            AND native_session_ref=?4 AND native_turn_id=?5 AND receipt_id=?6
            AND revision=?7 AND amount_nano=?8)",
            params![
                bill.dispatch_id,
                bill.reservation_turn_id,
                bill.identity.provider,
                bill.native_session,
                bill.native_turn,
                bill.receipt_id,
                bill.revision,
                amount.to_string()
            ],
            |row| row.get(0),
        )
        .map_err(|_| invalid())
}

fn changed() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::PreviewStale,
        false,
        "orch.error.subscriptionChanged",
    )
}

impl Balance {
    fn verified(store: &OrchestrationStore, raw: &str, received: i64) -> Result<Self> {
        let bill: Self = authenticate(raw)?;
        bill.validate(store, received)
    }

    fn validate(self, store: &OrchestrationStore, received: i64) -> Result<Self> {
        let bill = self;
        let i = &bill.identity;
        if bill.profile_generation != store.generation()
            || bill.revision < 1
            || ![&bill.plan_id, &bill.report_id, &bill.dispatch_id]
                .iter()
                .all(|v| token(v))
            || !currency::supported(&bill.currency)
            || bill.cycle_start_ms < 0
            || bill.cycle_start_ms >= bill.cycle_end_ms
            || bill.cycle_end_ms > LAST_MS
            || !(bill.cycle_start_ms..=bill.cycle_end_ms).contains(&bill.observed_at_ms)
            || !(bill.observed_at_ms..=received.min(LAST_MS)).contains(&bill.issued_at_ms)
            || amount(&bill.granted_nano)?.checked_sub(amount(&bill.used_nano)?)
                != Some(amount(&bill.remaining_nano)?)
        {
            return Err(invalid());
        }
        // An external account label cannot claim another local subscriber.
        // Require an exact previously bound identity and the same native session.
        let encoded = serde_json::to_string(i).map_err(|_| invalid())?;
        let known:bool=store.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM billing_identities b JOIN sessions s ON s.dispatch_id=b.dispatch_id
               WHERE b.dispatch_id=?1 AND b.profile_generation=?2 AND b.identity_json=?3
                 AND b.verified_at_ms<=?4 AND s.provider=?5 AND s.native_session_ref=b.native_session_ref)",
            params![bill.dispatch_id,bill.profile_generation,encoded,bill.issued_at_ms,i.provider],
            |r|r.get(0)
        ).map_err(|_|invalid())?;
        if !known {
            return Err(invalid());
        }
        Ok(bill)
    }

    fn series_for(generation: &str, identity: &Identity, plan: &str) -> String {
        hex::encode(fingerprint(&json!([
            generation,
            identity.issuer,
            identity.provider,
            identity.account,
            plan
        ])))
    }

    fn series(&self) -> String {
        Self::series_for(&self.profile_generation, &self.identity, &self.plan_id)
    }

    fn statement_cycle(bill: &Statement) -> Result<String> {
        let plan = &bill.subscription.as_ref().ok_or_else(invalid)?.plan_id;
        let series = Self::series_for(&bill.profile_generation, &bill.identity, plan);
        Ok(hex::encode(fingerprint(&json!([
            series,
            bill.cycle_start_ms
        ]))))
    }

    fn cycle(&self) -> String {
        hex::encode(fingerprint(&json!([self.series(), self.cycle_start_ms])))
    }

    fn view(&self) -> Value {
        json!({
            "cycleRef":self.cycle(), "provider":self.identity.provider,
            "accountAlias":self.identity.account_alias(&self.profile_generation),
            "planId":self.plan_id,"revision":self.revision.to_string(),"currency":self.currency,
            "cycleStartMs":self.cycle_start_ms,"cycleEndMs":self.cycle_end_ms,
            "observedAtMs":self.observed_at_ms,"issuedAtMs":self.issued_at_ms,
            "grantedNano":self.granted_nano,"usedNano":self.used_nano,"remainingNano":self.remaining_nano,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    action: Action,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Action {
    ComparisonScan {
        operation: comparison_scan::Operation,
    },
    PeriodScan {
        operation: boundary::period_scan::Operation,
    },
    RestrictedRenewal {
        operation: boundary::period_scan::windows::independent::renewal::Operation,
    },
    IndependentLimit {
        operation: boundary::period_scan::windows::independent::limits::Operation,
    },
    IndependentPeriods {
        operation: boundary::period_scan::windows::independent::Operation,
    },
    PeriodWindows {
        operation: boundary::period_scan::windows::Operation,
    },
    Inbox {
        operation: inbox::Operation,
    },
    Boundary {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        #[serde(default)]
        include_accounts: bool,
    },
    TriggerBoundary {
        trigger: boundary::Trigger,
        scope_key: String,
        renewal_review: String,
        #[serde(default)]
        include_accounts: bool,
    },
    History {
        cursor: Option<ledger::Cursor>,
    },
    Compare {
        cycle_ref: String,
        revision: String,
    },
    Review {
        statement: String,
    },
    Apply {
        statement: String,
        review: String,
        confirmed: bool,
    },
    Dismiss {
        review: String,
    },
}

enum Origin {
    Manual,
    Reading,
    Inbox(String),
}

pub(in crate::orchestration) struct Ticket {
    origin: Origin,
    id: String,
    epoch: u64,
    issued: i64,
    since: Instant,
    digest: [u8; 32],
}

impl Ticket {
    fn check(&self, epoch: u64, now: i64) -> Result<()> {
        if self.epoch != epoch
            || !(self.issued..self.issued.saturating_add(TTL_MS)).contains(&now)
            || self.since.elapsed().as_millis() >= TTL_MS as u128
        {
            return Err(changed());
        }
        Ok(())
    }
}

fn take(owner: &OrchestrationService, id: &str, epoch: u64) -> Result<Ticket> {
    let mut ticket = owner.subscription_review.lock().map_err(|_| changed())?;
    if ticket
        .as_ref()
        .is_none_or(|t| t.id != id || t.epoch != epoch)
    {
        return Err(changed());
    }
    let ticket = ticket.take().ok_or_else(changed)?;
    ticket.check(epoch, now_ms())?;
    Ok(ticket)
}

pub(crate) fn execute(
    owner: &OrchestrationService,
    label: &str,
    epoch: u64,
    request: Request,
) -> Result<Value> {
    if label != "main" || !owner.is_primary_writer() || owner.generation() != request.generation {
        return Err(invalid());
    }
    let generation = request.generation;
    if let Action::ComparisonScan { operation } = &request.action {
        let result = comparison_scan::execute(owner, epoch, operation)?;
        return Ok(json!({"generation":generation,"result":result}));
    }
    if let Action::RestrictedRenewal { operation } = &request.action {
        let result =
            boundary::period_scan::windows::independent::renewal::execute(owner, epoch, operation)?;
        return Ok(json!({"generation":generation,"result":result}));
    }
    if let Action::IndependentLimit { operation } = &request.action {
        let result =
            boundary::period_scan::windows::independent::limits::execute(owner, epoch, operation)?;
        return Ok(json!({"generation":generation,"result":result}));
    }
    if let Action::IndependentPeriods { operation } = &request.action {
        let result = boundary::period_scan::windows::independent::execute(owner, epoch, operation)?;
        return Ok(json!({"generation":generation,"result":result}));
    }
    if let Action::PeriodWindows { operation } = &request.action {
        let result = boundary::period_scan::windows::execute(owner, epoch, operation)?;
        return Ok(json!({"generation":generation,"result":result}));
    }
    if let Action::PeriodScan { operation } = &request.action {
        let result = boundary::period_scan::execute(owner, epoch, operation)?;
        return Ok(json!({"generation":generation,"result":result}));
    }
    if let Action::Inbox { operation } = &request.action {
        let result = inbox::execute(owner, epoch, &generation, operation)?;
        return Ok(json!({"generation":generation,"result":result}));
    }
    let value=owner.commit_admitted(COMMAND,epoch,|s|{
        if generation!=s.generation() {return Err(changed());}
        let now=now_ms();
        match request.action {
            Action::Inbox { .. }
            | Action::RestrictedRenewal { .. }
            | Action::IndependentLimit { .. }
            | Action::IndependentPeriods { .. }
            | Action::PeriodWindows { .. }
            | Action::PeriodScan { .. }
            | Action::ComparisonScan { .. } => Err(invalid()),
            Action::History{cursor}=>ledger::history(s,cursor),
            Action::Boundary{run_id,scope_key,renewal_review,include_accounts} =>
                boundary::offer(s,owner,epoch,now,boundary::Target::Run(&run_id),&scope_key,&renewal_review,include_accounts),
            Action::TriggerBoundary{trigger,scope_key,renewal_review,include_accounts} =>
                boundary::offer(s,owner,epoch,now,boundary::Target::Trigger(&trigger),&scope_key,&renewal_review,include_accounts),
            Action::Compare{cycle_ref,revision}=>{
                let report=ledger::latest(s,&cycle_ref)?.ok_or_else(changed)?;
                if revision!=report.balance.revision.to_string(){return Err(changed());}
                let (detail,_)=comparison::current(s,&report.balance)?;
                Ok(json!({"status":"compared","balance":report.balance.view(),"detail":detail}))
            }
            Action::Review{statement}=>{
                owner.subscription_review.lock().map_err(|_|changed())?.take();
                let change=ledger::Change::prepare(s,&statement,now)?;
                let id=uuid::Uuid::new_v4().to_string();
                let issued=now_ms();
                *owner.subscription_review.lock().map_err(|_|changed())?=Some(Ticket{
                    origin:Origin::Manual,id:id.clone(),epoch,issued,since:Instant::now(),digest:change.digest,
                });
                Ok(json!({"status":"review","review":id,"expiresAtMs":issued+TTL_MS,"summary":change.summary}))
            }
            Action::Dismiss{review}=>{
                take(owner,&review,epoch)?;
                Ok(json!({"status":"dismissed","review":review}))
            }
            Action::Apply{statement,review,confirmed}=>{
                let ticket=take(owner,&review,epoch)?;
                if !confirmed || !matches!(&ticket.origin,Origin::Manual) {return Err(changed());}
                let change=ledger::Change::prepare(s,&statement,now)?;
                if ticket.digest!=change.digest {return Err(changed());}
                change.install(s,&statement,now)?;
                ticket.check(epoch,now_ms())?;
                s.conn.execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                     VALUES(?1,'desktop:main','billing.subscription.v1','confirmed',?2,?3)",
                    params![review,if change.replay{"replayed"}else{"committed"},now]
                ).map_err(|_|invalid())?;
                Ok(json!({"status":"applied","review":review,"summary":change.summary}))
            }
        }
    })?;
    let _gate = owner.authority_guard(COMMAND, epoch)?;
    Ok(json!({"generation":generation,"result":value}))
}
