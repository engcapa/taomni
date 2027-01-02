//! Compare one immutable gateway response with at most one attributed
//! request record. A signed reference is independent of all debits.
use super::{Key, OrchestrationStore, Result, Value, hash, invalid, json, params, rows};
use crate::orchestration::{pricing_authority, usage::ResponseCounts, usage_codex};
use std::collections::BTreeMap;

#[path = "response_windows.rs"]
mod windows;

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
    pub pinned: Option<i64>,
}

#[derive(Default)]
pub(super) struct Quote {
    pub amounts: BTreeMap<String, u128>,
    pub observed_through: i64,
    nano: u128,
    parts: Vec<windows::Part>,
}

#[derive(Default)]
struct Summary {
    agree: u32,
    different: u32,
    partial: u32,
    services: [u32; 7],
    windows: windows::Windows,
}

impl Summary {
    fn compare(&mut self, measured: &Observed, logged: &rusqlite::Row<'_>) -> Result<()> {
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
                self.windows.record(measured, logged, counts);
            }
        }
        Ok(())
    }
}

pub(super) fn services(tiers: [u32; 7]) -> Value {
    json!({
        "default":tiers[0], "flex":tiers[1], "scale":tiers[2],
        "priority":tiers[3], "fast":tiers[4], "ultrafast":tiers[5], "auto":tiers[6],
    })
}

// Start with the approved requests. A second send can already be durable
// before it has a meter. Both the preview and its page cursor must see it.
pub(super) const INCOMPLETE_REQUESTS: &str = "SELECT e.dispatch_id FROM effects e
    LEFT JOIN model_response_usage m ON m.operation_id=e.operation_id
    LEFT JOIN dispatches d ON d.id=e.dispatch_id
    WHERE e.kind='model.request'
      AND (d.id IS NULL OR d.task_id<>e.task_id OR e.state<>'confirmed'
        OR m.operation_id IS NULL OR m.provider<>'codex'
        OR m.dispatch_id<>e.dispatch_id OR m.profile_generation<>:generation
        OR m.epoch NOT BETWEEN 1 AND d.epoch
        OR e.created_at NOT BETWEEN d.created_at AND e.updated_at
        OR e.updated_at>:now)";

pub(super) fn pending(
    store: &OrchestrationStore,
    key: &Key,
    observations: &[Observed],
    now: i64,
) -> Option<Value> {
    windows::Windows::estimate(store, &key.dispatch, observations, now)
}

fn reference(request: String) -> Option<String> {
    let value = Value::String(request);
    let id = usage_codex::id(&value)?;
    Some(hash(&json!(["taomni.model.usage.v1", "codex", id])))
}

// A matching response can be awaiting assignment or still attached to a
// different dispatch. It can prevent a logless preview, never authorize a
// debit or establish a new owner. Stream only this session's candidates.
fn detached(
    store: &OrchestrationStore,
    dispatch: &str,
    mut inspect: impl FnMut(usize, &str, &rusqlite::Row<'_>) -> Result<bool>,
) -> Result<bool> {
    // Bound turns already require exactly one original session. A scalar
    // lookup preserves this rule and lets the session index supply a stable
    // order without sorting an entire transcript before the first check.
    let mut stmt = store
        .conn
        .prepare_cached(
            "SELECT u.request_id,u.record_key,u.dispatch_id,u.turn_id
         FROM usage_records u
         WHERE u.provider_instance='codex' AND u.dispatch_id IS NOT ?1
           AND (u.session_id,u.account_scope)=(
             SELECT min(s.native_session_ref),min(s.profile_ref) FROM sessions s
             WHERE s.provider='codex' AND s.dispatch_id=?1 HAVING count(*)=1)
           AND u.source_kind='codex_jsonl' AND u.category='primary'
           AND length(CAST(u.request_id AS BLOB)) BETWEEN 1 AND 256
         ORDER BY u.dispatch_id,u.rowid",
        )
        .map_err(|_| invalid())?;
    let mut candidates = stmt.query([dispatch]).map_err(|_| invalid())?;
    let mut count = 0;
    while let Some(row) = candidates.next().map_err(|_| invalid())? {
        let raw: String = row.get(0).map_err(|_| invalid())?;
        if let Some(id) = reference(raw) {
            if inspect(count, &id, row)? {
                return Ok(true);
            }
            count += 1;
        }
    }
    Ok(false)
}

// Keep comparing the counters, but do not use a tentative live model
// to quote a response. A confirmed model must also change the page digest.
const PRICE_MODEL: &str = "CASE WHEN u.price_quality='missing_model' THEN NULL ELSE u.model END";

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
             u.output_tokens,u.reasoning_tokens,
             {PRICE_MODEL},u.pricing_version,u.pricing_window_id,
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
        let raw: String = log.get(0).map_err(|_| invalid())?;
        let Some(reference) = reference(raw) else {
            continue;
        };
        if let Some(found) = observations
            .iter()
            .find(|entry| entry.reference == reference)
        {
            summary.compare(found, log)?;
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
        let quote = summary.windows.finish(store, observations.len());
        if let Some(prices) = &quote {
            prices.project(&mut counts);
        }
        view["responsesComparison"] = counts;
        return Ok(quote);
    }
    Ok(None)
}

