//! Project token and cost evidence for one consistent time and source
//! window. Reject damaged rows instead of losing them in aggregation.
use super::{
    OrchestrationError, OrchestrationStore, UsageCalendar,
    cache_write::{Basis, Writes},
    calendar::{Window, invalid},
    messages::{Measurement, MessagesCoverage, Profile},
    provenance::counter,
    store_err,
};
use crate::orchestration::{
    contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationRequest},
    domain_auth, pricing_authority,
    pricing_table::ReferenceCost,
    usage::format_nano_usd_4dp,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Counts describe the stored dispatch links, independently of metering
/// quality and signed settlement. Reasoning is included once in output.
#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DispatchAttribution {
    pub generation: String,
    pub linked_records: u64,
    pub linked_tokens: u64,
    pub unassigned_records: u64,
    pub unassigned_tokens: u64,
    pub disputed_records: u64,
    pub disputed_tokens: u64,
}

impl DispatchAttribution {
    fn record(&mut self, state: i64, tokens: u64) -> Result<(), OrchestrationError> {
        let (rows, total) = match state {
            0 => (&mut self.unassigned_records, &mut self.unassigned_tokens),
            1 => (&mut self.linked_records, &mut self.linked_tokens),
            2 => (&mut self.disputed_records, &mut self.disputed_tokens),
            _ => return Err(invalid()),
        };
        *rows = sum(*rows, 1)?;
        *total = sum(*total, tokens)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageSummaryReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar: Option<UsageCalendar>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch_attribution: Option<DispatchAttribution>,
    #[serde(default)]
    pub estimated_records: usize,
    #[serde(default)]
    pub reported_records: usize,
    #[serde(default)]
    pub fallback_records: usize,
    #[serde(default)]
    pub total_cache_write_one_hour: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub messages_coverage: Option<MessagesCoverage>,
    pub total_cache_write_unclassified: u64,
    pub cache_write_conflict_records: u64,
    pub cache_write_price_gap_records: usize,
    #[serde(default)]
    pub messages_price_gap_records: usize,
    #[serde(default)]
    pub responses_price_gap_records: usize,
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
    #[serde(default)]
    pub codex_baselines: usize,
    #[serde(default)]
    pub codex_conflicts: usize,
    #[serde(default)]
    pub codex_snapshots: usize,
    pub advisor_record_count: usize,
    pub daily_buckets: Vec<Value>,
    pub by_model: Vec<Value>,
    pub by_source: Vec<Value>,
}

fn amount(raw: Option<&str>) -> Result<Option<u128>, OrchestrationError> {
    raw.map(|value| {
        let parsed = value.parse::<u128>().map_err(|_| invalid())?;
        if parsed.to_string() != value {
            return Err(invalid());
        }
        Ok(parsed)
    })
    .transpose()
}

fn sum(a: u64, b: u64) -> Result<u64, OrchestrationError> {
    a.checked_add(b).ok_or_else(invalid)
}

impl OrchestrationStore {
    /// Compatibility path for a fixed offset and absolute endpoints.
    pub fn query_usage_summary(
        &self,
        from_ms: Option<i64>,
        to_ms: Option<i64>,
        source_filter: Option<&str>,
        tz_offset_minutes: i32,
        now: i64,
    ) -> Result<UsageSummaryReport, OrchestrationError> {
        let range = Window::fixed(from_ms, to_ms, source_filter, tz_offset_minutes)?;
        self.summarize_usage(range, now, false)
    }

