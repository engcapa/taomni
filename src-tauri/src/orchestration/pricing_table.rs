//! Bounded API-equivalent estimates; operator endpoints are not billed-account authority.
use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use super::usage::{CostEstimate, ModelPriceRate, TokenUsage, calculate_with_lifetimes};
use super::usage_ledger::cache_write::{Basis, Writes};
use super::usage_ledger::messages::Measurement;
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
            cache_write_by_lifetime: None,
            messages_by_service: None,
            responses_by_service: None,
            output_nano_per_token: 15_000,
        },
        ModelPriceRate {
            model_id: "claude-opus-4".into(),
            pricing_version: DEFAULT_PRICING_VERSION.into(),
            currency: "USD".into(),
            input_nano_per_token: 15_000,
            cache_read_nano_per_token: Some(1_500),
            cache_write_nano_per_token: Some(18_750),
            cache_write_by_lifetime: None,
            messages_by_service: None,
            responses_by_service: None,
            output_nano_per_token: 75_000,
        },
        ModelPriceRate {
            model_id: "gpt-5-codex".into(),
            pricing_version: DEFAULT_PRICING_VERSION.into(),
            currency: "USD".into(),
            input_nano_per_token: 1_250,
            cache_read_nano_per_token: Some(125),
            cache_write_nano_per_token: None,
            cache_write_by_lifetime: None,
            messages_by_service: None,
            responses_by_service: None,
            output_nano_per_token: 10_000,
        },
        ModelPriceRate {
            model_id: "gemini-2.5-pro".into(),
            pricing_version: DEFAULT_PRICING_VERSION.into(),
            currency: "USD".into(),
            input_nano_per_token: 1_250,
            cache_read_nano_per_token: Some(310),
            cache_write_nano_per_token: None,
            cache_write_by_lifetime: None,
            messages_by_service: None,
            responses_by_service: None,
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
            || !rate.valid_service_rates(
                super::pricing_authority::signed(version),
                MAX_NANO_PER_TOKEN,
            )
            || rate.cache_write_by_lifetime.is_some_and(|split| {
                !super::pricing_authority::signed(version)
                    || rate.cache_write_nano_per_token.is_some()
                    || split.five_minute_nano_per_token > MAX_NANO_PER_TOKEN
                    || split.one_hour_nano_per_token > MAX_NANO_PER_TOKEN
            })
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
    if rows
        .iter()
        .any(|row| row.uses_lifetimes() || row.per_service())
    {
        return Err(invalid());
    }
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
    pub window_id: Option<i64>,
    verified: bool,
    valid_from: i64,
    valid_until: i64,
}

impl PricingSnapshot {
    fn builtin() -> Self {
        Self {
            version: DEFAULT_PRICING_VERSION.into(),
            rates: default_pricing_rates(),
            window_id: None,
            verified: true,
            valid_from: BUILTIN_PRICE_EFFECTIVE_MS,
            valid_until: BUILTIN_PRICE_EXPIRY_MS,
        }
    }

    fn decode(
        store: &OrchestrationStore,
        version: String,
        fetched: i64,
        expiry: i64,
        raw: String,
        window_id: Option<i64>,
    ) -> Option<Self> {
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
        let mut verified = is_reference(&version, &rates);
        let mut valid_until = valid_until;
        if window_id.is_some() && super::pricing_authority::signed(&version) {
            if let Some(expiry) = store.signed_expiry(&version, &rates, fetched) {
                verified = true;
                valid_until = valid_until.min(expiry);
            }
        }
        Some(Self {
            verified,
            version,
            rates,
            window_id,
            valid_from,
            valid_until,
        })
    }

    pub(super) fn is_verified(&self) -> bool {
        self.verified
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
        if self.valid_at(observed_at) && self.verified {
            return self.exact_rate(model);
        }
        None
    }

    pub(super) fn estimate(
        &self,
        model: &str,
        counts: [u64; 6],
        usage: impl Into<Measurement>,
    ) -> Option<CostEstimate> {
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
        if (rate.uses_lifetimes() || rate.per_service()) && !self.verified {
            return None;
        }
        let Measurement { basis, profile } = usage.into();
        // A model family prefix is insufficient evidence for a service contract.
        if rate.per_service() && !rate.model_id.eq_ignore_ascii_case(model) {
            return None;
        }
        let selected = rate.for_service(profile)?;
        cost_from_channels(&selected, counts, basis)
    }
}

