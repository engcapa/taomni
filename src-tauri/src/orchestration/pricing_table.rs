//! Bounded API-equivalent estimates; operator endpoints are not billed-account authority.
use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use super::usage::{CostEstimate, ModelPriceRate, TokenUsage, calculate_cost};
use rusqlite::{OptionalExtension, params};
use std::collections::BTreeSet;

pub const DEFAULT_PRICING_VERSION: &str = "taomni-builtin-2026-12-25";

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

pub(super) const MAX_PRICING_BYTES: usize = 2 * 1024 * 1024;
const MAX_MODELS: usize = 4096;
// USD 1/token (USD 1M/1M tokens) is the maximum supported rate representation.
// Checked arithmetic remains mandatory even when persisted data predates validation.
const MAX_NANO_PER_TOKEN: u128 = 1_000_000_000;
// 2026-12-26T00:00:00Z, 24h after the date of the built-in reference snapshot.
// Copying or reopening a bundled table does not refresh its pricing provenance.
pub(super) const BUILTIN_PRICE_EXPIRY_MS: i64 = 1_798_243_200_000;
pub const PRICING_TTL_MS: i64 = 24 * 3600 * 1000;
pub(super) const BUILTIN_PRICE_EFFECTIVE_MS: i64 = BUILTIN_PRICE_EXPIRY_MS - PRICING_TTL_MS;

fn invalid() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidPricing")
}
fn identifier(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value == value.trim()
        && !value.chars().any(|c| c.is_control() || c.is_whitespace())
}

pub(super) fn normalize(
    version: &str,
    rates: &[ModelPriceRate],
) -> Result<Vec<ModelPriceRate>, OrchestrationError> {
    if !identifier(version, 128) || rates.is_empty() || rates.len() > MAX_MODELS {
        return Err(invalid());
    }
    let mut seen = BTreeSet::new();
    for rate in rates {
        if rate.pricing_version != version
            || !identifier(&rate.model_id, 256)
            || rate.currency != "USD"
            || !seen.insert(rate.model_id.to_ascii_lowercase())
            || [
                Some(rate.input_nano_per_token),
                rate.cache_read_nano_per_token,
                rate.cache_write_nano_per_token,
                Some(rate.output_nano_per_token),
            ]
            .into_iter()
            .flatten()
            .any(|n| n > MAX_NANO_PER_TOKEN)
        {
            return Err(invalid());
        }
    }
    let mut sorted = rates.to_vec();
    sorted.sort_by_key(|r| r.model_id.to_ascii_lowercase());
    // Built-in identity is reserved: a custom endpoint cannot claim it with different prices.
    if version == DEFAULT_PRICING_VERSION {
        let mut builtin = default_pricing_rates();
        builtin.sort_by_key(|r| r.model_id.to_ascii_lowercase());
        if sorted != builtin {
            return Err(invalid());
        }
    }
    Ok(sorted)
}

pub(super) fn parse_response(body: &[u8]) -> Result<Vec<ModelPriceRate>, OrchestrationError> {
    if body.len() > MAX_PRICING_BYTES {
        return Err(invalid());
    }
    let rows: Vec<ModelPriceRate> = serde_json::from_slice(body).map_err(|_| invalid())?;
    normalize(
        rows.first().ok_or_else(invalid)?.pricing_version.as_str(),
        &rows,
    )
}

/// Validated custom endpoint data is useful for display estimates, but cannot
/// be promoted to an independently verified reference or provider invoice.
pub(super) fn is_reference(version: &str, rates: &[ModelPriceRate]) -> bool {
    if version == DEFAULT_PRICING_VERSION {
        return normalize(version, rates).is_ok();
    }
    #[cfg(test)]
    if version == TEST_REFERENCE_VERSION {
        let mut expected = test_reference_rates();
        expected.sort_by_key(|r| r.model_id.to_ascii_lowercase());
        return normalize(version, rates).is_ok_and(|actual| actual == expected);
    }
    false
}