    pub(in crate::orchestration) fn usage_summary_wire(
        &self,
        actor: &AuthenticatedPrincipal,
        req: &OrchestrationRequest,
        locked: bool,
        now: i64,
    ) -> Result<UsageSummaryReport, OrchestrationError> {
        if req.requests_usage_attribution() {
            if locked {
                return Err(OrchestrationError::new(
                    ErrorCode::VaultLocked,
                    false,
                    "orch.error.vaultLocked",
                ));
            }
            if !domain_auth::is_desktop_human(actor)
                || actor.channel != "desktop:main"
                || actor.audience != "taomni.orchestration.desktop"
                || self.conn.is_readonly("main").unwrap_or(true)
            {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.humanRequired",
                ));
            }
        }
        self.usage_summary_for(&req.params, now)
    }

    pub(in crate::orchestration) fn usage_summary_for(
        &self,
        params: &Value,
        now: i64,
    ) -> Result<UsageSummaryReport, OrchestrationError> {
        if params.get("dispatchAttribution").is_none() {
            return self.summarize_usage(Window::parse(params, now)?, now, false);
        }
        let mut calendar = params.clone();
        let object = calendar.as_object_mut().ok_or_else(invalid)?;
        if object.remove("dispatchAttribution") != Some(Value::Bool(true))
            || self.generation().is_empty()
            || object.remove("generation").as_ref().and_then(Value::as_str)
                != Some(self.generation())
        {
            return Err(invalid());
        }
        let range = Window::parse(&calendar, now)?;
        if range.calendar.is_none() {
            return Err(invalid());
        }
        self.summarize_usage(range, now, true)
    }

    fn summarize_usage(
        &self,
        range: Window,
        now: i64,
        include_attribution: bool,
    ) -> Result<UsageSummaryReport, OrchestrationError> {
        let snapshot = self.latest_pricing_snapshot();
        let pricing_stale = !snapshot.valid_at(now);
        let pricing_unverified = !snapshot.is_verified();
        let pricing_version = snapshot.version;
        let schema_version: i32 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| store_err("read pricing provenance schema", e))?;
        let messages_columns = if schema_version >= 39 {
            "messages_tier,messages_speed,messages_thinking_at"
        } else {
            "NULL,NULL,NULL"
        };
        let basis_column = if schema_version >= 37 {
            "cache_write_basis"
        } else {
            "'legacy'"
        };
        let pricing_window_column = if schema_version >= 16 {
            "pricing_window_id"
        } else {
            "NULL"
        };
        let mut dispatch_attribution = include_attribution.then(|| DispatchAttribution {
            generation: self.generation().to_owned(),
            ..Default::default()
        });
        let dispatch_state = if dispatch_attribution.is_some() {
            let disputed = Self::disputed_usage_sql();
            format!("CASE WHEN u.dispatch_id IS NULL THEN 0 WHEN ({disputed}) THEN 2 ELSE 1 END")
        } else {
            "0".to_owned()
        };
        // A response can arrive before or after a summary event, in a
        // different file or outside this calendar range. Resolve its
        // precedence against the ledger before applying source filters.
        let snapshot_peer = "p.provider_instance=u.provider_instance
            AND p.account_scope=u.account_scope AND p.session_id=u.session_id
            AND p.category=u.category AND p.turn_id=u.turn_id";
        let visible = format!("u.usage_quality!='snapshot' OR NOT EXISTS(
            SELECT 1 FROM usage_records p WHERE {snapshot_peer}
             AND ((p.source_kind='codex_jsonl' AND p.usage_quality='confirmed' AND p.request_id IS NOT NULL)
               OR p.source_kind='realtime_provisional'))");
        // The last 21 characters are a separator and the event ordinal.
        // Two files claiming the same anonymous turn cannot prove which
        // increments coincide. Keep both as conflicts until corroborated.
        let quality=format!("CASE WHEN u.usage_quality='snapshot' AND EXISTS(
            SELECT 1 FROM usage_records p WHERE {snapshot_peer} AND p.usage_quality='snapshot'
            AND substr(p.record_key,1,length(p.record_key)-21)!=substr(u.record_key,1,length(u.record_key)-21))
            THEN 'ambiguous' ELSE u.usage_quality END");
        let mut stmt = self
            .conn
            .prepare(
                &format!("SELECT CASE WHEN price_quality='missing_model' THEN 'unknown' ELSE model END,
                        source_kind, category, input_tokens, cache_read_tokens,
                        cache_write_5m_tokens, cache_write_1h_tokens, output_tokens,
                        reasoning_tokens, {quality}, price_quality, reported_cost_nano,
                        estimated_cost_nano, observed_at_ms, pricing_version, {pricing_window_column},
                        {dispatch_state}, {basis_column}, {messages_columns}
                 FROM usage_records u
                 WHERE (?1 IS NULL OR observed_at_ms >= ?1)
                   AND (?2 IS NULL OR observed_at_ms <= ?2)
                   AND (?3 IS NULL OR source_kind = ?3) AND ({visible})
                 ORDER BY observed_at_ms ASC"),
            )
            .map_err(|e| store_err("query usage summary failed", e))?;

        let mut total_in = 0u64;
        let mut total_cr = 0u64;
        let mut total_cw = 0u64;
        let mut one_hour = 0u64;
        let mut unclassified = 0u64;
        let mut conflicts = 0u64;
        let mut estimated_records = 0;
        let mut reported_records = 0;
        let mut fallback_records = 0;
        let mut total_out = 0u64;
        let mut total_reas = 0u64;
        let mut messages = MessagesCoverage::default();
        let mut est_nano_sum = 0u128;
        let mut rep_nano_sum = 0u128;
        let mut pricing_gap_count = 0usize;
        let mut cache_write_price_gap_records = 0usize;
        let mut messages_price_gap_records = 0usize;
        let mut responses_price_gap_records = 0usize;
        let mut ambiguous_count = 0usize;
        let mut codex_baselines = 0usize;
        let mut codex_conflicts = 0usize;
        let mut codex_snapshots = 0usize;
        let mut advisor_count = 0usize;

        let mut daily: BTreeMap<String, ([u64; 6], u128)> = BTreeMap::new();
        let mut by_model: BTreeMap<String, (u64, u128, usize, usize)> = BTreeMap::new();
        let mut by_source: BTreeMap<String, (u64, usize)> = BTreeMap::new();

        let rows = stmt
            .query_map(params![range.from, range.to, range.source], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    counter(r, 3)?,
                    counter(r, 4)?,
                    counter(r, 5)?,
                    counter(r, 6)?,
                    counter(r, 7)?,
                    counter(r, 8)?,
                    r.get::<_, String>(9)?,
                    r.get::<_, String>(10)?,
                    r.get::<_, Option<String>>(11)?,
                    r.get::<_, Option<String>>(12)?,
                    r.get::<_, i64>(13)?,
                    r.get::<_, Option<String>>(14)?,
                    r.get::<_, Option<i64>>(15)?,
                    r.get::<_, i64>(16)?,
                    r.get::<_, String>(17)?,
                    Profile {
                        tier: r.get(18)?,
                        speed: r.get(19)?,
                        thinking_at: r.get(20)?,
                    },
                ))
            })
            .map_err(|e| store_err("iterate usage rows failed", e))?;

        // Reuse only the immediately preceding provisional price table in this
        // query. Operator tables can be large and may span thousands of rows.
        let mut provisional: Option<super::PricingSnapshot> = None;
        for row in rows {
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
                dispatch_state,
                evidence,
                profile,
            ) = row.map_err(|e| store_err("read usage counters", e))?;
            // Legacy counter resets retained the entire second total. Keep
            // that row for audit but project no tokens, cost or valid link.
            let excluded =
                source == "codex_jsonl" && matches!(u_qual.as_str(), "ambiguous" | "unallocated");
            codex_baselines += usize::from(excluded && u_qual == "unallocated");
            codex_conflicts += usize::from(excluded && u_qual == "ambiguous");
            let snapshot = source == "codex_jsonl" && u_qual == "snapshot";
            codex_snapshots += usize::from(snapshot);
            let (nc_in, cr, cw5, cw1h, out_t, reas) = if excluded {
                (0, 0, 0, 0, 0, 0)
            } else {
                (nc_in, cr, cw5, cw1h, out_t, reas)
            };
            let reas = messages.record(profile, &source, out_t, reas)?;
            let cw = sum(cw5, cw1h)?;
            // Reasoning is already included in output.
            let row_tokens = sum(sum(nc_in, cr)?, sum(cw, out_t)?)?;
            if let Some(attribution) = dispatch_attribution.as_mut() {
                attribution.record(dispatch_state, row_tokens)?;
            }
            total_in = sum(total_in, nc_in)?;
            total_cr = sum(total_cr, cr)?;
            total_cw = sum(total_cw, cw)?;
            let basis = Basis::read(&evidence).ok_or_else(invalid)?;
            Writes::checked(cw5, cw1h, basis)?;
            if basis == Basis::Reported {
                one_hour = sum(one_hour, cw1h)?;
            } else {
                unclassified = sum(unclassified, cw)?;
                if basis == Basis::Conflict {
                    conflicts = sum(conflicts, 1)?;
                }
            }
            total_out = sum(total_out, out_t)?;
            total_reas = sum(total_reas, reas)?;

            if u_qual == "ambiguous" {
                ambiguous_count += 1;
            }
            if cat == "advisor" {
                advisor_count += 1;
            }
            let counts = [nc_in, cr, cw5, cw1h, out_t, reas];
            let measurement = Measurement { basis, profile };
            let reference = version
                .as_deref()
                .filter(|_| !excluded && !snapshot && p_qual != "missing_model")
                .and_then(|version| {
                    self.reference_cost_at(version, pricing_window, &model, ts, counts, measurement)
                });
            let missing_lifetime = matches!(reference, Some(ReferenceCost::RequiresLifetime));
            let missing_service = matches!(reference, Some(ReferenceCost::RequiresService));
            cache_write_price_gap_records += usize::from(missing_lifetime);
            messages_price_gap_records += usize::from(missing_service);
            let missing_response = matches!(reference, Some(ReferenceCost::RequiresResponse));
            responses_price_gap_records += usize::from(missing_response && source == "codex_jsonl");
            let reference = reference.and_then(|cost| cost.amount());
            let priced = matches!(p_qual.as_str(), "priced" | "estimated_fallback");
            // A previously priced amount needs its own exact reference, even
            // if a different issuer window is still trusted. A correction
            // can label a signed row unverified after a key change. Recompute
            // stale and family estimates against their retained signed window
            // before including them as estimates with a price gap.
            let estimate = amount(est.as_deref())?.filter(|v| {
                if excluded || snapshot || missing_lifetime || missing_service || missing_response {
                    return false;
                }
                if priced {
                    return reference == Some(*v);
                }
                if !matches!(p_qual.as_str(), "unverified_price" | "stale_price") {
                    return false;
                }
                if let Some(cost) = reference {
                    return cost == *v;
                }
                let Some(version) = version.as_deref() else {
                    return false;
                };
                if provisional
                    .as_ref()
                    .is_none_or(|p| p.version != version || p.window_id != pricing_window)
                {
                    provisional = self.pricing_snapshot_for_observation(version, pricing_window);
                }
                provisional
                    .as_ref()
                    .filter(|p| !pricing_authority::signed(version) || p.is_verified())
                    .and_then(|original| original.estimate(&model, counts, measurement))
                    .is_some_and(|cost| cost.total_nano_usd == *v)
            });
            let reported = amount(rep.as_deref())?.filter(|_| !excluded && !snapshot);
            let pricing_gap = !priced || estimate.is_none() || estimate != reference;
            pricing_gap_count += usize::from(pricing_gap);
            estimated_records += usize::from(estimate.is_some());
            reported_records += usize::from(reported.is_some());
            fallback_records += usize::from(estimate.is_some() && p_qual == "estimated_fallback");
            let est_val = estimate.unwrap_or(0);
            est_nano_sum = est_nano_sum.checked_add(est_val).ok_or_else(invalid)?;
            rep_nano_sum = rep_nano_sum
                .checked_add(reported.unwrap_or(0))
                .ok_or_else(invalid)?;

            let day_key = range.day(ts)?;
            let d_entry = daily.entry(day_key).or_insert(([0; 6], 0));
            for (total, value) in d_entry
                .0
                .iter_mut()
                .zip([nc_in, cr, cw, out_t, reas, row_tokens])
            {
                *total = sum(*total, value)?;
            }
            d_entry.1 = d_entry.1.checked_add(est_val).ok_or_else(invalid)?;

            let m_entry = by_model.entry(model).or_insert((0, 0, 0, 0));
            m_entry.0 = sum(m_entry.0, row_tokens)?;
            m_entry.1 = m_entry.1.checked_add(est_val).ok_or_else(invalid)?;
            m_entry.2 += 1;
            m_entry.3 += usize::from(pricing_gap);

            let s_entry = by_source.entry(source).or_insert((0, 0));
            s_entry.0 = sum(s_entry.0, row_tokens)?;
            s_entry.1 += 1;
        }

        let total_tokens = sum(sum(total_in, total_cr)?, sum(total_cw, total_out)?)?;

        Ok(UsageSummaryReport {
            dispatch_attribution,
            calendar:range.calendar, estimated_records,reported_records,fallback_records,
            total_cache_write_one_hour:one_hour,
            total_cache_write_unclassified:unclassified,
            cache_write_conflict_records:conflicts,
            timezone_offset_minutes:range.offset,
            pricing_version,
            pricing_stale,
            pricing_unverified,
            total_non_cached_input: total_in,
            total_cache_read: total_cr,
            total_cache_write: total_cw,
            total_output: total_out,
            total_reasoning: total_reas,
            messages_coverage:by_source.contains_key("claude_jsonl").then_some(messages),
            total_tokens,
            known_estimated_nano_usd: est_nano_sum.to_string(),
            known_estimated_display_usd: format_nano_usd_4dp(est_nano_sum),
            known_reported_nano_usd: rep_nano_sum.to_string(),
            known_reported_display_usd: format_nano_usd_4dp(rep_nano_sum),
            pricing_gap_count,
            cache_write_price_gap_records,
            messages_price_gap_records,
            responses_price_gap_records,
            ambiguous_count,
            codex_baselines,
            codex_conflicts,
            codex_snapshots,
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
