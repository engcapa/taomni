//! Compare one immutable gateway response with at most one attributed
//! request record. A signed reference is independent of all debits.
use super::{Key, OrchestrationStore, Result, Value, hash, invalid, json, params, rows};
use crate::orchestration::{
    pricing_authority, pricing_table::PricingSnapshot, usage::ResponseCounts, usage_codex,
};
use std::{cell::OnceCell, collections::BTreeMap};

pub(super) struct Observed {
    pub reference: String,
    pub input: Option<u32>,
    pub output: Option<u32>,
    pub cached: Option<u32>,
    pub writes: Option<u32>,
    pub reasoning: Option<u32>,
    pub tier: Option<u32>,
    pub lifetimes: Option<(u32, u32)>,
    pub model: String,
    pub sent: i64,
    pub received: i64,
}

#[derive(Default)]
pub(super) struct Quote {
    pub amounts: BTreeMap<String, u128>,
    pub observed_through: i64,
}

#[derive(Default)]
struct Summary {
    agree: u32,
    different: u32,
    partial: u32,
    services: [u32; 7],
    snapshot: OnceCell<Option<PricingSnapshot>>,
    quote: Quote,
    nano: u128,
}

impl Summary {
    fn compare(
        &mut self,
        store: &OrchestrationStore,
        measured: &Observed,
        logged: &rusqlite::Row<'_>,
    ) -> Result<()> {
        // A Codex log stores ordinary input separately, with the aggregate
        // write count in the first legacy column. Gateway input includes
        // reads and writes. Reasoning is a subset of output on both sides.
        let field = |i: usize| {
            let n = logged.get::<_, i64>(i).map_err(|_| invalid())?;
            u64::try_from(n).map_err(|_| invalid())
        };
        let (ordinary, cached, writes) = (field(1)?, field(2)?, field(3)?);
        let (output, reasoning) = (field(4)?, field(5)?);
        let input = ordinary
            .checked_add(cached)
            .and_then(|n| n.checked_add(writes))
            .ok_or_else(invalid)?;
        if reasoning > output
            || input
                .checked_add(output)
                .is_none_or(|n| n > i64::MAX as u64)
        {
            return Err(invalid());
        }
        let mut partial = false;
        for (gateway, log) in [
            (measured.input, input),
            (measured.output, output),
            (measured.cached, cached),
            (measured.writes, writes),
            (measured.reasoning, reasoning),
        ] {
            match gateway {
                Some(value) if u64::from(value) != log => {
                    self.different += 1;
                    return Ok(());
                }
                Some(_) => {}
                None => partial = true,
            }
        }
        if partial {
            self.partial += 1;
        } else {
            self.agree += 1;
            if let Some(code) = measured.tier {
                let index = code.checked_sub(1).ok_or_else(invalid)? as usize;
                *self.services.get_mut(index).ok_or_else(invalid)? += 1;
                let counts = ResponseCounts {
                    tier: code,
                    ordinary,
                    cached,
                    writes,
                    output,
                    lifetimes: measured.lifetimes,
                };
                if let Some(nano) = measured.reference_cost(store, logged, counts, &self.snapshot) {
                    self.nano = self.nano.checked_add(nano).ok_or_else(invalid)?;
                    let key = logged.get::<_, String>(10).map_err(|_| invalid())?;
                    if self.quote.amounts.insert(key, nano).is_some() {
                        return Err(invalid());
                    }
                    self.quote.observed_through = self
                        .quote
                        .observed_through
                        .max(logged.get::<_, i64>(9).map_err(|_| invalid())?)
                        .max(measured.received);
                }
            }
        }
        Ok(())
    }
}

impl Observed {
    // No matching by prefix, case folding, current/latest price or stored
    // estimate. All three times must lie in this exact signed window.
    fn reference_cost(
        &self,
        store: &OrchestrationStore,
        log: &rusqlite::Row<'_>,
        counts: ResponseCounts,
        current: &OnceCell<Option<PricingSnapshot>>,
    ) -> Option<u128> {
        let model: String = log.get(6).ok()?;
        let version: String = log.get(7).ok()?;
        let window: i64 = log.get(8).ok()?;
        let observed: i64 = log.get(9).ok()?;
        if model != self.model
            || !pricing_authority::signed(&version)
            || window <= 0
            || self.sent < 0
            || self.received < self.sent
            || observed < self.sent
        {
            return None;
        }
        // Verify at most one bounded signed catalog per turn. Do not mix
        // two original windows into a single estimate, even for equal prices.
        let snapshot = current
            .get_or_init(|| store.pricing_snapshot_for_observation(&version, Some(window)))
            .as_ref()?;
        if snapshot.version != version
            || snapshot.window_id != Some(window)
            || !snapshot.valid_at(self.sent)
            || !snapshot.valid_at(self.received)
        {
            return None;
        }
        let rate = snapshot.reference_rate_at(&model, observed)?;
        if rate.model_id != model {
            return None;
        }
        rate.response_nano(counts)
    }
}

pub(super) fn services(tiers: [u32; 7]) -> Value {
    json!({
        "default":tiers[0], "flex":tiers[1], "scale":tiers[2],
        "priority":tiers[3], "fast":tiers[4], "ultrafast":tiers[5], "auto":tiers[6],
    })
}