#[cfg(test)]
pub(super) const TEST_REFERENCE_VERSION: &str = "synthetic-test-reference";
#[cfg(test)]
pub(super) fn test_reference_rates() -> Vec<ModelPriceRate> {
    // Actor regression fixtures use real clocks. Their synthetic price source
    // is explicitly installed for the test rather than pretending the dated
    // bundled snapshot never expires. No production code accepts this source.
    let mut rates = default_pricing_rates();
    let mut fixture_alias = rates[0].clone();
    fixture_alias.model_id = "claude-sonnet-4-5".into();
    rates.push(fixture_alias);
    for rate in &mut rates {
        rate.pricing_version = TEST_REFERENCE_VERSION.into();
    }
    rates
}

/// Historical pricing is bound to the canonical row's first observation time and
/// immutable version, never the time of a later correction or attribution backfill.
pub(super) struct PricingSnapshot {
    pub version: String,
    pub rates: Vec<ModelPriceRate>,
    valid_from: i64,
    valid_until: i64,
}

impl PricingSnapshot {
    fn builtin() -> Self {
        Self {
            version: DEFAULT_PRICING_VERSION.into(),
            rates: default_pricing_rates(),
            valid_from: BUILTIN_PRICE_EFFECTIVE_MS,
            valid_until: BUILTIN_PRICE_EXPIRY_MS,
        }
    }

    fn decode(version: String, fetched: i64, expiry: i64, raw: String) -> Option<Self> {
        if raw.len() > MAX_PRICING_BYTES {
            return None;
        }
        let rates = normalize(
            &version,
            &serde_json::from_str::<Vec<ModelPriceRate>>(&raw).ok()?,
        )
        .ok()?;
        let (valid_from, valid_until) = if version == DEFAULT_PRICING_VERSION {
            (
                BUILTIN_PRICE_EFFECTIVE_MS,
                BUILTIN_PRICE_EXPIRY_MS.min(expiry),
            )
        } else {
            (fetched, expiry.min(fetched.checked_add(PRICING_TTL_MS)?))
        };
        Some(Self {
            version,
            rates,
            valid_from,
            valid_until,
        })
    }

    pub(super) fn valid_at(&self, observed_at: i64) -> bool {
        (self.valid_from..self.valid_until).contains(&observed_at)
    }

    fn exact_rate(&self, model: &str) -> Option<&ModelPriceRate> {
        self.rates
            .iter()
            .find(|r| r.model_id.eq_ignore_ascii_case(model))
    }

    pub(super) fn reference_rate_at(
        &self,
        model: &str,
        observed_at: i64,
    ) -> Option<&ModelPriceRate> {
        if self.valid_at(observed_at) && is_reference(&self.version, &self.rates) {
            return self.exact_rate(model);
        }
        None
    }

    pub(super) fn estimate(&self, model: &str, counts: [u64; 6]) -> Option<CostEstimate> {
        let lower = model.to_ascii_lowercase();
        let rate = self
            .rates
            .iter()
            .filter(|r| {
                let key = r.model_id.to_ascii_lowercase();
                lower == key
                    || lower
                        .strip_prefix(&key)
                        .is_some_and(|suffix| suffix.starts_with('-'))
            })
            .max_by_key(|r| r.model_id.len())?;
        cost_from_channels(rate, counts)
    }
}

/// Canonical storage keeps non-cached, cache read, each cache-write tier,
/// output and reasoning channels distinct. Unknown/malformed sums are not zero.
pub(super) fn cost_from_channels(rate: &ModelPriceRate, counts: [u64; 6]) -> Option<CostEstimate> {
    let [nc_in, c_read, cw_5m, cw_1h, out_tok, reas_tok] = counts;
    if reas_tok > out_tok {
        return None;
    }
    calculate_cost(
        &TokenUsage {
            input_tokens: nc_in.checked_add(c_read)?,
            cached_input_tokens: c_read,
            cache_write_tokens: cw_5m.checked_add(cw_1h)?,
            output_tokens: out_tok,
            reasoning_output_tokens: reas_tok,
        },
        rate,
    )
}

