//! Recover the original billing basis when a record reappears under
//! the same or a reconciled key. No lookup against the current rate card.
use super::{
    Basis, CanonicalUsageInput, ErrorCode, OrchestrationError, OrchestrationStore,
    messages::Profile, store_err,
};
use crate::orchestration::usage_reconcile::UsageExistingRow;

pub(super) fn counter(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<u64> {
    let raw: i64 = row.get(index)?;
    u64::try_from(raw).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(index, raw))
}

/// A live name is only a consistency check when the confirmed log has no
/// model. Retain it internally until an explicit response corroborates it.
pub(super) enum ModelEvidence {
    Recorded,
    Pending(String),
    Duplicate,
}

fn mismatch() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Conflict,
        false,
        "orch.error.usageAttributionMismatch",
    )
}

impl CanonicalUsageInput {
    pub(super) fn lacks_codex_model(&self) -> bool {
        self.source_kind == "codex_jsonl"
            && self.provider_instance == "codex"
            && self.category == "primary"
            && self.usage_quality == "confirmed"
            && self.request_id.is_some()
            && self.model.eq_ignore_ascii_case("unknown")
    }
}

// The Codex record key includes a response, but not its turn. Resolve this
// before merging even when neither observation needs a model repair.
fn verify_codex_response(
    store: &OrchestrationStore,
    input: &CanonicalUsageInput,
    existing: &UsageExistingRow,
    source: &str,
) -> Result<Option<String>, OrchestrationError> {
    let billable = |origin: &str| matches!(origin, "codex_jsonl" | "realtime_provisional");
    if input.provider_instance != "codex"
        || input.category != "primary"
        || !billable(source)
        || !billable(&input.source_kind)
    {
        return Ok(None);
    }
    let Some((prior, request)) = existing.10.as_deref().zip(input.request_id.as_deref()) else {
        // Legacy turn-only matches still follow the cross-source rules.
        return Ok(None);
    };
    if prior != request || request.is_empty() {
        return Err(mismatch());
    }
    let Some((old, new)) = existing.9.as_deref().zip(input.turn_id.as_deref()) else {
        return Ok(None);
    };
    if old == new {
        return Ok(None);
    }
    if old.is_empty() || new.is_empty() {
        return Err(mismatch());
    }
    let dispatch = existing
        .8
        .as_deref()
        .or(input.dispatch_id.as_deref())
        .ok_or_else(mismatch)?;
    // A partial link (native ID alone) can corroborate a complete link, but
    // two separately observed names cannot establish a pair. Any conflicting
    // reservation, local or native turn makes the alias ambiguous.
    let native: Option<String> = store
        .conn
        .query_row(
            "SELECT CASE WHEN count(DISTINCT reservation_turn_id)=1 AND min(reservation_turn_id)!=''
                AND count(DISTINCT nullif(local_turn_id,''))=1
                AND count(DISTINCT nullif(native_turn_id,''))=1
                AND max((local_turn_id=?6 AND native_turn_id=?7)
                    OR (local_turn_id=?7 AND native_turn_id=?6))
                THEN max(native_turn_id) END
             FROM reservation_request_links
             WHERE dispatch_id=?1 AND provider_request_id=?2
                AND EXISTS(SELECT 1 FROM sessions WHERE dispatch_id=?1 AND provider=?3
                    AND profile_ref=?4 AND native_session_ref=?5)",
            rusqlite::params![
                dispatch,
                request,
                input.provider_instance,
                input.account_scope,
                input.session_id,
                old,
                new
            ],
            |r| r.get(0),
        )
        .map_err(|e| store_err("verify Codex response turn", e))?;
    native.map(Some).ok_or_else(mismatch)
}

fn reconcile_model(
    input: &CanonicalUsageInput,
    key: &str,
    existing: &UsageExistingRow,
    model: &str,
    source: &str,
    pending: bool,
) -> Result<ModelEvidence, OrchestrationError> {
    let incoming_gap = input.lacks_codex_model();
    let agrees = model.eq_ignore_ascii_case(&input.model);
    if !pending && !incoming_gap {
        return agrees
            .then_some(ModelEvidence::Recorded)
            .ok_or_else(mismatch);
    }
    // Exact request evidence is mandatory. A session-only or legacy
    // turn-based provisional match cannot fill a missing model.
    let request = input
        .request_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(mismatch)?;
    let canonical = format!(
        "codex:{}:{}:{request}",
        input.account_scope, input.session_id
    );
    let compatible = |origin: &str, quality: &str, key: &str| match (origin, quality) {
        ("codex_jsonl", "confirmed") => key == canonical,
        ("realtime_provisional", "provisional") => true,
        _ => false,
    };
    if input.provider_instance != "codex"
        || input.category != "primary"
        || !compatible(source, &existing.6, key)
        || !compatible(&input.source_kind, &input.usage_quality, &input.record_key)
        || existing.10.as_deref() != Some(request)
        || existing
            .9
            .as_ref()
            .zip(input.turn_id.as_ref())
            .is_some_and(|(a, b)| a != b)
        || (pending && source != "codex_jsonl")
    {
        return Err(mismatch());
    }
    if !pending && source == "codex_jsonl" {
        // A later incomplete copy cannot change any counters or reprice
        // an already modelled response.
        let unchanged = [
            existing.0, existing.1, existing.2, existing.3, existing.4, existing.5,
        ]
        .into_iter()
        .zip([
            input.non_cached_input,
            input.cache_read,
            input.cache_write_5m,
            input.cache_write_1h,
            input.output,
            input.reasoning,
        ])
        .all(|(a, b)| u64::try_from(a) == Ok(b));
        return unchanged
            .then_some(ModelEvidence::Duplicate)
            .ok_or_else(mismatch);
    }
    let no_prior = model.eq_ignore_ascii_case("unknown");
    let no_next = input.model.eq_ignore_ascii_case("unknown");
    if !no_prior && !no_next && !agrees {
        return Err(mismatch());
    }
    if !no_next && input.source_kind == "codex_jsonl" {
        return Ok(ModelEvidence::Recorded);
    }
    Ok(ModelEvidence::Pending(if no_prior {
        input.model.clone()
    } else {
        model.to_owned()
    }))
}

pub(super) struct PriorObservation {
    pub model: ModelEvidence,
    pub verified_native_turn: Option<String>,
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
        input: &CanonicalUsageInput,
        existing: &UsageExistingRow,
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
        let verified_native_turn = verify_codex_response(store, input, existing, &source)?;
        let model = reconcile_model(
            input,
            key,
            existing,
            &model,
            &source,
            quality == "missing_model",
        )?;
        let basis = Basis::read(&basis).ok_or_else(|| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidPricing")
        })?;
        Ok(Self {
            model,
            verified_native_turn,
            version,
            observed,
            quality,
            window,
            basis,
            profile: profile.checked(&source, output, thinking)?,
        })
    }
}
