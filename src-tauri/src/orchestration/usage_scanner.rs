//! Opt-in Claude Code & Codex transcript JSONL directory scanner with rotation/truncation/half-line
//! cursors, symlink-escape rejection, cancellation, and T6–T8 parity rules (§8.1 / TASK-14a).

use super::contract::OrchestrationError;
use super::store::OrchestrationStore;
use super::usage_ledger::{CanonicalUsageInput, cache_write::Writes, messages::Measurement};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::AtomicBool;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub files_scanned: usize,
    pub records_upserted: usize,
    pub malformed_lines_skipped: usize,
    pub partial_lines_deferred: usize,
    pub symlinks_skipped: usize,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct CodexCumulativeCursor {
    last_input: u64,
    last_cached: u64,
    #[serde(default)]
    last_written: u64,
    #[serde(default)]
    counter_session: Option<String>,
    #[serde(default)]
    interrupted: bool,
    #[serde(default)]
    latest_delta: Option<[u64; 5]>,
    last_output: u64,
    last_reasoning: u64,
    initialized: bool,
    #[serde(default)]
    pub(super) line_no: usize,
    #[serde(default)]
    pub(super) boundary: Option<String>,
    #[serde(default)]
    history: super::usage_codex::History,
}

impl CodexCumulativeCursor {
    pub(super) fn complete_counter(&self) -> Option<&str> {
        (self.initialized && !self.interrupted && self.line_no > 0 && self.boundary.is_some())
            .then_some(self.counter_session.as_deref())?
    }
}

/// Direct caller used by offline unit fixtures. The desktop service routes
/// this same reader through an independently cancelable, bounded writer.
pub fn scan_authorized_directory(
    store: &mut OrchestrationStore,
    authorized_dir: &Path,
    account_scope: &str,
    provider_hint: &str, // "claude" | "codex" | "auto"
    cancel: &AtomicBool,
    now: i64,
) -> Result<ScanReport, OrchestrationError> {
    super::usage_import::scan(
        store,
        authorized_dir,
        account_scope,
        provider_hint,
        cancel,
        now,
    )
}

/// A legacy log with no time uses the scan clock. Damaged observations
/// cannot acquire a fresh day or a current price by taking that fallback.
/// Structured Codex records always require their original RFC 3339 stamp.
pub(super) enum EventTime {
    Claude(i64),
    LegacyCodex(i64),
    Rollout,
}

impl EventTime {
    pub(super) fn read(self, row: &Value) -> Option<i64> {
        let (key, fallback) = match self {
            Self::Claude(now) => ("timestampMs", Some(now)),
            Self::LegacyCodex(now) => ("timestamp_ms", Some(now)),
            Self::Rollout => ("timestamp_ms", None),
        };
        let numeric = match row.get(key) {
            Some(raw) => Some(raw.as_i64()?),
            None => None,
        };
        let ms = match row.get("timestamp") {
            None if fallback.is_none() => return None,
            None => numeric.or(fallback)?,
            Some(value) => {
                let text = value.as_str()?;
                let at = chrono::DateTime::parse_from_rfc3339(text)
                    .ok()?
                    .timestamp_millis();
                // Compare at the written precision, after applying the UTC offset.
                // A seconds-only stamp can accompany a finer millisecond count.
                let digits = text.split_once('.').map_or(0, |(_, rest)| {
                    rest.bytes().take(3).take_while(u8::is_ascii_digit).count()
                });
                let unit = [1000, 100, 10, 1][digits];
                let precise = numeric.unwrap_or(at);
                if at.div_euclid(unit) != precise.div_euclid(unit) {
                    return None;
                }
                precise
            }
        };
        if ms < 0 {
            return None;
        }
        jiff::Timestamp::from_millisecond(ms).ok().map(|_| ms)
    }
}

// Keep stream-json and transcript markers identical. A missing model alone
// is not a marker: real turn summaries can omit the request's model.
pub(super) fn synthetic_claude_usage(record: &Value) -> bool {
    record["isSynthetic"] == true
        || record["model"]
            .as_str()
            .is_some_and(|s| s.trim() == "<synthetic>")
}

