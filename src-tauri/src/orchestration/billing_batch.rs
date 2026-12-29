//! Apply a bounded set of separately signed turn statements in a single writer
//! transaction. A review runs the same accounting and unconditionally rolls
//! it back. Its opaque, expiring ticket is held only by the current writer.
use super::{Staged, invalid, trust};
use crate::orchestration::{
    contract::{ErrorCode, OrchestrationError},
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use uuid::Uuid;

#[path = "billing_inbox/mod.rs"]
pub(crate) mod inbox;

type Result<T> = std::result::Result<T, OrchestrationError>;
pub(crate) const COMMAND: &str = "orchestration_billing_batch";
const MAX_ROWS: usize = 16;
const MAX_INPUT: usize = 128 * 1024;
const REVIEW_MS: i64 = 120_000;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Request {
    Inbox {
        generation: String,
        action: inbox::Action,
    },
    Review {
        generation: String,
        statements: Vec<String>,
    },
    Apply {
        generation: String,
        review: String,
        confirmed: bool,
        statements: Vec<String>,
    },
    Dismiss {
        generation: String,
        review: String,
    },
}

// Never retain invoice text, amounts or credential identifiers in the slot.
pub(in crate::orchestration) struct Review {
    id: String,
    epoch: u64,
    pub(super) issued: i64,
    fingerprint: [u8; 32],
    inbox: bool,
}

impl Review {
    fn check(&self, epoch: u64, now: i64) -> Result<()> {
        if self.epoch != epoch || !(self.issued..self.issued + REVIEW_MS).contains(&now) {
            return Err(stale());
        }
        Ok(())
    }
}

fn stale() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::PreviewStale,
        false,
        "orch.error.billingBatchChanged",
    )
}

fn matching_group(rows: &[Staged]) -> bool {
    let Some(first) = rows.first().map(|row| &row.bill) else {
        return false;
    };
    let mut turns = BTreeSet::new();
    let mut receipts = BTreeSet::new();
    rows.iter().all(|item| {
        let bill = &item.bill;
        bill.cycle_end_ms <= 8_640_000_000_000_000
            && bill.revision <= 9_007_199_254_740_991
            && first.identity.provider == bill.identity.provider
            && first.identity.issuer == bill.identity.issuer
            && first.identity.key_id == bill.identity.key_id
            && first.identity.account == bill.identity.account
            && first.currency == bill.currency
            && first.cycle_start_ms == bill.cycle_start_ms
            && first.cycle_end_ms == bill.cycle_end_ms
            && first.subscription.as_ref().map(|p| &p.plan_id)
                == bill.subscription.as_ref().map(|p| &p.plan_id)
            && receipts.insert(&bill.receipt_id)
            && turns.insert((&bill.dispatch_id, &bill.reservation_turn_id))
    })
}

#[derive(Default)]
struct Totals {
    source: u128,
    usd: u128,
    added: u128,
    reduced: u128,
    new: u128,
    held: usize,
    breaches: usize,
}

impl Totals {
    fn update(&mut self, row: &Staged) -> Result<()> {
        self.source = self
            .source
            .checked_add(super::amount(&row.bill.total_nano)?)
            .ok_or_else(invalid)?;
        self.usd = self.usd.checked_add(row.total).ok_or_else(invalid)?;
        if let Some(prior) = &row.prior {
            let old = super::amount(prior["budgetNano"].as_str().ok_or_else(invalid)?)?;
            self.added = self
                .added
                .checked_add(row.total.saturating_sub(old))
                .ok_or_else(invalid)?;
            self.reduced = self
                .reduced
                .checked_add(old.saturating_sub(row.total))
                .ok_or_else(invalid)?;
        } else {
            self.new = self.new.checked_add(row.total).ok_or_else(invalid)?;
        }
        Ok(())
    }
}

struct Projection {
    value: Value,
    fingerprint: [u8; 32],
}

