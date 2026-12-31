//! Usage accounting, fixed-point pricing, budget reservations, and upstream parity vectors (§8, T6 / TASK-14, TASK-21).

use super::contract::{ErrorCode, OrchestrationError};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Token channels tracked with exact integer equality (T6 / §8).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub cache_write_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_output_tokens: u64,
}

impl TokenUsage {
    /// Normalize Codex `token_count` cumulative or last usage into exact non-negative channels (T6).
    /// `non_cached_input = input.saturating_sub(cached_input)`.
    pub fn non_cached_input(&self) -> u64 {
        self.input_tokens.saturating_sub(self.cached_input_tokens)
    }

    pub fn add_assign(&mut self, other: &TokenUsage) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.cached_input_tokens = self
            .cached_input_tokens
            .saturating_add(other.cached_input_tokens);
        self.cache_write_tokens = self
            .cache_write_tokens
            .saturating_add(other.cache_write_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.reasoning_output_tokens = self
            .reasoning_output_tokens
            .saturating_add(other.reasoning_output_tokens);
    }
}

/// Both channels are required, including a rate of zero. A tier cannot
/// fall back to the input price or to a different lifetime.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CacheWriteRates {
    pub five_minute_nano_per_token: u128,
    pub one_hour_nano_per_token: u128,
}

#[path = "pricing_responses.rs"]
mod responses;
pub(super) use responses::ResponseCounts;
pub use responses::ResponsesRate;
#[path = "pricing_messages.rs"]
mod service;
pub use service::{MessagesRate, ServiceTier, Speed};

fn split_rates<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Option<CacheWriteRates>, D::Error> {
    CacheWriteRates::deserialize(de).map(Some)
}

