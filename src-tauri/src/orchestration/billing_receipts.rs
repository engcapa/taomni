//! Import an independently signed full-turn statement. A single
//! request, a cached estimate or a credential proof cannot settle a fence.
use super::{
    billing_identity::{self as trust, Identity, Signed, authenticate, invalid, token},
    budget_reconcile::VerifiedFencedTurnCost,
    contract::{AuthenticatedPrincipal, OrchestrationError},
    scheduler::store_err,
    store::OrchestrationStore,
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

#[path = "billing_batch.rs"]
pub(crate) mod batch;

#[path = "billing_currency.rs"]
mod currency;

#[path = "entitlement/mod.rs"]
pub(crate) mod entitlement;

#[path = "billing_history.rs"]
pub(crate) mod history;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Statement {
    identity: Identity,
    profile_generation: String,
    dispatch_id: String,
    reservation_turn_id: String,
    native_session: String,
    native_turn: String,
    receipt_id: String,
    revision: i64,
    cycle_start_ms: i64,
    cycle_end_ms: i64,
    metered_at_ms: i64,
    issued_at_ms: i64,
    currency: String,
    usd_settlement: Option<currency::UsdSettlement>,
    subscription: Option<currency::Subscription>,
    gross_nano: String,
    discount_nano: String,
    total_nano: String,
}

impl Signed for Statement {
    const DOMAIN: &'static [u8] = trust::INVOICE_DOMAIN;
    fn identity(&self) -> &Identity {
        &self.identity
    }
}

fn amount(raw: &str) -> Result<u128, OrchestrationError> {
    let n = raw.parse::<u128>().map_err(|_| invalid())?;
    if n.to_string() != raw {
        return Err(invalid());
    }
    Ok(n)
}

impl Statement {
    fn validate(
        &self,
        store: &OrchestrationStore,
        received: i64,
    ) -> Result<(u128, u128), OrchestrationError> {
        let (gross, total) = self.usd_amounts()?;
        if self.revision < 1
            || self.cycle_start_ms < 0
            || !(self.cycle_start_ms..self.cycle_end_ms).contains(&self.metered_at_ms)
            || self.issued_at_ms < self.metered_at_ms
            || self.issued_at_ms > received
            || !token(&self.receipt_id)
            || !token(&self.dispatch_id)
            || !token(&self.reservation_turn_id)
            || [&self.native_session, &self.native_turn]
                .into_iter()
                .any(|s| s.trim().is_empty() || s.len() > 1024)
        {
            return Err(invalid());
        }
        let encoded = serde_json::to_string(&self.identity).map_err(|_| invalid())?;
        let bound:bool=store.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM billing_identities b JOIN sessions s ON s.dispatch_id=b.dispatch_id
             WHERE b.dispatch_id=?1 AND b.profile_generation=?2 AND b.native_session_ref=?3
             AND b.identity_json=?4 AND s.provider=?5 AND s.native_session_ref=b.native_session_ref
             AND b.verified_at_ms<=?6)",
            params![self.dispatch_id,self.profile_generation,self.native_session,encoded,self.identity.provider,self.issued_at_ms],
            |r|r.get(0)
        ).map_err(|e|store_err("verify billed session",e))?;
        if !bound {
            return Err(invalid());
        }
        Ok((gross, total))
    }

    fn proof(&self, total: u128) -> VerifiedFencedTurnCost<'_> {
        VerifiedFencedTurnCost {
            dispatch: &self.dispatch_id,
            reservation_turn: &self.reservation_turn_id,
            provider: &self.identity.provider,
            native_session: &self.native_session,
            native_turn: &self.native_turn,
            receipt_id: &self.receipt_id,
            revision: self.revision,
            amount_nano: total,
        }
    }
}

struct Staged {
    bill: Statement,
    total: u128,
    prior: Option<Value>,
    replay: bool,
}

impl OrchestrationStore {
    pub(super) fn import_statement(
        &mut self,
        principal: &AuthenticatedPrincipal,
        params: &Value,
        vault_locked: bool,
        now: i64,
    ) -> Result<(u64, Value, Option<&'static str>, String), OrchestrationError> {
        if vault_locked
            || !super::domain_auth::is_desktop_human(principal)
            || principal.channel != "desktop:main"
            || principal.audience != "taomni.orchestration.desktop"
            || params.as_object().is_none_or(|o| o.len() != 1)
        {
            return Err(invalid());
        }
        if self.conn.is_autocommit() {
            return self.atomic(|s| s.import_statement(principal, params, vault_locked, now));
        }
        let raw = params
            .get("statement")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let now = self.authorization_now(now);
        let staged = self.stage_statement(raw, now)?;
        self.reconcile_dispatch_budgets_from_ledger(&staged.bill.dispatch_id, now)?;
        self.release_statement(staged, now)
    }

