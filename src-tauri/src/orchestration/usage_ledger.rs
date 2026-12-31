//! Persistent canonical SQLite usage ledger, channel-max dedupe, versioned pricing table,
//! DST-safe daily bucketing, and proxy-aware price refresh (§8 / T6–T8 / TASK-14a, 14b).

use super::contract::{ErrorCode, OrchestrationError};
use super::pricing_table::PricingSnapshot;
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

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

#[path = "usage_cache_write.rs"]
pub(super) mod cache_write;
use cache_write::{Basis, Writes};

#[path = "usage_calendar.rs"]
mod calendar;
#[path = "usage_summary.rs"]
mod summary;
pub use calendar::UsageCalendar;
pub use summary::UsageSummaryReport;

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
        // Provider live events carry an aggregate, despite the legacy column name.
        let basis = if input.source_kind == "realtime_provisional" && input.cache_write_1h == 0 {
            Basis::Total
        } else {
            Basis::Reported
        };
        self.upsert_measured_usage(input, basis, now)
    }

    pub(super) fn upsert_measured_usage(
        &mut self,
        input: &CanonicalUsageInput,
        basis: Basis,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| s.upsert_measured_usage(input, basis, now));
        }
        let mut writes = Writes::checked(input.cache_write_5m, input.cache_write_1h, basis)?;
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
            let prior: (String, Option<String>, i64, String, Option<i64>, String) = self.conn.query_row(
                "SELECT model,pricing_version,observed_at_ms,price_quality,pricing_window_id,cache_write_basis FROM usage_records WHERE record_key=?1",
                [key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?,r.get(5)?)),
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

        let previous_ids = existing.as_ref().map(|row| (row.10.clone(), row.9.clone()));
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
            let old = prior_pricing
                .as_ref()
                .and_then(|p| Basis::read(&p.5))
                .ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.invalidPricing",
                    )
                })?;
            let before = Writes::checked(ecw5 as u64, ecw1h as u64, old)?;
            if (eq == "confirmed"
                && input.source_kind == "claude_jsonl"
                && input.correction_reason.is_none())
                || (eq != "confirmed" && input.usage_quality != "confirmed")
            {
                writes = before.cumulative(writes);
            } else if input.usage_quality != "confirmed" {
                writes = before;
            }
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
                writes.short,
                writes.long,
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
        let effective_dispatch_id = self.resolve_usage_owner(
            input,
            effective_dispatch_id.as_deref(),
            effective_request_id.as_deref(),
            effective_turn_id.as_deref(),
            previous_ids.as_ref(),
        )?;

        // Preserve the canonical version and observation timestamp when
        // repricing corrected token counts. An old, unknown version cannot be
        // silently replaced by the currently configured price table.
        let snapshot: Option<PricingSnapshot> = match &prior_pricing {
            Some((_, version, _, _, window, _)) => version
                .as_deref()
                .and_then(|v| self.pricing_snapshot_for_observation(v, *window)),
            None => Some(self.latest_pricing_snapshot()),
        };
        let observed_at = prior_pricing
            .as_ref()
            .map_or(input.observed_at_ms, |prior| prior.2);
        let prior_quality = prior_pricing.as_ref().map(|prior| prior.3.as_str());
        let pricing_ver = match &prior_pricing {
            Some((_, version, _, _, _, _)) => version.clone(),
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
        let estimate = snapshot.as_ref().and_then(|s| {
            s.estimate(&input.model, counts, writes.basis)
                .map(|est| (s, est))
        });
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
                    pricing_version, observed_at_ms, correction_reason, updated_at_ms, pricing_window_id, cache_write_basis
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26)
                 ON CONFLICT(record_key) DO UPDATE SET
                    source_kind = CASE WHEN excluded.usage_quality = 'confirmed' THEN excluded.source_kind ELSE usage_records.source_kind END,
                    dispatch_id = COALESCE(excluded.dispatch_id, usage_records.dispatch_id),
                    turn_id = COALESCE(excluded.turn_id, usage_records.turn_id),
                    request_id = COALESCE(excluded.request_id, usage_records.request_id),
                    input_tokens = excluded.input_tokens,
                    cache_read_tokens = excluded.cache_read_tokens,
                    cache_write_5m_tokens = excluded.cache_write_5m_tokens,
                    cache_write_1h_tokens = excluded.cache_write_1h_tokens,
                    cache_write_basis = excluded.cache_write_basis,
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
                    writes.basis.name(),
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
}

#[cfg(test)]
#[path = "usage_cache_tests.rs"]
mod cache_tests;

#[cfg(test)]
#[path = "usage_calendar_tests.rs"]
mod calendar_tests;