/// Fixed-point pricing rates in nano-USD per token (1 USD = 1_000_000_000 nano-USD;
/// $1.00 / 1M tokens = 1_000 nano-USD per token). Avoids floating-point drift.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelPriceRate {
    pub model_id: String,
    pub pricing_version: String,
    pub currency: String,
    pub input_nano_per_token: u128,
    pub cache_read_nano_per_token: Option<u128>,
    pub cache_write_nano_per_token: Option<u128>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "split_rates"
    )]
    pub cache_write_by_lifetime: Option<CacheWriteRates>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "service::rows"
    )]
    pub messages_by_service: Option<Vec<MessagesRate>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "responses::present"
    )]
    pub responses_by_service: Option<Vec<ResponsesRate>>,
    pub output_nano_per_token: u128,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CostEstimate {
    /// Exact cost in nano-USD serialized as decimal string on wire.
    pub total_nano_usd: u128,
    /// Rounded display string in USD with 4 decimal places.
    pub display_usd: String,
    pub currency: String,
    pub pricing_version: String,
    pub used_cache_fallback: bool,
    pub cache_savings_known: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UsageSource {
    ProviderReported,
    ApiEquivalentEstimate,
    SubscriptionQuota,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UsageRecord {
    pub record_id: String,
    pub run_id: String,
    pub task_id: String,
    pub dispatch_id: String,
    pub turn_id: String,
    pub account_ref: String,
    pub model_id: String,
    pub source: UsageSource,
    pub tokens: TokenUsage,
    pub observed_at_ms: i64,
}

/// Compute fixed-point cost; if cache read/write rates are unpublished, estimate using input rate
/// and explicitly mark `used_cache_fallback = true, cache_savings_known = false` (§8).
pub fn calculate_cost(tokens: &TokenUsage, rate: &ModelPriceRate) -> Option<CostEstimate> {
    calculate_with_lifetimes(tokens, rate, None)
}

pub(super) fn calculate_with_lifetimes(
    tokens: &TokenUsage,
    rate: &ModelPriceRate,
    lifetimes: Option<(u64, u64)>,
) -> Option<CostEstimate> {
    if rate.per_service()
        || rate.currency != "USD"
        || tokens.cached_input_tokens > tokens.input_tokens
    {
        return None;
    }
    let non_cached = tokens.non_cached_input() as u128;
    let mut used_fallback = false;
    let cache_read_rate = match rate.cache_read_nano_per_token {
        Some(r) => r,
        None => {
            if tokens.cached_input_tokens > 0 {
                used_fallback = true;
            }
            rate.input_nano_per_token
        }
    };
    if let Some((short, long)) = lifetimes
        && short.checked_add(long)? != tokens.cache_write_tokens
    {
        return None;
    }
    let writes = u128::from(tokens.cache_write_tokens);
    let cache_cost = match (
        rate.cache_write_nano_per_token,
        rate.cache_write_by_lifetime,
    ) {
        (Some(_), Some(_)) => return None,
        (Some(flat), None) => writes.checked_mul(flat)?,
        (None, Some(_)) if writes == 0 => 0,
        (None, Some(split)) => {
            let (short, long) = lifetimes?;
            u128::from(short)
                .checked_mul(split.five_minute_nano_per_token)?
                .checked_add(u128::from(long).checked_mul(split.one_hour_nano_per_token)?)?
        }
        (None, None) => {
            used_fallback |= writes > 0;
            writes.checked_mul(rate.input_nano_per_token)?
        }
    };
    let total_nano_usd = non_cached
        .checked_mul(rate.input_nano_per_token)?
        .checked_add((tokens.cached_input_tokens as u128).checked_mul(cache_read_rate)?)?
        .checked_add(cache_cost)?
        .checked_add((tokens.output_tokens as u128).checked_mul(rate.output_nano_per_token)?)?;
    let display_usd = format_nano_usd_4dp(total_nano_usd);
    Some(CostEstimate {
        total_nano_usd,
        display_usd,
        currency: rate.currency.clone(),
        pricing_version: rate.pricing_version.clone(),
        used_cache_fallback: used_fallback,
        cache_savings_known: !used_fallback && rate.cache_read_nano_per_token.is_some(),
    })
}

/// Half-up rounding to 4 decimal places (0.0001 USD = 100_000 nano-USD).
pub fn format_nano_usd_4dp(nano_usd: u128) -> String {
    let scaled = nano_usd / 100_000 + u128::from(nano_usd % 100_000 >= 50_000);
    let whole = scaled / 10_000;
    let frac = scaled % 10_000;
    format!("{whole}.{frac:04}")
}

/// Atomic budget reservation ledger keyed by `(dispatch_id, turn_id)` (§8 / TASK-21).
#[derive(Debug, Default)]
pub struct BudgetLedger {
    limit_nano_usd: u128,
    spent_nano_usd: u128,
    reservations: HashMap<(String, String), u128>,
    settled: HashSet<(String, String)>,
    warned_80_pct: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReservationOutcome {
    pub reserved_nano_usd: u128,
    pub crossed_80_pct_now: bool,
}

impl BudgetLedger {
    pub fn new(limit_nano_usd: u128) -> Self {
        Self {
            limit_nano_usd,
            spent_nano_usd: 0,
            reservations: HashMap::new(),
            settled: HashSet::new(),
            warned_80_pct: false,
        }
    }

    pub fn committed_total(&self) -> u128 {
        let inflight: u128 = self.reservations.values().copied().sum();
        self.spent_nano_usd.saturating_add(inflight)
    }

    /// Reserve worst-case turn budget atomically. Rejects if exceeding hard limit or if upper bound is 0.
    pub fn reserve(
        &mut self,
        dispatch_id: &str,
        turn_id: &str,
        estimated_max_nano_usd: u128,
    ) -> Result<ReservationOutcome, OrchestrationError> {
        if estimated_max_nano_usd == 0 {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.unboundedTurnBudget",
            ));
        }
        let key = (dispatch_id.to_string(), turn_id.to_string());
        if self.settled.contains(&key)
            || self
                .reservations
                .get(&key)
                .is_some_and(|&value| value != estimated_max_nano_usd)
        {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.budgetConflict",
            ));
        }
        if let Some(&existing) = self.reservations.get(&key) {
            return Ok(ReservationOutcome {
                reserved_nano_usd: existing,
                crossed_80_pct_now: false,
            });
        }
        let projected = self
            .committed_total()
            .checked_add(estimated_max_nano_usd)
            .ok_or_else(|| {
                OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.budgetExceeded")
            })?;
        if self.limit_nano_usd > 0 && projected > self.limit_nano_usd {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.budgetExceeded",
            ));
        }
        self.reservations.insert(key, estimated_max_nano_usd);
        let crossed = self.limit_nano_usd > 0
            && !self.warned_80_pct
            && projected >= self.limit_nano_usd - self.limit_nano_usd / 5;
        if crossed {
            self.warned_80_pct = true;
        }
        Ok(ReservationOutcome {
            reserved_nano_usd: estimated_max_nano_usd,
            crossed_80_pct_now: crossed,
        })
    }

    /// Settle a reservation with actual observed cost. Unknown outcomes keep the reservation for reconciliation.
    pub fn settle(&mut self, dispatch_id: &str, turn_id: &str, actual_nano_usd: Option<u128>) {
        let key = (dispatch_id.to_string(), turn_id.to_string());
        if let Some(actual) = actual_nano_usd {
            if self.reservations.remove(&key).is_none() {
                return;
            }
            self.settled.insert(key);
            self.spent_nano_usd = self.spent_nano_usd.saturating_add(actual);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_point_pricing_matches_exact_channels_and_cache_fallback() {
        let rate = ModelPriceRate {
            model_id: "claude-sonnet-4".into(),
            pricing_version: "2026-12-01".into(),
            currency: "USD".into(),
            input_nano_per_token: 3_000,          // $3 / 1M
            cache_read_nano_per_token: Some(300), // $0.30 / 1M
            cache_write_nano_per_token: Some(3_750),
            cache_write_by_lifetime: None,
            messages_by_service: None,
            responses_by_service: None,
            output_nano_per_token: 15_000, // $15 / 1M
        };
        let usage = TokenUsage {
            input_tokens: 100_000,
            cached_input_tokens: 40_000,
            cache_write_tokens: 10_000,
            output_tokens: 20_000,
            reasoning_output_tokens: 0,
        };
        // 60k*3000 + 40k*300 + 10k*3750 + 20k*15000 = 180M + 12M + 37.5M + 300M = 529.5M nano = $0.5295
        let est = calculate_cost(&usage, &rate).unwrap();
        assert_eq!(est.total_nano_usd, 529_500_000);
        assert_eq!(est.display_usd, "0.5295");
        assert!(!est.used_cache_fallback);
        assert!(est.cache_savings_known);

        // Missing cache rates fall back to input rate and flag unknown savings.
        let fallback_rate = ModelPriceRate {
            cache_read_nano_per_token: None,
            cache_write_nano_per_token: None,
            cache_write_by_lifetime: None,
            messages_by_service: None,
            responses_by_service: None,
            ..rate
        };
        let est2 = calculate_cost(&usage, &fallback_rate).unwrap();
        assert!(est2.used_cache_fallback);
        assert!(!est2.cache_savings_known);
    }

    #[test]
    fn fixed_point_overflow_and_non_usd_are_not_zero_cost() {
        let mut rate = ModelPriceRate {
            model_id: "test".into(),
            pricing_version: "v1".into(),
            currency: "USD".into(),
            input_nano_per_token: u128::MAX,
            cache_read_nano_per_token: Some(1),
            cache_write_nano_per_token: Some(1),
            cache_write_by_lifetime: None,
            messages_by_service: None,
            responses_by_service: None,
            output_nano_per_token: 1,
        };
        let tokens = TokenUsage {
            input_tokens: 2,
            ..Default::default()
        };
        assert!(calculate_cost(&tokens, &rate).is_none());
        rate.input_nano_per_token = u128::MAX / 2;
        let tokens = TokenUsage {
            input_tokens: 2,
            output_tokens: 2,
            ..Default::default()
        };
        assert!(calculate_cost(&tokens, &rate).is_none());
        rate.input_nano_per_token = 1;
        rate.currency = "EUR".into();
        assert!(calculate_cost(&tokens, &rate).is_none());
    }

    #[test]
    fn retry_and_duplicate_receipts_cannot_reopen_or_charge_the_same_turn() {
        let mut ledger = BudgetLedger::new(u128::MAX);
        ledger.reserve("d", "a", 5).unwrap();
        ledger.reserve("d", "a", 5).unwrap();
        assert!(ledger.reserve("d", "a", 7).is_err());
        assert!(ledger.reserve("d", "b", u128::MAX).is_err());
        ledger.settle("d", "b", Some(19));
        ledger.settle("d", "a", None);
        assert_eq!(ledger.committed_total(), 5);
        ledger.settle("d", "a", Some(3));
        ledger.settle("d", "a", Some(3));
        assert_eq!(ledger.committed_total(), 3);
        assert!(ledger.reserve("d", "a", 5).is_err());
        assert!(
            ledger
                .reserve("d", "b", u128::MAX - 3)
                .unwrap()
                .crossed_80_pct_now
        );
    }

    #[test]
    fn budget_ledger_notifies_at_80_pct_and_blocks_over_limit() {
        let mut ledger = BudgetLedger::new(1_000_000_000); // $1.00
        let r1 = ledger.reserve("d1", "t1", 800_000_000).unwrap();
        assert!(r1.crossed_80_pct_now);
        // Second reservation exceeding $1.00 fails.
        assert_eq!(
            ledger.reserve("d2", "t1", 250_000_000).unwrap_err().code,
            ErrorCode::ScopeDenied
        );
        // Unknown outcome preserves reservation.
        ledger.settle("d1", "t1", None);
        assert_eq!(ledger.committed_total(), 800_000_000);
        // Settling with lower actual releases remainder.
        ledger.settle("d1", "t1", Some(400_000_000));
        assert_eq!(ledger.committed_total(), 400_000_000);
        assert!(ledger.reserve("d2", "t1", 250_000_000).is_ok());
    }
}