pub(super) fn synthetic_claude_message(frame: &Value) -> bool {
    frame["isSynthetic"] == true || synthetic_claude_usage(&frame["message"])
}

/// Parse one Claude Code JSONL record (matching T3 Code `claudeUsage.ts` T6):
/// - Skips explicitly synthetic messages and advisor entries.
/// - Keyed by `claude:<account>:<session>:<message.id>:<requestId>` so duplicate streaming snapshots
///   merge channel-wise via MAX instead of double-counting.
/// - Splits nested advisor tool usage into `category = "advisor"`.
pub(super) fn parse_claude_jsonl_entry(
    val: &Value,
    account_scope: &str,
    file_id: &str,
    generation: i64,
    line_no: usize,
    fallback_ts: i64,
) -> Option<Vec<(CanonicalUsageInput, Measurement)>> {
    let mut out = Vec::new();
    let Some(msg) = val.get("message") else {
        return Some(out);
    };
    let model = msg
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if model.is_empty() || synthetic_claude_message(val) {
        return Some(out);
    }
    let Some(usage) = msg.get("usage") else {
        return Some(out);
    };
    let session_id = val
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or(file_id)
        .to_string();
    let msg_id = msg.get("id").and_then(Value::as_str).unwrap_or("");
    let req_id = val.get("requestId").and_then(Value::as_str).unwrap_or("");
    let record_key = if !msg_id.is_empty() || !req_id.is_empty() {
        format!("claude:{account_scope}:{session_id}:{msg_id}:{req_id}")
    } else {
        format!(
            "claude:{account_scope}:{file_id}:g{generation}:l{line_no}:{}",
            val.get("uuid").and_then(Value::as_str).unwrap_or("anon")
        )
    };

    let observed_at_ms = EventTime::Claude(fallback_ts).read(val)?;

    let nc_in = usage
        .get("input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let c_read = usage
        .get("cache_read_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let writes = Writes::transcript(usage)?;
    let (measurement, reasoning) = Measurement::transcript(usage, writes.basis)?;
    let output = usage
        .get("output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);

    out.push((
        CanonicalUsageInput {
            record_key: record_key.clone(),
            source_kind: "claude_jsonl".into(),
            provider_instance: "claude-code".into(),
            account_scope: account_scope.to_string(),
            model: model.to_string(),
            session_id: session_id.clone(),
            turn_id: None,
            request_id: (!req_id.is_empty()).then(|| req_id.to_string()),
            dispatch_id: None,
            category: "primary".into(),
            non_cached_input: nc_in,
            cache_read: c_read,
            cache_write_5m: writes.short,
            cache_write_1h: writes.long,
            output,
            reasoning,
            usage_quality: "confirmed".into(),
            reported_cost_nano: None,
            observed_at_ms,
            correction_reason: None,
        },
        measurement,
    ));

    // Optional advisor sub-call split (T6).
    if let Some(adv) = usage
        .get("advisor_usage")
        .filter(|v| !v.is_null() && !synthetic_claude_usage(v))
    {
        let writes = Writes::transcript(adv)?;
        let (measurement, reasoning) = Measurement::transcript(adv, writes.basis)?;
        let adv_model = adv
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or(model)
            .to_string();
        out.push((
            CanonicalUsageInput {
                record_key: format!("{record_key}:advisor"),
                source_kind: "claude_jsonl".into(),
                provider_instance: "claude-code".into(),
                account_scope: account_scope.to_string(),
                model: adv_model,
                session_id,
                turn_id: None,
                request_id: (!req_id.is_empty()).then(|| req_id.to_string()),
                dispatch_id: None,
                category: "advisor".into(),
                non_cached_input: adv.get("input_tokens").and_then(Value::as_u64).unwrap_or(0),
                cache_read: adv
                    .get("cache_read_input_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                cache_write_5m: writes.short,
                cache_write_1h: writes.long,
                output: adv
                    .get("output_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                reasoning,
                usage_quality: "confirmed".into(),
                reported_cost_nano: None,
                observed_at_ms,
                correction_reason: None,
            },
            measurement,
        ));
    }
    Some(out)
}

impl CodexCumulativeCursor {
    pub(super) fn damaged_input(&mut self) {
        self.interrupted = true;
        self.history.clear_context();
    }
}

#[path = "usage_codex_snapshots.rs"]
mod snapshots;

/// Parse one Codex JSONL record (matching T3 Code `codexUsage.ts` T6):
/// - Suppresses copied fork history (`copied_from_fork == true`).
/// - Prefers explicit `response_id` request entries.
/// - Computes positive deltas from cumulative `token_count` snapshots and marks resets/negative
///   deltas as `ambiguous` instead of double-counting or dropping them.
pub(super) fn parse_codex_jsonl_entry(
    val: &Value,
    account_scope: &str,
    file_id: &str,
    generation: i64,
    line_no: usize,
    cur: &mut CodexCumulativeCursor,
    fallback_ts: i64,
) -> Option<Vec<CanonicalUsageInput>> {
    if val.get("type").and_then(Value::as_str) == Some("event_msg") {
        let sample = snapshots::Sample {
            account: account_scope,
            file: file_id,
            generation,
            line_no,
            fallback_ts,
        };
        let result = sample.event(cur, val);
        if result.is_none() {
            cur.interrupted = true;
        }
        return result;
    }
    if let Some(kind @ ("session_meta" | "turn_context" | "token_usage_record")) =
        val.get("type").and_then(Value::as_str)
    {
        let previous_header = if kind == "session_meta" {
            cur.history
                .native_header()
                .map(|(thread, fork)| (thread.to_owned(), fork))
        } else {
            None
        };
        let result = cur.history.ingest(val, account_scope);
        let interrupted = match kind {
            // A skipped/copy or legacy context with no turn can be valid
            // input while leaving no attribution for the following delta.
            // A later healthy context cannot bridge that gap.
            "turn_context" => cur.history.bound_context().is_none(),
            // A copied or invalid header has no active native identity.
            // An actual change of identity/fork status also cannot bridge
            // two cumulative samples, even if the old header returns
            // before another event. A repeated valid header can.
            "session_meta" => cur.history.native_header().is_none_or(|(thread, fork)| {
                previous_header
                    .as_ref()
                    .map_or(cur.initialized, |(old, old_fork)| {
                        old != thread || *old_fork != fork
                    })
            }),
            _ => false,
        };
        if interrupted {
            cur.interrupted = true;
        }
        return result;
    }
    if val
        .get("copied_from_fork")
        .map_or(Some(false), Value::as_bool)?
    {
        return Some(Vec::new());
    }
    if val.get("response_id").is_some() {
        let thread = super::usage_codex::flat_thread(val, file_id)?;
        // A response ID proves which request was counted, never its model.
        let model = match val.get("model") {
            None | Some(Value::Null) => "unknown",
            Some(value) => super::usage_codex::model_name(value)?,
        };
        let observed_at_ms = EventTime::LegacyCodex(fallback_ts).read(val)?;
        return Some(vec![super::usage_codex::explicit(
            val,
            account_scope,
            thread,
            model,
            observed_at_ms,
        )?]);
    }

    if val.get("type").and_then(Value::as_str) == Some("token_count") {
        let sample = snapshots::Sample {
            account: account_scope,
            file: file_id,
            generation,
            line_no,
            fallback_ts,
        };
        let result = sample.flat(cur, val);
        if result.is_none() {
            cur.interrupted = true;
        }
        return result;
    }
    Some(Vec::new())
}

#[cfg(test)]
#[path = "usage_observed_tests.rs"]
mod observed_tests;

#[cfg(test)]
#[path = "usage_scanner_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "usage_codex_context_tests.rs"]
mod context_tests;
