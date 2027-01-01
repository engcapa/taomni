//! Read-only, main-window projection. No envelope, credential identifiers,
//! native session or worker-supplied body is returned to the renderer.
use super::{Statement, authenticate, invalid};
use crate::orchestration::{
    contract::OrchestrationError, service::OrchestrationService, store::OrchestrationStore,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[path = "billing_extended.rs"]
mod extended;
#[cfg(test)]
pub(super) use extended::Extended;

pub(crate) const COMMAND: &str = "orchestration_billing_history";
const PAGE_SIZE: usize = 12;
// One explicit read can recheck up to four full pages under the store
// guard. Do not offer a partial "all statements" result above this bound.
const MAX_REVIEW_ROWS: usize = PAGE_SIZE * 4;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Cursor {
    watermark: String,
    offset: u32,
}

/// Requested explicitly so pre-existing history consumers retain their
/// exact page and row shape. Unknown versions are rejected by serde.
#[derive(Clone, Copy, Deserialize)]
pub(crate) enum Review {
    #[serde(rename = "settlementV1")]
    Settlement,
    #[serde(rename = "settlementWindowV1")]
    SettlementWindow,
    #[serde(rename = "settlementExtendedV1")]
    SettlementExtended,
}

#[derive(PartialEq, Eq)]
struct Fact {
    dispatch: String,
    turn: String,
    revision: i64,
    raw: String,
    received: i64,
}

fn project(
    store: &OrchestrationStore,
    fact: &Fact,
    review: Option<Review>,
) -> Result<Value, OrchestrationError> {
    let bill: Statement = authenticate(&fact.raw)?;
    let (_, net) = bill.validate(store, fact.received)?;
    if bill.profile_generation != store.generation()
        || bill.revision != fact.revision
        || bill.dispatch_id != fact.dispatch
        || bill.reservation_turn_id != fact.turn
        || !store.current_bill_matches(&fact.dispatch, &fact.turn, net, 0)?
    {
        return Err(invalid());
    }
    render(store, fact, &bill, net, review)
}

fn render(
    store: &OrchestrationStore,
    fact: &Fact,
    bill: &Statement,
    net: u128,
    review: Option<Review>,
) -> Result<Value, OrchestrationError> {
    // A verified invoice can still be held for missing exit evidence,
    // contradictory usage or an unsettled reservation in any scope.
    let settled:bool=store.conn.query_row(
        "SELECT COUNT(*)>0 AND COUNT(*)=SUM(CASE WHEN state='settled' AND settled_nano=?3 THEN 1 ELSE 0 END)
         FROM budget_reservations WHERE dispatch_id=?1 AND turn_id=?2",
        params![fact.dispatch,fact.turn,net.to_string()], |r|r.get(0)
    ).map_err(|_|invalid())?;
    let mut row = json!({
        "provider":bill.identity.provider, "accountAlias":bill.identity.account_alias(store.generation()),
        "receiptId":bill.receipt_id, "revision":bill.revision.to_string(),
        "cycleStartMs":bill.cycle_start_ms, "cycleEndMs":bill.cycle_end_ms, "meteredAtMs":bill.metered_at_ms,
        "currency":bill.currency,"grossNano":bill.gross_nano,"discountNano":bill.discount_nano,
        "ceiling":store.model_ceiling_history(&fact.dispatch,&fact.turn)?,
        "coveredNano":bill.subscription.as_ref().map(|v|&v.covered_nano),
        "planId":bill.subscription.as_ref().map(|v|&v.plan_id),
        "totalNano":bill.total_nano, "budgetNano":net.to_string(),"held":!settled,
    });
    if review.is_some() {
        row["settlement"] = bill.settlement_terms()?;
    }
    Ok(row)
}

fn position(
    store: &OrchestrationStore,
    cursor: Option<&Cursor>,
) -> Result<(String, u32), OrchestrationError> {
    // Statements are append-only. Reject pagination across an import so that
    // replacing an older revision cannot shift an unseen charge off a page.
    let watermark = store
        .conn
        .query_row(
            "SELECT COALESCE(MAX(rowid),0) FROM billing_turn_statements",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|_| invalid())?
        .to_string();
    let offset = match cursor {
        None => 0,
        Some(c) if c.watermark == watermark && c.offset > 0 && c.offset % PAGE_SIZE as u32 == 0 => {
            c.offset
        }
        _ => return Err(invalid()),
    };
    Ok((watermark, offset))
}

fn select_facts(
    store: &OrchestrationStore,
    start: u32,
    limit: usize,
) -> Result<Vec<Fact>, OrchestrationError> {
    let mut query = store
        .conn
        .prepare(
            "SELECT b.dispatch_id,b.reservation_turn_id,b.revision,
          CASE WHEN length(CAST(b.envelope AS BLOB))<=?4 THEN b.envelope ELSE '' END,b.received_at_ms
         FROM billing_turn_statements b JOIN billing_identities i ON i.dispatch_id=b.dispatch_id
         WHERE i.profile_generation=?1 AND NOT EXISTS (
            SELECT 1 FROM billing_turn_statements newer WHERE newer.dispatch_id=b.dispatch_id
             AND newer.reservation_turn_id=b.reservation_turn_id AND newer.revision>b.revision)
         ORDER BY b.rowid DESC LIMIT ?2 OFFSET ?3",
        )
        .map_err(|_| invalid())?;
    let facts = query
        .query_map(
            params![
                store.generation(),
                limit as i64 + 1,
                start,
                super::trust::MAX_ENVELOPE as i64
            ],
            |r| {
                Ok(Fact {
                    dispatch: r.get(0)?,
                    turn: r.get(1)?,
                    revision: r.get(2)?,
                    raw: r.get(3)?,
                    received: r.get(4)?,
                })
            },
        )
        .map_err(|_| invalid())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| invalid())?;
    Ok(facts)
}

