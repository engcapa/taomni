//! Recover the original billing basis when a record reappears under
//! the same or a reconciled key. No lookup against the current rate card.
use super::{
    Basis, ErrorCode, OrchestrationError, OrchestrationStore, messages::Profile, store_err,
};

pub(super) fn counter(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<u64> {
    let raw: i64 = row.get(index)?;
    u64::try_from(raw).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(index, raw))
}

pub(super) struct PriorObservation {
    pub version: Option<String>,
    pub observed: i64,
    pub quality: String,
    pub window: Option<i64>,
    pub basis: Basis,
    pub profile: Profile,
}

impl PriorObservation {
    pub(super) fn read(
        store: &OrchestrationStore,
        key: &str,
        expected_model: &str,
    ) -> Result<Self, OrchestrationError> {
        let (model, version, observed, quality, window, basis, profile, source, output, thinking):
            (String, Option<String>, i64, String, Option<i64>, String, Profile, String, u64, u64)
            = store.conn.query_row(
                "SELECT model,pricing_version,observed_at_ms,price_quality,pricing_window_id,
                    cache_write_basis,messages_tier,messages_speed,messages_thinking_at,source_kind,
                    output_tokens,reasoning_tokens
                 FROM usage_records WHERE record_key=?1",
                [key], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,
                    Profile{tier:r.get(6)?,speed:r.get(7)?,thinking_at:r.get(8)?},
                    r.get(9)?,counter(r,10)?,counter(r,11)?))
            ).map_err(|e| store_err("lookup usage pricing provenance", e))?;
        if !model.eq_ignore_ascii_case(expected_model) {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.usageAttributionMismatch",
            ));
        }
        let basis = Basis::read(&basis).ok_or_else(|| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidPricing")
        })?;
        Ok(Self {
            version,
            observed,
            quality,
            window,
            basis,
            profile: profile.checked(&source, output, thinking)?,
        })
    }
}
