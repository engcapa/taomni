//! Persistent canonical SQLite usage ledger, channel-max dedupe, versioned pricing table,
//! DST-safe daily bucketing, and proxy-aware price refresh (§8 / T6–T8 / TASK-14a, 14b).

use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use super::usage::{ModelPriceRate, TokenUsage, calculate_cost, format_nano_usd_4dp};
use chrono::{DateTime, FixedOffset, Utc};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const DEFAULT_PRICING_VERSION: &str = "taomni-builtin-2026-12-25";
pub const PRICING_TTL_MS: i64 = 24 * 3600 * 1000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CanonicalUsageInput {
    pub record_key: String,
    pub source_kind: String, // "realtime_provisional" | "claude_jsonl" | "codex_jsonl" | "acp"
    pub provider_instance: String,
    pub account_scope: String,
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

pub fn default_pricing_rates() -> Vec<ModelPriceRate> {
    vec![
        ModelPriceRate {
            model_id: "claude-sonnet-4".into(),
            pricing_version: DEFAULT_PRICING_VERSION.into(),
            currency: "USD".into(),
            input_nano_per_token: 3_000,
            cache_read_nano_per_token: Some(300),
            cache_write_nano_per_token: Some(3_750),
            output_nano_per_token: 15_000,
        },
        ModelPriceRate {
            model_id: "claude-opus-4".into(),
            pricing_version: DEFAULT_PRICING_VERSION.into(),
            currency: "USD".into(),
            input_nano_per_token: 15_000,
            cache_read_nano_per_token: Some(1_500),
            cache_write_nano_per_token: Some(18_750),
            output_nano_per_token: 75_000,
        },
        ModelPriceRate {
            model_id: "gpt-5-codex".into(),
            pricing_version: DEFAULT_PRICING_VERSION.into(),
            currency: "USD".into(),
            input_nano_per_token: 1_250,
            cache_read_nano_per_token: Some(125),
            cache_write_nano_per_token: None,
            output_nano_per_token: 10_000,
        },
        ModelPriceRate {
            model_id: "gemini-2.5-pro".into(),
            pricing_version: DEFAULT_PRICING_VERSION.into(),
            currency: "USD".into(),
            input_nano_per_token: 1_250,
            cache_read_nano_per_token: Some(310),
            cache_write_nano_per_token: None,
            output_nano_per_token: 10_000,
        },
    ]
}

fn find_rate<'a>(rates: &'a [ModelPriceRate], model: &str) -> Option<&'a ModelPriceRate> {
    let lower = model.to_lowercase();
    rates.iter().find(|r| {
        let key = r.model_id.to_lowercase();
        lower == key || lower.starts_with(&key) || lower.contains(&key)
    })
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
    pub fn save_pricing_table(
        &mut self,
        version: &str,
        rates: &[ModelPriceRate],
        fetched_at_ms: i64,
    ) -> Result<(), OrchestrationError> {
        let raw = serde_json::to_string(rates).map_err(|_| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidPricing")
        })?;
        self.conn
            .execute(
                "INSERT INTO usage_pricing_table(pricing_version, fetched_at_ms, stale_after_ms, rates_json)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(pricing_version) DO UPDATE SET
                   fetched_at_ms = excluded.fetched_at_ms,
                   stale_after_ms = excluded.stale_after_ms,
                   rates_json = excluded.rates_json",
                params![version, fetched_at_ms, fetched_at_ms + PRICING_TTL_MS, raw],
            )
            .map_err(|e| store_err("save pricing table failed", e))?;
        Ok(())
    }

    pub fn load_latest_pricing(&self, now: i64) -> (String, bool, Vec<ModelPriceRate>) {
        let row: Option<(String, i64, String)> = self
            .conn
            .query_row(
                "SELECT pricing_version, stale_after_ms, rates_json FROM usage_pricing_table
                 ORDER BY fetched_at_ms DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .ok()
            .flatten();
        if let Some((ver, stale_after, raw)) = row {
            if let Ok(rates) = serde_json::from_str::<Vec<ModelPriceRate>>(&raw) {
                return (ver, now > stale_after, rates);
            }
        }
        (
            DEFAULT_PRICING_VERSION.into(),
            false,
            default_pricing_rates(),
        )
    }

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

        let (
            nc_in,
            c_read,
            cw_5m,
            cw_1h,
            out_tok,
            reas_tok,
            quality,
            reported_nano,
            effective_dispatch_id,
            effective_turn_id,
            effective_request_id,
        ) = if let Some((ei, ecr, ecw5, ecw1h, eo, er, eq, erep, edisp, eturn, ereq)) = existing {
            let merged_quality = if eq == "confirmed" || input.usage_quality == "confirmed" {
                "confirmed".to_string()
            } else {
                input.usage_quality.clone()
            };
            let merged_rep = input.reported_cost_nano.map(|v| v.to_string()).or(erep);
            let merged_disp = input
                .dispatch_id
                .clone()
                .or(inherited_dispatch_id)
                .or(edisp);
            let merged_turn = input.turn_id.clone().or(inherited_turn_id).or(eturn);
            let merged_req = input.request_id.clone().or(inherited_request_id).or(ereq);
            (
                (ei as u64).max(input.non_cached_input),
                (ecr as u64).max(input.cache_read),
                (ecw5 as u64).max(input.cache_write_5m),
                (ecw1h as u64).max(input.cache_write_1h),
                (eo as u64).max(input.output),
                (er as u64).max(input.reasoning),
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

        let (pricing_ver, _, rates) = self.load_latest_pricing(now);
        let tok = TokenUsage {
            input_tokens: nc_in.saturating_add(c_read),
            cached_input_tokens: c_read,
            cache_write_tokens: cw_5m.saturating_add(cw_1h),
            output_tokens: out_tok,
            reasoning_output_tokens: reas_tok,
        };
        let (price_quality, est_nano) = match find_rate(&rates, &input.model) {
            Some(rate) => {
                let est = calculate_cost(&tok, rate);
                (
                    if est.used_cache_fallback {
                        "estimated_fallback"
                    } else {
                        "priced"
                    },
                    Some(est.total_nano_usd.to_string()),
                )
            }
            None => ("missing_price", None),
        };

        self.conn
            .execute(
                "INSERT INTO usage_records (
                    record_key, source_kind, provider_instance, account_scope, model, session_id,
                    turn_id, request_id, dispatch_id, category, input_tokens, cache_read_tokens,
                    cache_write_5m_tokens, cache_write_1h_tokens, output_tokens, reasoning_tokens,
                    usage_quality, price_quality, reported_cost_nano, estimated_cost_nano,
                    pricing_version, observed_at_ms, correction_reason, updated_at_ms
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24)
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
                    input.observed_at_ms,
                    input.correction_reason,
                    now,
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
            let _ = self.reconcile_dispatch_budgets_from_ledger(did, now);
        }
        Ok(())
    }

    fn find_cross_source_usage_match(
        &self,
        input: &CanonicalUsageInput,
        match_confirmed: bool,
    ) -> Result<
        Option<(
            String,
            String,
            (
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
            ),
        )>,
        OrchestrationError,
    > {
        let source_filter = if match_confirmed {
            "usage_quality = 'confirmed' AND source_kind != 'realtime_provisional'"
        } else {
            "source_kind = 'realtime_provisional'"
        };
        let row_map = |r: &rusqlite::Row<'_>| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                (
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                    r.get(12)?,
                ),
            ))
        };
        if let Some(ref rid) = input.request_id {
            let sql = format!(
                "SELECT record_key, source_kind, input_tokens, cache_read_tokens,
                        cache_write_5m_tokens, cache_write_1h_tokens, output_tokens,
                        reasoning_tokens, usage_quality, reported_cost_nano, dispatch_id,
                        turn_id, request_id
                 FROM usage_records
                 WHERE {source_filter}
                   AND provider_instance = ?1 AND account_scope = ?2
                   AND session_id = ?3 AND category = ?4 AND request_id = ?5
                 ORDER BY observed_at_ms DESC LIMIT 1"
            );
            return self
                .conn
                .query_row(
                    &sql,
                    params![
                        input.provider_instance,
                        input.account_scope,
                        input.session_id,
                        input.category,
                        rid
                    ],
                    row_map,
                )
                .optional()
                .map_err(|e| store_err("reconcile usage by request_id", e));
        }
        if let Some(ref tid) = input.turn_id {
            let sql = format!(
                "SELECT record_key, source_kind, input_tokens, cache_read_tokens,
                        cache_write_5m_tokens, cache_write_1h_tokens, output_tokens,
                        reasoning_tokens, usage_quality, reported_cost_nano, dispatch_id,
                        turn_id, request_id
                 FROM usage_records
                 WHERE {source_filter}
                   AND provider_instance = ?1 AND account_scope = ?2
                   AND session_id = ?3 AND category = ?4 AND turn_id = ?5
                 ORDER BY observed_at_ms DESC LIMIT 1"
            );
            return self
                .conn
                .query_row(
                    &sql,
                    params![
                        input.provider_instance,
                        input.account_scope,
                        input.session_id,
                        input.category,
                        tid
                    ],
                    row_map,
                )
                .optional()
                .map_err(|e| store_err("reconcile usage by turn_id", e));
        }
        let sql = format!(
            "SELECT record_key, source_kind, input_tokens, cache_read_tokens,
                    cache_write_5m_tokens, cache_write_1h_tokens, output_tokens,
                    reasoning_tokens, usage_quality, reported_cost_nano, dispatch_id,
                    turn_id, request_id
             FROM usage_records
             WHERE {source_filter}
               AND provider_instance = ?1 AND account_scope = ?2
               AND session_id = ?3 AND category = ?4 AND model = ?5
               AND ABS(observed_at_ms - ?6) <= 120000
             ORDER BY ABS(observed_at_ms - ?6) ASC LIMIT 1"
        );
        self.conn
            .query_row(
                &sql,
                params![
                    input.provider_instance,
                    input.account_scope,
                    input.session_id,
                    input.category,
                    input.model,
                    input.observed_at_ms
                ],
                row_map,
            )
            .optional()
            .map_err(|e| store_err("reconcile usage by session", e))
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
        let (pricing_version, pricing_stale, _) = self.load_latest_pricing(now);
        let offset = FixedOffset::east_opt(tz_offset_minutes.clamp(-14 * 60, 14 * 60) * 60)
            .unwrap_or_else(|| FixedOffset::east_opt(0).unwrap());

        let mut stmt = self
            .conn
            .prepare(
                "SELECT model, source_kind, category, input_tokens, cache_read_tokens,
                        cache_write_5m_tokens, cache_write_1h_tokens, output_tokens,
                        reasoning_tokens, usage_quality, price_quality, reported_cost_nano,
                        estimated_cost_nano, observed_at_ms
                 FROM usage_records
                 WHERE (?1 IS NULL OR observed_at_ms >= ?1)
                   AND (?2 IS NULL OR observed_at_ms <= ?2)
                   AND (?3 IS NULL OR source_kind = ?3)
                 ORDER BY observed_at_ms ASC",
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

        let mut daily: BTreeMap<String, (u64, u128)> = BTreeMap::new();
        let mut by_model: BTreeMap<String, (u64, u128, usize)> = BTreeMap::new();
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
            if p_qual == "missing_price" {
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
            let d_entry = daily.entry(day_key).or_insert((0, 0));
            d_entry.0 = d_entry.0.saturating_add(row_tokens);
            d_entry.1 = d_entry.1.saturating_add(est_val);

            let m_entry = by_model.entry(model).or_insert((0, 0, 0));
            m_entry.0 = m_entry.0.saturating_add(row_tokens);
            m_entry.1 = m_entry.1.saturating_add(est_val);
            m_entry.2 += 1;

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
                .map(|(day, (tokens, nano))| {
                    json!({ "day": day, "tokens": tokens, "estimatedUsd": format_nano_usd_4dp(nano) })
                })
                .collect(),
            by_model: by_model
                .into_iter()
                .map(|(model, (tokens, nano, records))| {
                    json!({ "model": model, "tokens": tokens, "records": records, "estimatedUsd": format_nano_usd_4dp(nano) })
                })
                .collect(),
            by_source: by_source
                .into_iter()
                .map(|(source, (tokens, records))| {
                    json!({ "source": source, "tokens": tokens, "records": records })
                })
                .collect(),
        })
    }
}