fn page(
    store: &OrchestrationStore,
    cursor: Option<Cursor>,
    review: Option<Review>,
) -> Result<Value, OrchestrationError> {
    let (watermark, offset) = position(store, cursor.as_ref())?;
    let whole = matches!(review, Some(Review::SettlementWindow));
    let (start, limit) = if whole {
        // Only a cursor into the final page is eligible. The extra row
        // below detects any other page even if the watermark has gaps.
        if offset == 0 || offset as usize >= MAX_REVIEW_ROWS {
            return Err(invalid());
        }
        (0, offset as usize + PAGE_SIZE)
    } else {
        (offset, PAGE_SIZE)
    };
    let facts = select_facts(store, start, limit)?;
    if whole {
        if facts.len() <= offset as usize || facts.len() > limit {
            return Err(invalid());
        }
        // Any unverified record invalidates the whole read. Only the
        // ordinary single-page projection can report unavailable rows.
        let items = facts
            .iter()
            .map(|fact| project(store, fact, review))
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(json!({
            "review":"settlementWindowV1", "generation":store.generation(),
            "end":cursor, "items":items
        }));
    }
    let next = if facts.len() > PAGE_SIZE {
        Some(Cursor {
            watermark,
            offset: offset.checked_add(PAGE_SIZE as u32).ok_or_else(invalid)?,
        })
    } else {
        None
    };
    let mut items = Vec::new();
    let mut unavailable = 0;
    for fact in facts.iter().take(PAGE_SIZE) {
        match project(store, fact, review) {
            Ok(value) => items.push(value),
            Err(_) => unavailable += 1,
        }
    }
    let mut result = json!({"generation":store.generation(),"items":items,"unavailable":unavailable,"next":next});
    if let Some(Review::Settlement) = review {
        result["review"] = json!("settlementV1");
    }
    Ok(result)
}

pub(crate) fn read(
    service: &OrchestrationService,
    window: &str,
    epoch: u64,
    generation: &str,
    cursor: Option<Cursor>,
    review: Option<Review>,
) -> Result<Value, OrchestrationError> {
    if window != "main" || generation != service.generation() || !service.is_primary_writer() {
        return Err(invalid());
    }
    if matches!(review, Some(Review::SettlementExtended)) {
        return extended::Extended::prepare(
            service,
            epoch,
            generation,
            cursor.ok_or_else(invalid)?,
        )?
        .publish();
    }
    let store = service.store_guard()?;
    if generation != store.generation() || service.is_vault_locked() {
        return Err(invalid());
    }
    // Settled/held status can change without a new statement row. Read
    // all reservations and revisions from one SQLite snapshot, then check
    // the original authority again before publishing the projection.
    let value = if matches!(review, Some(Review::SettlementWindow)) {
        let snapshot = store.conn.unchecked_transaction().map_err(|_| invalid())?;
        let result = page(&store, cursor, review)?;
        snapshot.commit().map_err(|_| invalid())?;
        result
    } else {
        page(&store, cursor, review)?
    };
    drop(store);
    let _guard = service.authority_guard(COMMAND, epoch)?;
    Ok(value)
}

// A native account inspection verifies the invoice signature outside the
// store guard, then rechecks the accepted charge and session at publication.
#[cfg(target_os = "linux")]
pub(in crate::orchestration) struct AccountInvoice(Statement);

#[cfg(target_os = "linux")]
impl AccountInvoice {
    pub(in crate::orchestration) fn verify(raw: &str) -> Result<Self, OrchestrationError> {
        authenticate(raw).map(Self)
    }

    pub(in crate::orchestration) fn issued(&self) -> i64 {
        self.0.issued_at_ms
    }

    pub(in crate::orchestration) fn project(
        &self,
        store: &OrchestrationStore,
        identity: &super::Identity,
        dispatch: &str,
        turn: &str,
        revision: i64,
        received: i64,
        now: i64,
    ) -> Result<Value, OrchestrationError> {
        let bill = &self.0;
        if &bill.identity != identity
            || bill.profile_generation != store.generation()
            || bill.dispatch_id != dispatch
            || bill.reservation_turn_id != turn
            || bill.revision != revision
            || bill.issued_at_ms > now
        {
            return Err(invalid());
        }
        let (_, net) = bill.validate(store, received)?;
        if !super::entitlement::accepted_charge(store, bill, net)? {
            return Err(invalid());
        }
        Ok(json!({
            "revision":revision.to_string(),"meteredAtMs":bill.metered_at_ms,
            "currency":bill.currency,"totalNano":bill.total_nano,"budgetNano":net.to_string()
        }))
    }
}