impl OrchestrationStore {
    pub fn save_pricing_table(
        &mut self,
        version: &str,
        rates: &[ModelPriceRate],
        fetched_at_ms: i64,
    ) -> Result<(), OrchestrationError> {
        let rates = normalize(version, rates)?;
        let raw = serde_json::to_string(&rates).map_err(|_| invalid())?;
        if raw.len() > MAX_PRICING_BYTES || fetched_at_ms < 0 {
            return Err(invalid());
        }
        let previous: Option<String> = self
            .conn
            .query_row(
                "SELECT rates_json FROM usage_pricing_table WHERE pricing_version=?1",
                [version],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("check pricing version", e))?;
        if previous.is_some_and(|old| {
            old.len() > MAX_PRICING_BYTES
                || serde_json::from_str::<Vec<ModelPriceRate>>(&old)
                    .ok()
                    .and_then(|old| normalize(version, &old).ok())
                    .as_ref()
                    != Some(&rates)
        }) {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.invalidPricing",
            ));
        }
        let stale_after = if version == DEFAULT_PRICING_VERSION {
            BUILTIN_PRICE_EXPIRY_MS
        } else {
            fetched_at_ms
                .checked_add(PRICING_TTL_MS)
                .ok_or_else(invalid)?
        };
        self.conn.execute(
            "INSERT INTO usage_pricing_table(pricing_version, fetched_at_ms, stale_after_ms, rates_json)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(pricing_version) DO UPDATE SET
               fetched_at_ms = excluded.fetched_at_ms,
               stale_after_ms = excluded.stale_after_ms,
               rates_json = excluded.rates_json
             WHERE excluded.fetched_at_ms >= usage_pricing_table.fetched_at_ms",
            params![version, fetched_at_ms, stale_after, raw],
        ).map_err(|e| store_err("save pricing table failed", e))?;
        Ok(())
    }

    pub(super) fn latest_pricing_snapshot(&self) -> PricingSnapshot {
        let row = self.conn.query_row(
            "SELECT pricing_version,fetched_at_ms,stale_after_ms,rates_json FROM usage_pricing_table
             ORDER BY fetched_at_ms DESC, pricing_version DESC LIMIT 1",
            [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        ).optional();
        match row {
            Ok(None) => PricingSnapshot::builtin(),
            Ok(Some((version, fetched, expiry, raw))) => {
                PricingSnapshot::decode(version, fetched, expiry, raw)
                    .unwrap_or_else(|| Self::unavailable_pricing_snapshot())
            }
            Err(_) => Self::unavailable_pricing_snapshot(),
        }
    }

    fn unavailable_pricing_snapshot() -> PricingSnapshot {
        let mut fallback = PricingSnapshot::builtin();
        // A malformed stored table must not silently promote a fallback estimate.
        fallback.valid_until = fallback.valid_from;
        fallback
    }

    pub fn load_latest_pricing(&self, now: i64) -> (String, bool, Vec<ModelPriceRate>) {
        let snapshot = self.latest_pricing_snapshot();
        let stale = !snapshot.valid_at(now);
        (snapshot.version, stale, snapshot.rates)
    }

    pub(super) fn pricing_snapshot_for_version(&self, version: &str) -> Option<PricingSnapshot> {
        let row = self.conn.query_row(
            "SELECT fetched_at_ms,stale_after_ms,rates_json FROM usage_pricing_table WHERE pricing_version=?1",
            [version], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        ).optional().ok()?;
        match row {
            Some((fetched, expiry, raw)) => {
                PricingSnapshot::decode(version.into(), fetched, expiry, raw)
            }
            None if version == DEFAULT_PRICING_VERSION => Some(PricingSnapshot::builtin()),
            None => None,
        }
    }

    /// Settlement does not trust legacy price_quality or a mismatched stored estimate;
    /// independently verify the exact model, snapshot interval and fixed-point cost.
    pub(super) fn reference_cost_at(
        &self,
        version: &str,
        model: &str,
        observed_at: i64,
        counts: [u64; 6],
    ) -> Option<u128> {
        // Operator tables can never supply settlement costs, and may be large.
        // Avoid loading/parsing a custom table for every historic ledger row.
        let known_reference = version == DEFAULT_PRICING_VERSION;
        #[cfg(test)]
        let known_reference = known_reference || version == TEST_REFERENCE_VERSION;
        if !known_reference {
            return None;
        }
        let snapshot = self.pricing_snapshot_for_version(version)?;
        let rate = snapshot.reference_rate_at(model, observed_at)?;
        Some(cost_from_channels(rate, counts)?.total_nano_usd)
    }
}