/// Proxy-aware pricing refresh contract (§10.3 / TASK-14a):
/// When an explicit proxy URL is configured, failures NEVER silently fall back to direct!
pub fn refresh_pricing_via_route(
    proxy_url: Option<&str>,
    direct_mode: bool,
    endpoint_url: &str,
) -> Result<Vec<ModelPriceRate>, OrchestrationError> {
    let mut builder =
        reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(5));
    if direct_mode {
        builder = builder.no_proxy();
    } else if let Some(proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        let p = reqwest::Proxy::all(proxy).map_err(|e| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.invalidProxy",
            )
            .with_details(json!({ "reason": e.to_string() }))
        })?;
        builder = builder.proxy(p);
    }
    let client = builder.build().map_err(|e| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            true,
            "orch.error.proxyClientBuild",
        )
        .with_details(json!({ "reason": e.to_string() }))
    })?;
    let resp = client.get(endpoint_url).send().map_err(|e| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            true,
            "orch.error.pricingProxyFailed",
        )
        .with_details(json!({ "reason": e.to_string(), "directFallbackUsed": false }))
    })?;
    if !resp.status().is_success() {
        return Err(OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            true,
            "orch.error.pricingHttpFailed",
        )
        .with_details(json!({ "status": resp.status().as_u16() })));
    }
    resp.json::<Vec<ModelPriceRate>>().map_err(|e| {
        OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidPricing")
            .with_details(json!({ "reason": e.to_string() }))
    })
}