fn install(
    store: &mut OrchestrationStore,
    statements: &[String],
    now: i64,
    minimum: usize,
) -> Result<Projection> {
    if !(minimum..=MAX_ROWS).contains(&statements.len())
        || statements
            .iter()
            .any(|s| s.is_empty() || s.len() > trust::MAX_ENVELOPE)
        || statements.iter().map(String::len).sum::<usize>() > MAX_INPUT
    {
        return Err(invalid());
    }
    let rows = statements
        .iter()
        .map(|raw| store.stage_statement(raw, now))
        .collect::<Result<Vec<_>>>()?;
    if !matching_group(&rows) {
        return Err(invalid());
    }
    let first = &rows[0].bill;
    let mut value = json!({
        "provider": first.identity.provider,
        "accountAlias": first.identity.account_alias(store.generation()),
        "currency": first.currency,
        "cycleStartMs": first.cycle_start_ms,
        "cycleEndMs": first.cycle_end_ms,
        "planId": first.subscription.as_ref().map(|p| &p.plan_id),
    });
    // Bind every charge first. Never raise a one-time threshold warning for
    // the transient total between two offsetting corrections.
    let dispatches = rows
        .iter()
        .map(|row| row.bill.dispatch_id.as_str())
        .collect::<BTreeSet<_>>();
    let affected = store.reconcile_dispatch_batch(dispatches, now)?;
    if affected.is_empty() {
        return Err(invalid());
    }
    let budgets = affected
        .iter()
        .map(|key| store.query_budget_status(key))
        .collect::<Result<Vec<_>>>()?;
    let mut items = Vec::new();
    let mut totals = Totals::default();
    for mut row in rows {
        totals.update(&row)?;
        let prior = row.prior.take();
        let replay = row.replay;
        let revision = row.bill.revision.to_string();
        let gross = row.bill.gross_nano.clone();
        let discount = row.bill.discount_nano.clone();
        let covered = row
            .bill
            .subscription
            .as_ref()
            .map(|plan| plan.covered_nano.clone());
        let (_, receipt, _, _) = store.release_statement(row, now)?;
        if receipt["held"] == true {
            totals.held += 1;
        }
        if receipt["ceiling"]["breached"] == true {
            totals.breaches += 1;
        }
        items.push(json!({
            "dispatchId":receipt["dispatchId"], "receiptId":receipt["receiptId"], "revision":revision,
            "grossNano":gross,"discountNano":discount,"coveredNano":covered,
            "totalNano":receipt["totalNano"], "budgetNano":receipt["budgetNano"],
            "held":receipt["held"],"ceiling":receipt["ceiling"],"prior":prior,"replay":replay,
        }));
    }
    value["items"] = json!(items);
    value["totals"] = json!({
        "totalNano":totals.source.to_string(), "budgetNano":totals.usd.to_string(),
        "newNano": totals.new.to_string(), "addedNano":totals.added.to_string(),
        "reducedNano":totals.reduced.to_string(), "held":totals.held, "breaches":totals.breaches,
    });
    // Include the exact ordered envelopes, authenticated result and every
    // affected budget. Scope keys and native IDs stay behind this boundary.
    let encoded = zeroize::Zeroizing::new(
        serde_json::to_vec(&(
            "taomni.billing.batch.v1",
            store.generation(),
            statements,
            &value,
            &budgets,
        ))
        .map_err(|_| invalid())?,
    );
    Ok(Projection {
        value,
        fingerprint: Sha256::digest(&*encoded).into(),
    })
}

fn preview(
    store: &mut OrchestrationStore,
    statements: &[String],
    now: i64,
    minimum: usize,
) -> Result<Projection> {
    store
        .conn
        .execute_batch("SAVEPOINT billing_preview")
        .map_err(|_| invalid())?;
    let result = install(store, statements, now, minimum);
    store
        .conn
        .execute_batch("ROLLBACK TO billing_preview; RELEASE billing_preview")
        .map_err(|_| invalid())?;
    result
}

fn take_review(service: &OrchestrationService, review: &str) -> Result<Review> {
    let mut pending = service.billing_review.lock().map_err(|_| stale())?;
    if pending.as_ref().is_none_or(|ticket| ticket.id != review) {
        return Err(stale());
    }
    pending.take().ok_or_else(stale)
}

pub(crate) fn execute(
    owner: &OrchestrationService,
    window: &str,
    epoch: u64,
    request: Request,
) -> Result<Value> {
    if window != "main" || !owner.is_primary_writer() {
        return Err(invalid());
    }
    if let Request::Inbox { generation, action } = &request {
        return inbox::execute(owner, epoch, generation, action);
    }
    let result = owner.commit_admitted(COMMAND, epoch, |store| {
        let generation = match &request {
            Request::Inbox {generation,..} | Request::Review {generation,..} | Request::Apply {generation,..} | Request::Dismiss {generation,..} => generation,
        };
        if generation != store.generation() {
            return Err(stale());
        }
        let now = now_ms();
        match request {
            Request::Inbox{..}=>Err(invalid()),
            Request::Review {generation, statements} => {
                // A second review supersedes the first, including when validation fails.
                owner.billing_review.lock().map_err(|_|stale())?.take();
                let projection = preview(store, &statements, now,2)?;
                let review = Uuid::new_v4().to_string();
                let issued = now_ms();
                *owner.billing_review.lock().map_err(|_|stale())? = Some(Review {
                    id:review.clone(),epoch,issued,fingerprint:projection.fingerprint,inbox:false,
                });
                Ok(json!({"status":"review","generation":generation,"review":review,
                    "expiresAtMs":issued+REVIEW_MS,"summary":projection.value}))
            }
            Request::Dismiss {generation,review} => {
                take_review(owner,&review)?.check(epoch,now)?;
                Ok(json!({"status":"dismissed","generation":generation,"review":review}))
            }
            Request::Apply {generation,review,confirmed,statements} => {
                let ticket = take_review(owner,&review)?;
                if !confirmed || ticket.inbox {
                    return Err(stale());
                }
                ticket.check(epoch,now)?;
                let projection = install(store,&statements,now,2)?;
                ticket.check(epoch,now_ms())?;
                if ticket.fingerprint != projection.fingerprint {
                    return Err(stale());
                }
                store.conn.execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                     VALUES(?1,'desktop:main','billing.batch.v1','confirmed','committed',?2)",
                    params![review,now],
                ).map_err(|_|invalid())?;
                Ok(json!({"status":"applied","generation":generation,"review":review,"summary":projection.value}))
            }
        }
    })?;
    let _release = owner.authority_guard(COMMAND, epoch)?;
    Ok(result)
}
