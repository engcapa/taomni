//! Persistent canonical SQLite usage ledger, channel-max dedupe, versioned pricing table,
//! DST-safe daily bucketing, and proxy-aware price refresh (§8 / T6–T8 / TASK-14a, 14b).

use super::contract::{ErrorCode, OrchestrationError};
use super::pricing_table::PricingSnapshot;
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use super::usage::format_nano_usd_4dp;
use chrono::{DateTime, FixedOffset, Utc};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub use super::pricing_fetch::refresh_pricing_via_route;
pub use super::pricing_table::{DEFAULT_PRICING_VERSION, PRICING_TTL_MS, default_pricing_rates};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CanonicalUsageInput {
    pub record_key: String,
    pub source_kind: String, // "realtime_provisional" | "claude_jsonl" | "codex_jsonl" | "acp"
    pub provider_instance: String,
    pub account_scope: String, // Unverified operator correlation label, never an account authority.
    pub model: String,
    pub session_id: String,
    pub turn_id: Option<String>,
    pub request_id: Option<String>,
    pub dispatch_id: Option<String>,
    pub category: String, // "primary" | "advisor"
    pub non_cached_input: u64,
    pub cache_read: u64,
    pub cache_write_5m: u64,
    pub cache_write_1h: u64,
    pub output: u64,
    pub reasoning: u64,
    pub usage_quality: String, // "provisional" | "confirmed" | "ambiguous" | "unallocated"
    pub reported_cost_nano: Option<u128>,
    pub observed_at_ms: i64,
    pub correction_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageSummaryReport {
    pub timezone_offset_minutes: i32,
    pub pricing_version: String,
    pub pricing_stale: bool,
    #[serde(default)]
    pub pricing_unverified: bool,
    pub total_non_cached_input: u64,
    pub total_cache_read: u64,
    pub total_cache_write: u64,
    pub total_output: u64,
    pub total_reasoning: u64,
    pub total_tokens: u64,
    pub known_estimated_nano_usd: String,
    pub known_estimated_display_usd: String,
    pub known_reported_nano_usd: String,
    pub known_reported_display_usd: String,
    pub pricing_gap_count: usize,
    pub ambiguous_count: usize,
    pub advisor_record_count: usize,
    pub daily_buckets: Vec<Value>,
    pub by_model: Vec<Value>,
    pub by_source: Vec<Value>,
}

/// R4-09: Normalize provider instance identifiers across realtime actors ("Claude Code", "Codex",
/// "ACP · Gemini") and JSONL scanners ("claude-code", "codex", "acp") so cross-source reconciliation
/// matches deterministically without double-counting.
pub(crate) fn canonical_provider_instance(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    if lower == "claude code"
        || lower == "claude-code"
        || lower == "claude"
        || lower.starts_with("claude-")
        || lower.starts_with("claude:")
    {
        "claude-code".into()
    } else if lower == "codex"
        || lower == "openai codex"
        || lower == "openai-codex"
        || lower.starts_with("codex-")
        || lower.starts_with("codex:")
        || lower.starts_with("gpt-5")
        || lower.starts_with("o3")
        || lower.starts_with("o4")
    {
        "codex".into()
    } else if lower == "acp"
        || lower.starts_with("acp ")
        || lower.starts_with("acp-")
        || lower.starts_with("acp:")
        || lower.starts_with("acp ·")
        || lower == "gemini"
        || lower.starts_with("gemini-")
    {
        "acp".into()
    } else if lower.is_empty() {
        "unknown".into()
    } else {
        lower
    }
}

impl OrchestrationStore {
    /// Upsert one canonical usage record keyed by `record_key` (T6/T7).
    /// Duplicate observations for the same request merge channel-wise via MAX, upgrade
    /// `provisional -> confirmed`, and NEVER double-count realtime + transcript copies.
    pub fn upsert_canonical_usage(
        &mut self,
        input: &CanonicalUsageInput,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let mut normalized = input.clone();
        normalized.provider_instance = canonical_provider_instance(&input.provider_instance);
        let input = &normalized;
        let collision: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM usage_records WHERE record_key=?1 AND
             (provider_instance!=?2 OR account_scope!=?3 OR session_id!=?4 OR category!=?5))",
                params![
                    input.record_key,
                    input.provider_instance,
                    input.account_scope,
                    input.session_id,
                    input.category
                ],
                |r| r.get(0),
            )
            .map_err(|e| store_err("verify usage attribution", e))?;
        if collision {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.usageAttributionMismatch",
            ));
        }

        // R3-11 / CR-17 / R4-09: Reconcile realtime_provisional <-> confirmed strictly within the
        // canonical (provider_instance, account_scope, session_id, category) AND preserve `dispatch_id`,
        // `turn_id`, and `request_id` attribution across both arrival orders!
        let mut reconciled_provisional_key: Option<String> = None;
        let mut target_record_key = input.record_key.clone();
        let mut target_source_kind = input.source_kind.clone();
        let mut inherited_dispatch_id: Option<String> = None;
        let mut inherited_turn_id: Option<String> = None;
        let mut inherited_request_id: Option<String> = None;
        let mut existing: Option<(
            i64,
            i64,
            i64,
            i64,
            i64,
            i64,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        )> = self
            .conn
            .query_row(
                "SELECT input_tokens, cache_read_tokens, cache_write_5m_tokens, cache_write_1h_tokens,
                        output_tokens, reasoning_tokens, usage_quality, reported_cost_nano, dispatch_id,
                        turn_id, request_id
                 FROM usage_records WHERE record_key = ?1",
                [&input.record_key],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                        r.get(9)?,
                        r.get(10)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| store_err("lookup usage record failed", e))?;

        if existing.is_none() && input.source_kind == "realtime_provisional" {
            if let Some((ck, csrc, row)) = self.find_cross_source_usage_match(input, true)? {
                target_record_key = ck;
                target_source_kind = csrc;
                inherited_dispatch_id = row.8.clone();
                inherited_turn_id = row.9.clone();
                inherited_request_id = row.10.clone();
                existing = Some(row);
            }
        } else if existing.is_none()
            && input.usage_quality == "confirmed"
            && input.source_kind != "realtime_provisional"
        {
            if let Some((pk, _, row)) = self.find_cross_source_usage_match(input, false)? {
                reconciled_provisional_key = Some(pk);
                inherited_dispatch_id = row.8.clone();
                inherited_turn_id = row.9.clone();
                inherited_request_id = row.10.clone();
                existing = Some(row);
            }
        }

        // A cross-source match represents the same billable request. Bind the
        // model and price snapshot to its first record (also when a confirmed
        // observation replaces the provisional record key).
        let prior_pricing = if existing.is_some() {
            let key = reconciled_provisional_key
                .as_deref()
                .unwrap_or(&target_record_key);
            let prior: (String, Option<String>, i64, String, Option<i64>) = self.conn.query_row(
                "SELECT model,pricing_version,observed_at_ms,price_quality,pricing_window_id FROM usage_records WHERE record_key=?1",
                [key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            ).map_err(|e| store_err("lookup usage pricing provenance", e))?;
            if !prior.0.eq_ignore_ascii_case(&input.model) {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.usageAttributionMismatch",
                ));
            }
            Some(prior)
        } else {
            None
        };

        // Account labels are not attested identities. A provider/session/request
        // collision under a reused label cannot transfer an existing usage record
        // to a different dispatch and reduce that dispatch's settled cost floor.
        if let (Some(prior), Some(incoming)) = (
            existing.as_ref().and_then(|row| row.8.as_deref()),
            input.dispatch_id.as_deref(),
        ) {
            if prior != incoming {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.usageAttributionMismatch",
                ));
            }
        }

        let (
            nc_in,
            c_read,
            cw_5m,
            cw_1h,
            out_tok,
            reas_tok,
            quality,
            reported_nano,
            mut effective_dispatch_id,
            effective_turn_id,
            effective_request_id,
        ) = if let Some((ei, ecr, ecw5, ecw1h, eo, er, eq, erep, edisp, eturn, ereq)) = existing {
            // Confirmed values supersede estimates in both directions.
            let merge = |prior: i64, next: u64| {
                if eq == "confirmed"
                    && input.source_kind == "claude_jsonl"
                    && input.correction_reason.is_none()
                {
                    // Repeated Claude streaming snapshots can omit/reduce individual counters.
                    (prior as u64).max(next)
                } else if input.usage_quality == "confirmed" {
                    next
                } else if eq == "confirmed" {
                    prior as u64
                } else {
                    (prior as u64).max(next)
                }
            };
            let merged_quality = if eq == "confirmed" || input.usage_quality == "confirmed" {
                "confirmed".to_string()
            } else {
                input.usage_quality.clone()
            };
            let merged_rep = if eq == "confirmed" && input.usage_quality != "confirmed" {
                erep
            } else {
                input.reported_cost_nano.map(|v| v.to_string()).or(erep)
            };
            let merged_disp = input
                .dispatch_id
                .clone()
                .or(inherited_dispatch_id)
                .or(edisp);
            let merged_turn = input.turn_id.clone().or(inherited_turn_id).or(eturn);
            let merged_req = input.request_id.clone().or(inherited_request_id).or(ereq);
            (
                merge(ei, input.non_cached_input),
                merge(ecr, input.cache_read),
                merge(ecw5, input.cache_write_5m),
                merge(ecw1h, input.cache_write_1h),
                merge(eo, input.output),
                merge(er, input.reasoning),
                merged_quality,
                merged_rep,
                merged_disp,
                merged_turn,
                merged_req,
            )
        } else {
            (
                input.non_cached_input,
                input.cache_read,
                input.cache_write_5m,
                input.cache_write_1h,
                input.output,
                input.reasoning,
                input.usage_quality.clone(),
                input.reported_cost_nano.map(|v| v.to_string()),
                input.dispatch_id.clone(),
                input.turn_id.clone(),
                input.request_id.clone(),
            )
        };
        if effective_dispatch_id.is_none() {
            effective_dispatch_id = self.resolve_usage_dispatch_id(input)?;
        }

        // Preserve the canonical version and observation timestamp when
        // repricing corrected token counts. An old, unknown version cannot be
        // silently replaced by the currently configured price table.
        let snapshot: Option<PricingSnapshot> = match &prior_pricing {
            Some((_, version, _, _, window)) => version
                .as_deref()
                .and_then(|v| self.pricing_snapshot_for_observation(v, *window)),
            None => Some(self.latest_pricing_snapshot()),
        };
        let observed_at = prior_pricing
            .as_ref()
            .map_or(input.observed_at_ms, |prior| prior.2);
        let prior_quality = prior_pricing.as_ref().map(|prior| prior.3.as_str());
        let pricing_ver = match &prior_pricing {
            Some((_, version, _, _, _)) => version.clone(),
            None => snapshot.as_ref().map(|s| s.version.clone()),
        };
        let pricing_window = match &prior_pricing {
            Some(prior) => prior.4,
            None => snapshot.as_ref().and_then(|s| s.window_id),
        };
        let counts = [nc_in, c_read, cw_5m, cw_1h, out_tok, reas_tok];
        // SQLite INTEGER is signed. Never wrap a provider count or merged channel.
        if counts.iter().any(|n| *n > i64::MAX as u64) {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidPricing",
            ));
        }
        let estimate = snapshot
            .as_ref()
            .and_then(|s| s.estimate(&input.model, counts).map(|est| (s, est)));
        let (price_quality, est_nano) = match estimate {
            Some((s, est)) => (
                if prior_quality == Some("stale_price")
                    || !s.valid_at(observed_at)
                    || (prior_quality.is_none() && !s.valid_at(now))
                {
                    "stale_price"
                } else if prior_quality == Some("unverified_price")
                    || s.reference_rate_at(&input.model, observed_at).is_none()
                {
                    "unverified_price"
                } else if est.used_cache_fallback {
                    "estimated_fallback"
                } else {
                    "priced"
                },
                Some(est.total_nano_usd.to_string()),
            ),
            None => ("missing_price", None),
        };

        self.conn
            .execute(
                "INSERT INTO usage_records (
                    record_key, source_kind, provider_instance, account_scope, model, session_id,
                    turn_id, request_id, dispatch_id, category, input_tokens, cache_read_tokens,
                    cache_write_5m_tokens, cache_write_1h_tokens, output_tokens, reasoning_tokens,
                    usage_quality, price_quality, reported_cost_nano, estimated_cost_nano,
                    pricing_version, observed_at_ms, correction_reason, updated_at_ms, pricing_window_id
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25)
                 ON CONFLICT(record_key) DO UPDATE SET
                    source_kind = CASE WHEN excluded.usage_quality = 'confirmed' THEN excluded.source_kind ELSE usage_records.source_kind END,
                    dispatch_id = COALESCE(excluded.dispatch_id, usage_records.dispatch_id),
                    turn_id = COALESCE(excluded.turn_id, usage_records.turn_id),
                    request_id = COALESCE(excluded.request_id, usage_records.request_id),
                    input_tokens = excluded.input_tokens,
                    cache_read_tokens = excluded.cache_read_tokens,
                    cache_write_5m_tokens = excluded.cache_write_5m_tokens,
                    cache_write_1h_tokens = excluded.cache_write_1h_tokens,
                    output_tokens = excluded.output_tokens,
                    reasoning_tokens = excluded.reasoning_tokens,
                    usage_quality = excluded.usage_quality,
                    price_quality = excluded.price_quality,
                    reported_cost_nano = COALESCE(excluded.reported_cost_nano, usage_records.reported_cost_nano),
                    estimated_cost_nano = excluded.estimated_cost_nano,
                    pricing_version = excluded.pricing_version,
                    pricing_window_id = excluded.pricing_window_id,
                    correction_reason = COALESCE(excluded.correction_reason, usage_records.correction_reason),
                    updated_at_ms = excluded.updated_at_ms",
                params![
                    target_record_key,
                    target_source_kind,
                    input.provider_instance,
                    input.account_scope,
                    input.model,
                    input.session_id,
                    effective_turn_id,
                    effective_request_id,
                    effective_dispatch_id,
                    input.category,
                    nc_in as i64,
                    c_read as i64,
                    cw_5m as i64,
                    cw_1h as i64,
                    out_tok as i64,
                    reas_tok as i64,
                    quality,
                    price_quality,
                    reported_nano,
                    est_nano,
                    pricing_ver,
                    observed_at,
                    input.correction_reason,
                    now,
                    pricing_window,
                ],
            )
            .map_err(|e| store_err("upsert canonical usage failed", e))?;
        if let Some(prov_key) = reconciled_provisional_key {
            if prov_key != target_record_key {
                self.conn
                    .execute(
                        "DELETE FROM usage_records WHERE record_key = ?1",
                        [&prov_key],
                    )
                    .map_err(|e| store_err("delete superseded provisional usage failed", e))?;
            }
        }
        if let Some(ref did) = effective_dispatch_id {
            self.reconcile_dispatch_budgets_from_ledger(did, now)?;
        }
        Ok(())
    }

    /// Query aggregated usage summary across `[from_ms, to_ms]` with optional source filter and
    /// explicit timezone offset (minutes east of UTC) so daily buckets respect local calendar days.
    pub fn query_usage_summary(
        &self,
        from_ms: Option<i64>,
        to_ms: Option<i64>,
        source_filter: Option<&str>,
        tz_offset_minutes: i32,
        now: i64,
    ) -> Result<UsageSummaryReport, OrchestrationError> {
        let snapshot = self.latest_pricing_snapshot();
        let pricing_stale = !snapshot.valid_at(now);
        let pricing_unverified = !snapshot.is_verified();
        let pricing_version = snapshot.version;
        let offset = FixedOffset::east_opt(tz_offset_minutes.clamp(-14 * 60, 14 * 60) * 60)
            .unwrap_or_else(|| FixedOffset::east_opt(0).unwrap());

        let schema_version: i32 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| store_err("read pricing provenance schema", e))?;
        let pricing_window_column = if schema_version >= 16 {
            "pricing_window_id"
        } else {
            "NULL"
        };
        let mut stmt = self
            .conn
            .prepare(
                &format!("SELECT model, source_kind, category, input_tokens, cache_read_tokens,
                        cache_write_5m_tokens, cache_write_1h_tokens, output_tokens,
                        reasoning_tokens, usage_quality, price_quality, reported_cost_nano,
                        estimated_cost_nano, observed_at_ms, pricing_version, {pricing_window_column}
                 FROM usage_records
                 WHERE (?1 IS NULL OR observed_at_ms >= ?1)
                   AND (?2 IS NULL OR observed_at_ms <= ?2)
                   AND (?3 IS NULL OR source_kind = ?3)
                 ORDER BY observed_at_ms ASC"),
            )
            .map_err(|e| store_err("query usage summary failed", e))?;

        let mut total_in = 0u64;
        let mut total_cr = 0u64;
        let mut total_cw = 0u64;
        let mut total_out = 0u64;
        let mut total_reas = 0u64;
        let mut est_nano_sum = 0u128;
        let mut rep_nano_sum = 0u128;
        let mut pricing_gap_count = 0usize;
        let mut ambiguous_count = 0usize;
        let mut advisor_count = 0usize;

        let mut daily: BTreeMap<String, ([u64; 6], u128)> = BTreeMap::new();
        let mut by_model: BTreeMap<String, (u64, u128, usize, usize)> = BTreeMap::new();
        let mut by_source: BTreeMap<String, (u64, usize)> = BTreeMap::new();

        let rows = stmt
            .query_map(params![from_ms, to_ms, source_filter], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)? as u64,
                    r.get::<_, i64>(4)? as u64,
                    r.get::<_, i64>(5)? as u64,
                    r.get::<_, i64>(6)? as u64,
                    r.get::<_, i64>(7)? as u64,
                    r.get::<_, i64>(8)? as u64,
                    r.get::<_, String>(9)?,
                    r.get::<_, String>(10)?,
                    r.get::<_, Option<String>>(11)?,
                    r.get::<_, Option<String>>(12)?,
                    r.get::<_, i64>(13)?,
                    r.get::<_, Option<String>>(14)?,
                    r.get::<_, Option<i64>>(15)?,
                ))
            })
            .map_err(|e| store_err("iterate usage rows failed", e))?;

        for row in rows.flatten() {
            let (
                model,
                source,
                cat,
                nc_in,
                cr,
                cw5,
                cw1h,
                out_t,
                reas,
                u_qual,
                p_qual,
                rep,
                est,
                ts,
                version,
                pricing_window,
            ) = row;
            let cw = cw5.saturating_add(cw1h);
            // Total tokens = non_cached_input + cache_read + cache_write + output (reasoning is subset of output!).
            let row_tokens = nc_in
                .saturating_add(cr)
                .saturating_add(cw)
                .saturating_add(out_t);
            total_in = total_in.saturating_add(nc_in);
            total_cr = total_cr.saturating_add(cr);
            total_cw = total_cw.saturating_add(cw);
            total_out = total_out.saturating_add(out_t);
            total_reas = total_reas.saturating_add(reas);

            if u_qual == "ambiguous" {
                ambiguous_count += 1;
            }
            if cat == "advisor" {
                advisor_count += 1;
            }
            let parsed_estimate = est.as_deref().and_then(|s| s.parse::<u128>().ok());
            let pricing_gap = !matches!(p_qual.as_str(), "priced" | "estimated_fallback")
                || parsed_estimate.is_none()
                || version.as_deref().and_then(|version| {
                    self.reference_cost_at(
                        version,
                        pricing_window,
                        &model,
                        ts,
                        [nc_in, cr, cw5, cw1h, out_t, reas],
                    )
                }) != parsed_estimate;
            if pricing_gap {
                pricing_gap_count += 1;
            }
            let est_val = est
                .as_deref()
                .and_then(|s| s.parse::<u128>().ok())
                .unwrap_or(0);
            let rep_val = rep
                .as_deref()
                .and_then(|s| s.parse::<u128>().ok())
                .unwrap_or(0);
            est_nano_sum = est_nano_sum.saturating_add(est_val);
            rep_nano_sum = rep_nano_sum.saturating_add(rep_val);

            let day_key = DateTime::<Utc>::from_timestamp_millis(ts)
                .unwrap_or_else(Utc::now)
                .with_timezone(&offset)
                .format("%Y-%m-%d")
                .to_string();
            let d_entry = daily.entry(day_key).or_insert(([0; 6], 0));
            for (total, value) in d_entry
                .0
                .iter_mut()
                .zip([nc_in, cr, cw, out_t, reas, row_tokens])
            {
                *total = total.saturating_add(value);
            }
            d_entry.1 = d_entry.1.saturating_add(est_val);

            let m_entry = by_model.entry(model).or_insert((0, 0, 0, 0));
            m_entry.0 = m_entry.0.saturating_add(row_tokens);
            m_entry.1 = m_entry.1.saturating_add(est_val);
            m_entry.2 += 1;
            m_entry.3 += usize::from(pricing_gap);

            let s_entry = by_source.entry(source).or_insert((0, 0));
            s_entry.0 = s_entry.0.saturating_add(row_tokens);
            s_entry.1 += 1;
        }

        let total_tokens = total_in
            .saturating_add(total_cr)
            .saturating_add(total_cw)
            .saturating_add(total_out);

        Ok(UsageSummaryReport {
            timezone_offset_minutes: tz_offset_minutes,
            pricing_version,
            pricing_stale,
            pricing_unverified,
            total_non_cached_input: total_in,
            total_cache_read: total_cr,
            total_cache_write: total_cw,
            total_output: total_out,
            total_reasoning: total_reas,
            total_tokens,
            known_estimated_nano_usd: est_nano_sum.to_string(),
            known_estimated_display_usd: format_nano_usd_4dp(est_nano_sum),
            known_reported_nano_usd: rep_nano_sum.to_string(),
            known_reported_display_usd: format_nano_usd_4dp(rep_nano_sum),
            pricing_gap_count,
            ambiguous_count,
            advisor_record_count: advisor_count,
            daily_buckets: daily
                .into_iter()
                .map(|(day, ([nc_in, cr, cw, out_t, reas, tokens], nano))| {
                    json!({ "day": day, "date": day, "tokens": tokens, "totalTokens": tokens,
                        "nonCachedInput": nc_in, "cacheRead": cr, "cacheWrite": cw,
                        "output": out_t, "reasoning": reas, "estimatedNanoUsd": nano.to_string(),
                        "estimatedUsd": format_nano_usd_4dp(nano) })
                })
                .collect(),
            by_model: by_model
                .into_iter()
                .map(|(model, (tokens, nano, records, gaps))| {
                    json!({ "model": model, "tokens": tokens, "totalTokens": tokens,
                        "records": records, "estimatedUsd": format_nano_usd_4dp(nano),
                        "estimatedNanoUsd": nano.to_string(), "estimatedDisplayUsd": format_nano_usd_4dp(nano),
                        "pricingGaps": gaps })
                })
                .collect(),
            by_source: by_source
                .into_iter()
                .map(|(source, (tokens, records))| {
                    json!({ "source": source, "tokens": tokens, "totalTokens": tokens, "records": records })
                })
                .collect(),
        })
    }
}