/// Bind pagination to the records that determine attribution. The same
/// updated_at_ms can accompany two different corrections. Keep only a
/// streaming digest, never the log or the raw request IDs in the cursor.
pub(super) fn checkpoint(
    store: &OrchestrationStore,
    dispatch: &str,
    has_logs: bool,
    digest: &mut super::Sha256,
    service: &super::OrchestrationService,
    epoch: u64,
) -> Result<()> {
    use sha2::Digest;
    digest.update(b"taomni.account.responses-pricing.v4\0");
    digest.update(pricing_authority::authority_version());
    // The signed source and each price window are immutable. The model
    // effect can change independently of the recorded gateway counters.
    let mut effects = store
        .conn
        .prepare_cached(
            "SELECT json_array(m.seq,e.target_ref,e.created_at,e.updated_at,e.state,e.kind,
            e.task_id,e.dispatch_id,m.codex_pricing_window_id)
         FROM model_response_usage m LEFT JOIN effects e ON e.operation_id=m.operation_id
         WHERE m.dispatch_id=?1 AND m.provider='codex' ORDER BY m.seq",
        )
        .map_err(|_| invalid())?;
    let mut rows = effects.query([dispatch]).map_err(|_| invalid())?;
    while let Some(row) = rows.next().map_err(|_| invalid())? {
        let effect: String = row.get(0).map_err(|_| invalid())?;
        digest.update(effect.as_bytes());
    }
    if !has_logs {
        // This dispatch may have many turns. Use the unique response index
        // instead of keeping all its response IDs in memory. A change to an
        // unrelated request in the same session does not invalidate a page.
        let mut lookup = store
            .conn
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM model_response_usage
               WHERE response_ref=?1 AND dispatch_id=?2 AND provider='codex')",
            )
            .map_err(|_| invalid())?;
        detached(store, dispatch, |count, id, row| {
            if count % 128 == 0 && (service.vault_epoch() != epoch || service.is_vault_locked()) {
                return Err(super::changed());
            }
            let found: bool = lookup
                .query_row(params![id, dispatch], |r| r.get(0))
                .map_err(|_| invalid())?;
            if found {
                let key: String = row.get(1).map_err(|_| invalid())?;
                let owner: Option<String> = row.get(2).map_err(|_| invalid())?;
                let turn: Option<String> = row.get(3).map_err(|_| invalid())?;
                digest.update(b"taomni.account.unassigned-response.v1\0");
                digest.update(json!([id, key, owner, turn]).to_string().as_bytes());
            }
            Ok(false)
        })?;
        return Ok(());
    }
    let sql = format!(
        "{} SELECT json_array(u.record_key,u.dispatch_id,u.source_kind,u.provider_instance,
          u.account_scope,u.session_id,u.turn_id,u.request_id,u.category,u.usage_quality,
          u.input_tokens,u.output_tokens,u.cache_read_tokens,u.cache_write_5m_tokens,
          u.cache_write_1h_tokens,u.cache_write_basis,u.reasoning_tokens,matching.turn,
          {PRICE_MODEL},u.pricing_version,u.pricing_window_id,u.observed_at_ms)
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

#[cfg(test)]
#[path = "response_model_tests.rs"]
mod model_tests;