/// Canonical storage keeps non-cached, cache read, each cache-write tier,
/// output and reasoning channels distinct. Unknown/malformed sums are not zero.
fn cost_from_channels(
    rate: &ModelPriceRate,
    counts: [u64; 6],
    basis: Basis,
) -> Option<CostEstimate> {
    let [nc_in, c_read, cw_5m, cw_1h, out_tok, reas_tok] = counts;
    if reas_tok > out_tok {
        return None;
    }
    let writes = Writes::checked(cw_5m, cw_1h, basis).ok()?;
    calculate_with_lifetimes(
        &TokenUsage {
            input_tokens: nc_in.checked_add(c_read)?,
            cached_input_tokens: c_read,
            cache_write_tokens: cw_5m.checked_add(cw_1h)?,
            output_tokens: out_tok,
            reasoning_output_tokens: reas_tok,
        },
        rate,
        (basis == Basis::Reported).then_some((writes.short, writes.long)),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReferenceCost {
    Amount(u128),
    RequiresLifetime,
    RequiresService,
    RequiresResponse,
}
impl ReferenceCost {
    pub(super) fn amount(self) -> Option<u128> {
        match self {
            Self::Amount(n) => Some(n),
            Self::RequiresLifetime | Self::RequiresService | Self::RequiresResponse => None,
        }
    }
}

impl OrchestrationStore {
    pub fn save_pricing_table(
        &mut self,
        version: &str,
        rates: &[ModelPriceRate],
        fetched_at_ms: i64,
    ) -> Result<(), OrchestrationError> {
        let current_signed: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM usage_pricing_current c
             JOIN usage_pricing_windows w ON w.id=c.window_id
             LEFT JOIN signed_price_receipts r ON r.pricing_version=w.pricing_version
             WHERE w.pricing_version GLOB 'signed:*' OR r.pricing_version IS NOT NULL)",
                [],
                |r| r.get(0),
            )
            .map_err(|e| store_err("check signed pricing pointer", e))?;
        if current_signed || super::pricing_authority::signed(version) {
            return Err(invalid());
        }
        self.persist_pricing(version, rates, fetched_at_ms, None)
    }

    pub(super) fn save_verified_pricing(
        &mut self,
        version: &str,
        rates: &[ModelPriceRate],
        fetched_at_ms: i64,
        expiry: i64,
    ) -> Result<(), OrchestrationError> {
        self.persist_pricing(version, rates, fetched_at_ms, Some(expiry))
    }

    fn persist_pricing(
        &mut self,
        version: &str,
        rates: &[ModelPriceRate],
        fetched_at_ms: i64,
        expiry: Option<i64>,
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
        let stale_after = if let Some(expiry) = expiry {
            expiry
        } else if version == DEFAULT_PRICING_VERSION {
            BUILTIN_PRICE_EXPIRY_MS
        } else {
            fetched_at_ms
                .checked_add(PRICING_TTL_MS)
                .ok_or_else(invalid)?
        };
        // The version and all observation windows are immutable. Update only
        // the current-refresh pointer, in the same transaction as insertion.
        let sp = self
            .conn
            .savepoint()
            .map_err(|e| store_err("begin pricing save", e))?;
        let current_fetched: Option<i64> = sp.query_row(
            "SELECT w.fetched_at_ms FROM usage_pricing_current c JOIN usage_pricing_windows w ON w.id=c.window_id WHERE c.singleton=1",
            [], |r| r.get(0),
        ).optional().map_err(|e| store_err("read current pricing time", e))?;
        if current_fetched.is_some_and(|current| fetched_at_ms < current) {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                true,
                "orch.error.pricingRefreshSuperseded",
            ));
        }
        sp.execute(
            "INSERT INTO usage_pricing_table(pricing_version, fetched_at_ms, stale_after_ms, rates_json)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(pricing_version) DO NOTHING",
            params![version, fetched_at_ms, stale_after, raw],
        ).map_err(|e| store_err("save pricing table failed", e))?;
        sp.execute(
            "INSERT INTO usage_pricing_windows(pricing_version,fetched_at_ms,stale_after_ms)
             VALUES (?1,?2,?3) ON CONFLICT(pricing_version,fetched_at_ms) DO NOTHING",
            params![version, fetched_at_ms, stale_after],
        )
        .map_err(|e| store_err("save pricing window", e))?;
        sp.execute(
            "INSERT INTO usage_pricing_current(singleton,window_id)
             SELECT 1,id FROM usage_pricing_windows
             WHERE pricing_version=?1 AND fetched_at_ms=?2
             ON CONFLICT(singleton) DO UPDATE SET window_id=excluded.window_id",
            params![version, fetched_at_ms],
        )
        .map_err(|e| store_err("update current pricing window", e))?;
        sp.commit()
            .map_err(|e| store_err("commit pricing save", e))?;
        Ok(())
    }

    pub(super) fn latest_pricing_snapshot(&self) -> PricingSnapshot {
        // A read-only legacy client can project the last known v14/v15
        // table; all writer stores migrate before admitting a mutation.
        if self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .is_ok_and(|version| version < 16)
        {
            return self.legacy_latest_pricing_snapshot();
        }
        let row = self
            .conn
            .query_row(
                "SELECT w.pricing_version,w.fetched_at_ms,w.stale_after_ms,t.rates_json,w.id
             FROM usage_pricing_current c JOIN usage_pricing_windows w ON w.id=c.window_id
             JOIN usage_pricing_table t ON t.pricing_version=w.pricing_version
             WHERE c.singleton=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional();
        match row {
            Ok(Some((version, fetched, expiry, raw, id))) => {
                PricingSnapshot::decode(self, version, fetched, expiry, raw, Some(id))
                    .unwrap_or_else(Self::unavailable_pricing_snapshot)
            }
            Ok(None)
                if self
                    .conn
                    .query_row(
                        "SELECT NOT EXISTS(SELECT 1 FROM usage_pricing_table)",
                        [],
                        |r| r.get::<_, bool>(0),
                    )
                    .unwrap_or(false) =>
            {
                PricingSnapshot::builtin()
            }
            _ => Self::unavailable_pricing_snapshot(),
        }
    }

    fn legacy_latest_pricing_snapshot(&self) -> PricingSnapshot {
        let row = self.conn.query_row(
            "SELECT pricing_version,fetched_at_ms,stale_after_ms,rates_json FROM usage_pricing_table
             ORDER BY fetched_at_ms DESC, pricing_version DESC LIMIT 1",
            [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        ).optional();
        match row {
            Ok(None) => PricingSnapshot::builtin(),
            Ok(Some((version, fetched, expiry, raw))) => {
                PricingSnapshot::decode(self, version, fetched, expiry, raw, None)
                    .unwrap_or_else(|| Self::unavailable_pricing_snapshot())
            }
            Err(_) => Self::unavailable_pricing_snapshot(),
        }
    }

    fn unavailable_pricing_snapshot() -> PricingSnapshot {
        let mut fallback = PricingSnapshot::builtin();
        // A malformed stored table must not silently promote a fallback estimate.
        fallback.verified = false;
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
                PricingSnapshot::decode(self, version.into(), fetched, expiry, raw, None)
            }
            None if version == DEFAULT_PRICING_VERSION => Some(PricingSnapshot::builtin()),
            None => None,
        }
    }

    /// Earlier schema versions bound only the version. New rows always bind
    /// the specific immutable observation window when one exists; never fall
    /// back to the latest refresh when an explicit window is missing.
    pub(super) fn pricing_snapshot_for_observation(
        &self,
        version: &str,
        window_id: Option<i64>,
    ) -> Option<PricingSnapshot> {
        let Some(id) = window_id else {
            return self.pricing_snapshot_for_version(version);
        };
        let (fetched, expiry, raw) = self
            .conn
            .query_row(
                "SELECT w.fetched_at_ms,w.stale_after_ms,t.rates_json
             FROM usage_pricing_windows w JOIN usage_pricing_table t
               ON t.pricing_version=w.pricing_version
             WHERE w.id=?1 AND w.pricing_version=?2",
                params![id, version],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .ok()??;
        PricingSnapshot::decode(self, version.into(), fetched, expiry, raw, Some(id))
    }

    /// Settlement does not trust legacy price_quality or a mismatched stored estimate;
    /// independently verify the exact model, snapshot interval and fixed-point cost.
    pub(super) fn reference_cost_at(
        &self,
        version: &str,
        window_id: Option<i64>,
        model: &str,
        observed_at: i64,
        counts: [u64; 6],
        usage: impl Into<Measurement>,
    ) -> Option<ReferenceCost> {
        // Operator tables can never supply settlement costs, and may be large.
        // Avoid loading/parsing a custom table for every historic ledger row.
        let known_reference =
            version == DEFAULT_PRICING_VERSION || super::pricing_authority::signed(version);
        #[cfg(test)]
        let known_reference = known_reference || version == TEST_REFERENCE_VERSION;
        if !known_reference {
            return None;
        }
        let snapshot = self.pricing_snapshot_for_observation(version, window_id)?;
        let rate = snapshot.reference_rate_at(model, observed_at)?;
        let Measurement { basis, profile } = usage.into();
        if rate.responses_by_service.is_some() {
            return Some(ReferenceCost::RequiresResponse);
        }
        let Some(rate) = rate.for_service(profile) else {
            return Some(ReferenceCost::RequiresService);
        };
        if rate.cache_write_by_lifetime.is_some()
            && basis != Basis::Reported
            && (counts[2] > 0 || counts[3] > 0)
        {
            Writes::checked(counts[2], counts[3], basis).ok()?;
            return Some(ReferenceCost::RequiresLifetime);
        }
        Some(ReferenceCost::Amount(
            cost_from_channels(&rate, counts, basis)?.total_nano_usd,
        ))
    }
}
