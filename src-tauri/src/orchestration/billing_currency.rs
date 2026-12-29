//! The connector attests source amounts, quote and final USD settlement
//! together. Core never obtains a replacement spot rate for a past charge.
use super::{Statement, amount, invalid, token};
use crate::orchestration::contract::OrchestrationError;
use serde::Deserialize;

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Quote {
    quote_id: String,
    effective_at_ms: i64,
    usd_numerator: String,
    source_denominator: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct UsdSettlement {
    pub(super) quote: Quote,
    gross_nano: String,
    total_nano: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Subscription {
    pub(super) plan_id: String,
    pub(super) covered_nano: String,
}

fn rate(value: &str) -> Result<u128, OrchestrationError> {
    let n = amount(value)?;
    if !(1..=u64::MAX as u128).contains(&n) {
        return Err(invalid());
    }
    Ok(n)
}

// Divide before multiplying to keep every representable quotient. Both
// factors of the remainder fit u64. Round only a fractional final nano up.
fn convert(value: u128, numerator: u128, denominator: u128) -> Result<u128, OrchestrationError> {
    let remainder = (value % denominator) * numerator;
    (value / denominator)
        .checked_mul(numerator)
        .and_then(|whole| whole.checked_add(remainder.div_ceil(denominator)))
        .ok_or_else(invalid)
}

/// The same fixed-point base units apply to statements and entitlements.
pub(super) fn supported(currency: &str) -> bool {
    currency == "USD"
        || matches!(
            currency,
            "EUR"
                | "GBP"
                | "CNY"
                | "JPY"
                | "AUD"
                | "CAD"
                | "CHF"
                | "HKD"
                | "INR"
                | "KRW"
                | "SGD"
                | "TWD"
                | "BRL"
                | "MXN"
                | "NZD"
                | "SEK"
                | "NOK"
                | "DKK"
        )
}

impl Statement {
    pub(super) fn same_terms(&self, old: &Self) -> bool {
        self.currency == old.currency
            && self.usd_settlement.as_ref().map(|v| &v.quote)
                == old.usd_settlement.as_ref().map(|v| &v.quote)
            && self.subscription.as_ref().map(|v| &v.plan_id)
                == old.subscription.as_ref().map(|v| &v.plan_id)
    }

    pub(super) fn usd_amounts(&self) -> Result<(u128, u128), OrchestrationError> {
        let gross = amount(&self.gross_nano)?;
        let total = amount(&self.total_nano)?;
        let covered = match &self.subscription {
            Some(plan) if token(&plan.plan_id) => amount(&plan.covered_nano)?,
            Some(_) => return Err(invalid()),
            None => 0,
        };
        if gross
            .checked_sub(amount(&self.discount_nano)?)
            .and_then(|n| n.checked_sub(covered))
            != Some(total)
        {
            return Err(invalid());
        }
        if self.currency == "USD" && self.usd_settlement.is_none() {
            return Ok((gross, total));
        }
        if !supported(&self.currency) || self.currency == "USD" {
            return Err(invalid());
        }
        let settlement = self.usd_settlement.as_ref().ok_or_else(invalid)?;
        let quote = &settlement.quote;
        if !token(&quote.quote_id)
            || !(self.cycle_start_ms..=self.metered_at_ms).contains(&quote.effective_at_ms)
        {
            return Err(invalid());
        }
        let numerator = rate(&quote.usd_numerator)?;
        let denominator = rate(&quote.source_denominator)?;
        let usd_gross = convert(gross, numerator, denominator)?;
        let usd_total = convert(total, numerator, denominator)?;
        if amount(&settlement.gross_nano)? != usd_gross
            || amount(&settlement.total_nano)? != usd_total
        {
            return Err(invalid());
        }
        Ok((usd_gross, usd_total))
    }
}

#[test]
fn r83_conversion_preserves_full_width_and_never_rounds_a_positive_charge_to_zero() {
    let max = rate(&u64::MAX.to_string()).unwrap();
    assert_eq!(convert(u128::MAX, max, max).unwrap(), u128::MAX);
    assert_eq!(convert(1, 1, max).unwrap(), 1);
    assert_eq!(convert(0, max, 1).unwrap(), 0);
    assert!(convert(u128::MAX, 2, 1).is_err());
    for bad in ["0", "01", "+1", "18446744073709551616"] {
        assert!(rate(bad).is_err());
    }
}