pub(super) fn project(
    store: &OrchestrationStore,
    key: &Key,
    observations: &[Observed],
    view: &mut Value,
) -> Result<Option<Quote>> {
    // Refuse a repeated ID even if just one of its copies would pass the
    // turn check. The same response on a different dispatch is not evidence.
    let sql = format!(
        "{}, unique_ids AS (
           SELECT r.rid,min(r.record_key) AS record_key FROM records r
           WHERE r.rid IS NOT NULL GROUP BY r.rid HAVING count(*)=1)
         SELECT u.request_id,u.input_tokens,u.cache_read_tokens,u.cache_write_5m_tokens,
             u.output_tokens,u.reasoning_tokens,u.model,u.pricing_version,u.pricing_window_id,
             u.observed_at_ms,u.record_key
         FROM unique_ids i JOIN resolved matching ON matching.record_key=i.record_key
         JOIN usage_records u ON u.record_key=matching.record_key
         WHERE matching.turn=?2 AND u.dispatch_id=?1 AND u.provider_instance='codex'
           AND u.source_kind='codex_jsonl' AND u.usage_quality='confirmed' AND u.category='primary'
           AND u.cache_write_basis='total' AND u.cache_write_1h_tokens=0
           AND length(CAST(u.request_id AS BLOB)) BETWEEN 1 AND 256",
        rows::usage_links()
    );
    let mut stmt = store.conn.prepare_cached(&sql).map_err(|_| invalid())?;
    let mut candidates = stmt
        .query(params![key.dispatch, key.turn])
        .map_err(|_| invalid())?;
    let mut summary = Summary::default();
    while let Some(log) = candidates.next().map_err(|_| invalid())? {
        let id = Value::String(log.get(0).map_err(|_| invalid())?);
        let Some(id) = usage_codex::id(&id) else {
            continue;
        };
        let reference = hash(&json!(["taomni.model.usage.v1", "codex", id]));
        if let Some(found) = observations
            .iter()
            .find(|entry| entry.reference == reference)
        {
            summary.compare(store, found, log)?;
        }
    }
    let matched = summary.agree + summary.different + summary.partial;
    if matched > observations.len() as u32 {
        return Err(invalid());
    }
    if matched > 0 {
        let mut counts = json!({
            "agree":summary.agree, "different":summary.different, "partial":summary.partial,
        });
        if summary.services != [0; 7] {
            counts["service"] = services(summary.services);
        }
        // Never present a sum over a partial or disputed turn.
        let complete = summary.quote.amounts.len() == observations.len();
        if complete {
            counts["referenceNanoUsd"] = json!(summary.nano.to_string());
        }
        view["responsesComparison"] = counts;
        return Ok(complete.then_some(summary.quote));
    }
    Ok(None)
}

/// Bind pagination to the records that determine attribution. The same
/// updated_at_ms can accompany two different corrections. Keep only a
/// streaming digest, never the log or the raw request IDs in the cursor.
pub(super) fn checkpoint(
    store: &OrchestrationStore,
    dispatch: &str,
    digest: &mut super::Sha256,
    service: &super::OrchestrationService,
    epoch: u64,
) -> Result<()> {
    use sha2::Digest;
    digest.update(b"taomni.account.responses-pricing.v1\0");
    digest.update(pricing_authority::authority_version());
    // The signed source and each price window are immutable. The model
    // effect can change independently of the recorded gateway counters.
    let mut effects = store
        .conn
        .prepare_cached(
            "SELECT json_array(m.seq,e.target_ref,e.created_at,e.updated_at,e.state,e.kind,
            e.task_id,e.dispatch_id)
         FROM model_response_usage m LEFT JOIN effects e ON e.operation_id=m.operation_id
         WHERE m.dispatch_id=?1 AND m.provider='codex' ORDER BY m.seq",
        )
        .map_err(|_| invalid())?;
    let mut rows = effects.query([dispatch]).map_err(|_| invalid())?;
    while let Some(row) = rows.next().map_err(|_| invalid())? {
        let effect: String = row.get(0).map_err(|_| invalid())?;
        digest.update(effect.as_bytes());
    }
    let sql = format!(
        "{} SELECT json_array(u.record_key,u.dispatch_id,u.source_kind,u.provider_instance,
          u.account_scope,u.session_id,u.turn_id,u.request_id,u.category,u.usage_quality,
          u.input_tokens,u.output_tokens,u.cache_read_tokens,u.cache_write_5m_tokens,
          u.cache_write_1h_tokens,u.cache_write_basis,u.reasoning_tokens,matching.turn,
          u.model,u.pricing_version,u.pricing_window_id,u.observed_at_ms)
         FROM resolved matching JOIN usage_records u ON u.record_key=matching.record_key
         WHERE u.dispatch_id=?1 ORDER BY u.record_key",
        rows::usage_links()
    );
    let mut stmt = store.conn.prepare_cached(&sql).map_err(|_| invalid())?;
    let mut input = stmt.query([dispatch]).map_err(|_| invalid())?;
    let mut count = 0usize;
    while let Some(row) = input.next().map_err(|_| invalid())? {
        if count % 128 == 0 && (service.vault_epoch() != epoch || service.is_vault_locked()) {
            return Err(super::changed());
        }
        let record: String = row.get(0).map_err(|_| invalid())?;
        digest.update(b"taomni.account.usage.v1\0");
        digest.update(record.as_bytes());
        count += 1;
    }
    Ok(())
}
