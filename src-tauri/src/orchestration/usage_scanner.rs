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
    last_output: u64,
    last_reasoning: u64,
    initialized: bool,
    #[serde(default)]
    pub(super) line_no: usize,
    #[serde(default)]
    pub(super) boundary: Option<String>,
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

/// Parse one Claude Code JSONL record (matching T3 Code `claudeUsage.ts` T6):
/// - Skips `<synthetic>` model entries.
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
    if model.is_empty() || model == "<synthetic>" {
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

    let observed_at_ms = val
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.timestamp_millis())
        .or_else(|| val.get("timestampMs").and_then(Value::as_i64))
        .unwrap_or(fallback_ts);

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
    if let Some(adv) = usage.get("advisor_usage").filter(|v| !v.is_null()) {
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
) -> Vec<CanonicalUsageInput> {
    if val
        .get("copied_from_fork")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return vec![];
    }
    let session_id = val
        .get("session_id")
        .or_else(|| val.get("thread_id"))
        .and_then(Value::as_str)
        .unwrap_or(file_id)
        .to_string();
    let model = val
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("gpt-5-codex")
        .to_string();
    let observed_at_ms = val
        .get("timestamp_ms")
        .and_then(Value::as_i64)
        .unwrap_or(fallback_ts);

    // Case 1: explicit response_id request record.
    if let Some(resp_id) = val.get("response_id").and_then(Value::as_str) {
        let u = val.get("usage").unwrap_or(val);
        let input = u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
        let cached = u
            .get("cached_input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let output = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
        let reasoning = u
            .get("reasoning_output_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        return vec![CanonicalUsageInput {
            record_key: format!("codex:{account_scope}:{session_id}:{resp_id}"),
            source_kind: "codex_jsonl".into(),
            provider_instance: "codex".into(),
            account_scope: account_scope.to_string(),
            model,
            session_id,
            turn_id: val
                .get("turn_id")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            request_id: Some(resp_id.to_string()),
            dispatch_id: None,
            category: "primary".into(),
            non_cached_input: input.saturating_sub(cached),
            cache_read: cached,
            cache_write_5m: 0,
            cache_write_1h: 0,
            output,
            reasoning,
            usage_quality: "confirmed".into(),
            reported_cost_nano: None,
            observed_at_ms,
            correction_reason: None,
        }];
    }

    // Case 2: cumulative token_count snapshot.
    if val.get("type").and_then(Value::as_str) == Some("token_count") {
        let Some(total) = val.pointer("/info/total_token_usage") else {
            return vec![];
        };
        let t_in = total
            .get("input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let t_cr = total
            .get("cached_input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let t_out = total
            .get("output_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let t_reas = total
            .get("reasoning_output_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);

        let (d_in, d_cr, d_out, d_reas, quality) = if !cur.initialized {
            cur.initialized = true;
            cur.last_input = t_in;
            cur.last_cached = t_cr;
            cur.last_output = t_out;
            cur.last_reasoning = t_reas;
            (t_in, t_cr, t_out, t_reas, "confirmed")
        } else if t_in < cur.last_input || t_out < cur.last_output {
            // Counter reset / negative delta -> mark ambiguous rather than dropping or double-counting.
            cur.last_input = t_in;
            cur.last_cached = t_cr;
            cur.last_output = t_out;
            cur.last_reasoning = t_reas;
            (t_in, t_cr, t_out, t_reas, "ambiguous")
        } else {
            let di = t_in - cur.last_input;
            let dc = t_cr.saturating_sub(cur.last_cached);
            let do_ = t_out - cur.last_output;
            let dr = t_reas.saturating_sub(cur.last_reasoning);
            cur.last_input = t_in;
            cur.last_cached = t_cr;
            cur.last_output = t_out;
            cur.last_reasoning = t_reas;
            if di == 0 && do_ == 0 {
                return vec![];
            }
            (di, dc, do_, dr, "confirmed")
        };

        return vec![CanonicalUsageInput {
            record_key: format!("codex-cum:{account_scope}:{file_id}:g{generation}:{line_no}"),
            source_kind: "codex_jsonl".into(),
            provider_instance: "codex".into(),
            account_scope: account_scope.to_string(),
            model,
            session_id,
            turn_id: None,
            request_id: None,
            dispatch_id: None,
            category: "primary".into(),
            non_cached_input: d_in.saturating_sub(d_cr),
            cache_read: d_cr,
            cache_write_5m: 0,
            cache_write_1h: 0,
            output: d_out,
            reasoning: d_reas,
            usage_quality: quality.into(),
            reported_cost_nano: None,
            observed_at_ms,
            correction_reason: (quality == "ambiguous").then(|| "cumulative_reset".into()),
        }];
    }
    vec![]
}

#[cfg(test)]
#[path = "usage_scanner_tests.rs"]
mod tests;