    fn stage_statement(&mut self, raw: &str, now: i64) -> Result<Staged, OrchestrationError> {
        if self.conn.is_autocommit() {
            return Err(invalid());
        }
        let bill: Statement = authenticate(raw)?;
        let (_, total) = bill.validate(self, now)?;
        if self.generation() != bill.profile_generation {
            return Err(invalid());
        }
        let previous: Option<(i64, String, i64)> = self
            .conn
            .query_row(
                "SELECT revision,envelope,received_at_ms FROM billing_turn_statements
             WHERE dispatch_id=?1 AND reservation_turn_id=?2 ORDER BY revision DESC LIMIT 1",
                params![bill.dispatch_id, bill.reservation_turn_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| store_err("lookup bill revision", e))?;
        let mut previous_amount = None;
        if let Some((revision, prior, received)) = &previous {
            let old: Statement = authenticate(prior)?;
            let (_, prior_budget) = old.validate(self, *received)?;
            if old.revision != *revision
                || old.profile_generation != bill.profile_generation
                || old.dispatch_id != bill.dispatch_id
                || old.reservation_turn_id != bill.reservation_turn_id
                || old.native_turn != bill.native_turn
                || old.native_session != bill.native_session
                || old.receipt_id != bill.receipt_id
                || old.identity != bill.identity
                || bill.revision < *revision
                || (bill.revision == *revision && prior != raw)
                || !bill.same_terms(&old)
                || bill.cycle_start_ms != old.cycle_start_ms
                || bill.cycle_end_ms != old.cycle_end_ms
                || bill.metered_at_ms != old.metered_at_ms
                || bill.issued_at_ms < old.issued_at_ms
            {
                return Err(invalid());
            }
            previous_amount = Some(
                json!({"revision":revision.to_string(), "totalNano":old.total_nano,
                "budgetNano":prior_budget.to_string(),"grossNano":old.gross_nano,"discountNano":old.discount_nano,
                "coveredNano":old.subscription.as_ref().map(|v|&v.covered_nano)}),
            );
        }
        let replay = previous.is_some_and(|(rev, _, _)| rev == bill.revision);
        if !replay {
            self.conn.execute(
                "INSERT INTO billing_turn_statements(dispatch_id,reservation_turn_id,revision,envelope,received_at_ms)
                 VALUES(?1,?2,?3,?4,?5)",params![bill.dispatch_id,bill.reservation_turn_id,bill.revision,raw,now]
            ).map_err(|e|store_err("store bill revision",e))?;
        }
        self.bind_verified_fenced_turn_cost(&bill.proof(total), now)?;
        self.reconcile_model_ceiling(
            &bill.dispatch_id,
            &bill.reservation_turn_id,
            bill.revision,
            total,
            now,
        )?;
        Ok(Staged {
            bill,
            total,
            prior: previous_amount,
            replay,
        })
    }

    fn release_statement(
        &self,
        staged: Staged,
        now: i64,
    ) -> Result<(u64, Value, Option<&'static str>, String), OrchestrationError> {
        let Staged {
            bill,
            total,
            replay,
            ..
        } = staged;
        let held:bool=self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM budget_reservations WHERE dispatch_id=?1 AND turn_id=?2 AND state!='settled')",
            params![bill.dispatch_id,bill.reservation_turn_id],|r|r.get(0)
        ).map_err(|e|store_err("check remaining hold",e))?;
        let result = json!({"ceiling":self.model_ceiling_history(&bill.dispatch_id,&bill.reservation_turn_id)?,
            "receiptId":bill.receipt_id,"revision":bill.revision,
            "currency":bill.currency,"totalNano":bill.total_nano,"budgetNano":total.to_string(),"held":held,"dispatchId":bill.dispatch_id});
        let seq = if replay {
            self.watermark_seq().map_err(|_| invalid())?
        } else {
            self.append_event(
                None,
                &bill.dispatch_id,
                1,
                "usage.bill_verified",
                &result,
                now,
            )
            .map_err(|_| invalid())?
        };
        Ok((seq, result, None, bill.dispatch_id))
    }

    pub(super) fn has_statement(
        &self,
        dispatch: &str,
        turn: &str,
    ) -> Result<bool, OrchestrationError> {
        self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM billing_turn_statements WHERE dispatch_id=?1 AND reservation_turn_id=?2)",
            params![dispatch,turn],|r|r.get(0)
        ).map_err(|e|store_err("find final statement",e))
    }

    // Re-verify the immutable envelope against the active build's revocations
    // when reconstructing holds. Invalid evidence must never fall back to a
    // cheaper estimate or release a previously observed floor.
    pub(super) fn current_bill_matches(
        &self,
        dispatch: &str,
        turn: &str,
        total: u128,
        reported: u128,
    ) -> Result<bool, OrchestrationError> {
        let row:Option<(String,i64,i64,String,String,String,String)>=self.conn.query_row(
            "SELECT b.envelope,b.received_at_ms,f.revision,f.receipt_id,f.provider_instance,f.native_session_ref,f.native_turn_id
             FROM billing_turn_statements b JOIN fenced_turn_final_costs f
             ON f.dispatch_id=b.dispatch_id AND f.reservation_turn_id=b.reservation_turn_id
             WHERE b.dispatch_id=?1 AND b.reservation_turn_id=?2 AND f.amount_nano=?3
             ORDER BY b.revision DESC LIMIT 1",
            params![dispatch,turn,total.to_string()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))
        ).optional().map_err(|e|store_err("read signed final statement",e))?;
        let Some((raw, at, revision, receipt, provider, session, native)) = row else {
            // Existing internal v17 receipts predate signed connector imports.
            // A dispatch bound to a billing identity always requires its envelope.
            let legacy: bool = self
                .conn
                .query_row(
                    "SELECT NOT EXISTS(SELECT 1 FROM billing_identities WHERE dispatch_id=?1)",
                    [dispatch],
                    |r| r.get(0),
                )
                .map_err(|e| store_err("verify legacy receipt", e))?;
            return Ok(legacy && total >= reported);
        };
        let Ok(bill) = authenticate::<Statement>(&raw) else {
            return Ok(false);
        };
        let Ok((gross, net)) = bill.validate(self, at) else {
            return Ok(false);
        };
        Ok(net == total
            && reported <= gross
            && bill.dispatch_id == dispatch
            && bill.reservation_turn_id == turn
            && bill.revision == revision
            && bill.receipt_id == receipt
            && bill.identity.provider == provider
            && bill.native_session == session
            && bill.native_turn == native)
    }
}

#[cfg(test)]
#[path = "billing_tests.rs"]
mod tests;
