//! A confirmed Codex log can first arrive after a refresh. Recover only
//! the window pinned by the completed gateway operation. Neither a late
//! timestamp nor the model in the transcript selects a historical rate.
use super::{Basis, CanonicalUsageInput, Measurement, OrchestrationStore, PricingSnapshot};
use crate::orchestration::{pricing_authority, usage::ResponseCounts, usage_codex};
use rusqlite::named_params;
use serde_json::json;
use sha2::{Digest, Sha256};

struct Pin {
    version: String,
    sent: i64,
    tier: u32,
    short: Option<u32>,
    long: Option<u32>,
    issuer: String,
    sequence: i64,
    next_issuer: String,
    next_sequence: i64,
}

pub(super) fn original(
    store: &OrchestrationStore,
    log: &CanonicalUsageInput,
    dispatch: &str,
    measurement: Measurement,
    current: &PricingSnapshot,
    now: i64,
) -> Option<PricingSnapshot> {
    let at = log.observed_at_ms;
    // Only the scanner path, after resolve_usage_owner found a unique
    // dispatch. A missing legacy timestamp defaults to now and cannot
    // fall before the current window. A prior ledger row never comes here.
    if log.source_kind != "codex_jsonl"
        || log.provider_instance != "codex"
        || log.usage_quality != "confirmed"
        || log.category != "primary"
        || log.dispatch_id.is_some()
        || log.reported_cost_nano.is_some()
        || log.lacks_codex_model()
        || measurement.basis != Basis::Total
        || measurement.profile != Default::default()
        || log.cache_write_1h != 0
        || log.reasoning > log.output
        || at < 0
        || at >= now
        || current.valid_at(at)
        || !current.valid_at(now)
        || !current.is_verified()
        || !pricing_authority::signed(&current.version)
    {
        return None;
    }
    let latest = current.window_id.filter(|id| *id > 1)?;
    let previous = latest - 1;
    let raw = json!(log.request_id.as_deref()?);
    let request = usage_codex::id(&raw)?;
    let reference = hex::encode(Sha256::digest(
        json!(["taomni.model.usage.v1", "codex", request]).to_string(),
    ));
    let cached = u32::try_from(log.cache_read).ok()?;
    let writes = u32::try_from(log.cache_write_5m).ok()?;
    let output = u32::try_from(log.output).ok()?;
    let reasoning = u32::try_from(log.reasoning).ok()?;
    let total = u32::try_from(log.non_cached_input)
        .ok()?
        .checked_add(cached)?
        .checked_add(writes)?;
    total.checked_add(output)?;

    // A prompt can have a native turn link before the provider emits
    // any live usage. Resolve both dimensions to the same reservation as
    // the measured epoch. A matching request on another dispatch, or a
    // reused label without the original login, cannot supply a pin.
    let pin = store.conn.prepare_cached(
        "WITH turns(turn,named) AS (
           SELECT reservation_turn_id, (local_turn_id=:turn OR native_turn_id=:turn) FROM reservation_request_links
            WHERE dispatch_id=:dispatch
              AND (provider_request_id=:request OR local_turn_id=:turn OR native_turn_id=:turn)
           UNION SELECT reservation_turn_id,native_turn_id=:turn FROM reservation_turn_links
            WHERE dispatch_id=:dispatch AND (native_request_id=:request OR native_turn_id=:turn)
           UNION SELECT turn_id,1 FROM budget_reservations
            WHERE dispatch_id=:dispatch AND turn_id=:turn)
         SELECT a.pricing_version,e.created_at,m.codex_service_tier,
           m.codex_writes_30m,m.codex_writes_12h,ra.issuer,ra.sequence,rb.issuer,rb.sequence
         FROM model_response_usage m
         JOIN effects e ON e.operation_id=m.operation_id AND e.dispatch_id=m.dispatch_id
         JOIN dispatches d ON d.id=m.dispatch_id AND d.task_id=e.task_id
         JOIN dispatch_billing_pins p ON p.dispatch_id=d.id AND p.epoch=m.epoch
         JOIN dispatch_billing_pins root ON root.dispatch_id=d.id AND root.epoch=1
           AND root.profile_generation=:generation AND root.identity_json=p.identity_json
         JOIN billing_identities i ON i.dispatch_id=d.id AND i.identity_json=p.identity_json
         JOIN usage_pricing_windows a ON a.id=m.codex_pricing_window_id
         JOIN usage_pricing_windows b ON b.id=:latest AND b.pricing_version=:version
         JOIN signed_price_receipts ra ON ra.pricing_version=a.pricing_version
         JOIN signed_price_receipts rb ON rb.pricing_version=b.pricing_version
         WHERE m.response_ref=:reference AND m.provider='codex' AND m.dispatch_id=:dispatch
           AND m.profile_generation=:generation AND p.profile_generation=:generation
           AND i.profile_generation=:generation AND i.native_session_ref=:session
           AND json_extract(i.identity_json,'$.provider')='codex'
           AND i.verified_at_ms BETWEEN 0 AND :now AND p.verified_at_ms BETWEEN 0 AND e.created_at
           AND d.environment_id='local' AND m.epoch BETWEEN 1 AND d.epoch
           AND EXISTS(SELECT count(*) FROM sessions WHERE dispatch_id=d.id HAVING count(*)=1
             AND min(provider)='codex' AND min(profile_ref)=:scope AND min(native_session_ref)=:session)
           AND (SELECT min(turn) FROM turns HAVING count(DISTINCT turn)=1 AND (:turn IS NULL OR max(named)))=
             CASE WHEN m.epoch=1 THEN 'turn-1' ELSE 'resume-'||m.epoch END
           AND EXISTS(SELECT 1 FROM budget_reservations WHERE dispatch_id=d.id AND turn_id IN (SELECT turn FROM turns))
           AND e.kind='model.request' AND e.state='confirmed' AND e.target_ref=:model
           AND e.created_at BETWEEN d.created_at AND e.updated_at AND e.updated_at<=:observed
           AND a.id=:previous AND a.fetched_at_ms<=e.created_at AND :observed<b.fetched_at_ms
           AND m.input_tokens=:total AND m.cache_read=:cached AND m.codex_writes=:writes
           AND m.output_tokens=:output AND m.reasoning=:reasoning"
    ).ok()?.query_row(named_params! {
        ":dispatch": dispatch, ":request": request, ":turn": log.turn_id.as_deref().filter(|t| !t.is_empty()),
        ":latest": latest, ":version": current.version, ":reference": reference,
        ":generation": store.generation(), ":session": log.session_id, ":now": now,
        ":scope": log.account_scope, ":model": log.model, ":observed": at, ":previous": previous,
        ":total": total, ":cached": cached, ":writes": writes,
        ":output": output, ":reasoning": reasoning,
    }, |row| Ok(Pin {
        version: row.get(0)?, sent: row.get(1)?, tier: row.get(2)?,
        short: row.get(3)?, long: row.get(4)?, issuer: row.get(5)?, sequence: row.get(6)?,
        next_issuer: row.get(7)?, next_sequence: row.get(8)?,
    })).ok()?;

    if pin.sequence < 1
        || pin.next_sequence < 1
        || !pricing_authority::signed(&pin.version)
        || pin.short.is_some() != pin.long.is_some()
    {
        return None;
    }
    if pin.issuer == pin.next_issuer {
        if pin.sequence > pin.next_sequence {
            return None;
        }
    } else if !pricing_authority::handover_matches(
        (&pin.issuer, pin.sequence),
        (&pin.next_issuer, pin.next_sequence),
    ) {
        return None;
    }
    let original = store.pricing_snapshot_for_observation(&pin.version, Some(previous))?;
    let rate = original.reference_rate_at(&log.model, at)?;
    if !original.valid_at(pin.sent) || rate.model_id != log.model {
        return None;
    }
    // Check the actual service and its cache lifetimes. No amount is
    // stored here. Account review and settlement each recheck the whole
    // turn, including its original login, all effects and every record.
    rate.response_nano(ResponseCounts {
        tier: pin.tier,
        ordinary: log.non_cached_input,
        cached: log.cache_read,
        writes: log.cache_write_5m,
        lifetimes: pin.short.zip(pin.long),
        output: log.output,
    })?;
    Some(original)
}
