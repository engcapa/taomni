//! A persisted estimate is not payment evidence. Recheck its original
//! observation window and every chargeable channel before settling a turn.
use super::{OrchestrationStore, parse_nano};
use crate::orchestration::usage_ledger::{
    cache_write::Basis,
    messages::{Measurement, Profile},
};
use rusqlite::Row;

pub(super) struct UsageReference {
    estimate: Option<String>,
    price_quality: String,
    version: Option<String>,
    observed_at: i64,
    model: String,
    window: Option<i64>,
    counts: [i64; 6],
    basis: String,
    profile: Profile,
}

impl UsageReference {
    pub(super) fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            estimate: row.get("estimated_cost_nano")?,
            price_quality: row.get("price_quality")?,
            version: row.get("pricing_version")?,
            observed_at: row.get("observed_at_ms")?,
            model: row.get("model")?,
            window: row.get("pricing_window_id")?,
            counts: [
                row.get("input_tokens")?,
                row.get("cache_read_tokens")?,
                row.get("cache_write_5m_tokens")?,
                row.get("cache_write_1h_tokens")?,
                row.get("output_tokens")?,
                row.get("reasoning_tokens")?,
            ],
            basis: row.get("cache_write_basis")?,
            profile: Profile {
                tier: row.get("messages_tier")?,
                speed: row.get("messages_speed")?,
                thinking_at: row.get("messages_thinking_at")?,
            },
        })
    }

    // Only an unpriced, originally signed log observation can request the
    // extra gateway check. A damaged stored estimate cannot be repaired by
    // silently substituting the amount visible in a later account review.
    pub(super) fn awaits_responses(&self) -> bool {
        self.estimate.is_none()
            && self.price_quality == "missing_price"
            && self
                .version
                .as_deref()
                .is_some_and(crate::orchestration::pricing_authority::signed)
            && self.window.is_some_and(|id| id > 0)
            && self.profile == Profile::default()
            && self.basis == "total"
    }

    pub(super) fn confirmed(self, store: &OrchestrationStore, source: &str) -> Option<u128> {
        if !matches!(self.price_quality.as_str(), "priced" | "estimated_fallback")
            || self.counts.iter().any(|n| *n < 0)
        {
            return None;
        }
        let counts = self.counts.map(|n| n as u64);
        let measurement = Measurement {
            basis: Basis::read(&self.basis)?,
            profile: self.profile.checked(source, counts[4], counts[5]).ok()?,
        };
        let expected = store
            .reference_cost_at(
                self.version.as_deref()?,
                self.window,
                &self.model,
                self.observed_at,
                counts,
                measurement,
            )?
            .amount()?;
        let estimate = parse_nano(self.estimate.as_deref()?).ok()?;
        (estimate == expected).then_some(estimate)
    }
}

#[cfg(test)]
#[path = "usage_codex_model_tests.rs"]
mod codex_model_tests;
