//! Opt-in Claude Code & Codex transcript JSONL directory scanner with rotation/truncation/half-line
//! cursors, symlink-escape rejection, cancellation, and T6–T8 parity rules (§8.1 / TASK-14a).

use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use super::usage_ledger::CanonicalUsageInput;
use super::usage_scan_io::{ScanLine, open_log, read_line, single_link};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_SCAN_LINE_BYTES: usize = 2 * 1024 * 1024;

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
struct CodexCumulativeCursor {
    last_input: u64,
    last_cached: u64,
    last_output: u64,
    last_reasoning: u64,
    initialized: bool,
    #[serde(default)]
    line_no: usize,
}

fn sha256_prefix_tagged(bytes: &[u8]) -> String {
    let slice = &bytes[..bytes.len().min(256)];
    let mut h = Sha256::new();
    h.update(slice);
    format!("{}:{}", slice.len(), hex::encode(h.finalize()))
}

fn prefix_matches_previous(current_prefix_bytes: &[u8], stored_tag: &str) -> bool {
    if let Some((len_str, hex_hash)) = stored_tag.split_once(':') {
        if let Ok(prev_len) = len_str.parse::<usize>() {
            if current_prefix_bytes.len() < prev_len {
                return false;
            }
            let mut h = Sha256::new();
            h.update(&current_prefix_bytes[..prev_len]);
            return hex::encode(h.finalize()) == hex_hash;
        }
    }
    let mut h = Sha256::new();
    h.update(current_prefix_bytes);
    hex::encode(h.finalize()) == stored_tag
}

fn file_identity(path: &Path, meta: &std::fs::Metadata) -> Result<String, String> {
    #[cfg(unix)]
    let _ = path;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(format!("{}:{}", meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        Ok(path.to_string_lossy().into_owned())
    }
}

/// Scan an explicitly user-authorized directory for Claude Code and/or Codex JSONL logs.
/// Refuses symlinks pointing outside `authorized_dir`, preserves half-lines across calls,
/// detects file rotation/truncation via `(file_id, prefix_hash)`, and stops I/O immediately on cancel.
pub fn scan_authorized_directory(
    store: &mut OrchestrationStore,
    authorized_dir: &Path,
    account_scope: &str,
    provider_hint: &str, // "claude" | "codex" | "auto"
    cancel: &AtomicBool,
    now: i64,
) -> Result<ScanReport, OrchestrationError> {
    if cancel.load(Ordering::Acquire) {
        return Ok(ScanReport {
            cancelled: true,
            ..ScanReport::default()
        });
    }
    let canon_root = std::fs::canonicalize(authorized_dir).map_err(|_| {
        OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidScanDir")
    })?;
    let mut report = ScanReport::default();
    let mut stack = vec![canon_root.clone()];

    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Acquire) {
            report.cancelled = true;
            return Ok(report);
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if cancel.load(Ordering::Acquire) {
                report.cancelled = true;
                return Ok(report);
            }
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                report.symlinks_skipped += 1;
                continue;
            }
            if meta.is_dir() {
                if path.canonicalize().is_ok_and(|canonical| canonical == path) {
                    stack.push(path);
                }

                continue;
            }
            if !meta.is_file()
                || !single_link(&meta)
                || path.extension().and_then(|e| e.to_str()) != Some("jsonl")
            {
                continue;
            }
            scan_single_jsonl(
                store,
                &canon_root,
                &path,
                account_scope,
                provider_hint,
                cancel,
                now,
                &mut report,
            )?;
        }
    }
    report.cancelled |= cancel.load(Ordering::Acquire);
    Ok(report)
}

fn scan_single_jsonl(
    store: &mut OrchestrationStore,
    root: &Path,
    path: &Path,
    account_scope: &str,
    provider_hint: &str,
    cancel: &AtomicBool,
    now: i64,
    report: &mut ScanReport,
) -> Result<(), OrchestrationError> {
    if cancel.load(Ordering::Acquire) {
        report.cancelled = true;
        return Ok(());
    }
    let mut file = open_log(root, path).map_err(|_| {
        OrchestrationError::new(ErrorCode::RuntimeUnavailable, false, "orch.error.scanOpen")
    })?;
    let meta = file.metadata().map_err(|_| {
        OrchestrationError::new(ErrorCode::RuntimeUnavailable, false, "orch.error.scanStat")
    })?;
    let fid = file_identity(path, &meta).map_err(|_| {
        OrchestrationError::new(ErrorCode::RuntimeUnavailable, false, "orch.error.scanStat")
    })?;
    let file_len = meta.len();
    let mut prefix_buf = vec![0u8; file_len.min(256) as usize];
    if !prefix_buf.is_empty() {
        file.read_exact(&mut prefix_buf).map_err(|_| {
            OrchestrationError::new(ErrorCode::RuntimeUnavailable, false, "orch.error.scanOpen")
        })?;
    }
    let current_prefix = sha256_prefix_tagged(&prefix_buf);

    let prev: Option<(i64, i64, String, Option<String>)> = store
        .conn
        .query_row(
            "SELECT generation, byte_offset, prefix_hash, last_cumulative_json
             FROM usage_scan_cursors WHERE account_scope = ?1 AND file_id = ?2",
            params![account_scope, fid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|e| store_err("read scan cursor failed", e))?;

    let (generation, mut offset, mut codex_cur) = match prev {
        Some((gen_n, off, pref, cum_json))
            if (off as u64) <= file_len
                && (off == 0 || prefix_matches_previous(&prefix_buf, &pref)) =>
        {
            let cur = cum_json
                .as_deref()
                .and_then(|s| serde_json::from_str::<CodexCumulativeCursor>(s).ok())
                .unwrap_or_default();
            (gen_n, off as u64, cur)
        }
        Some((gen_n, _, _, _)) => {
            // File rotated or truncated -> start new file generation from byte 0.
            (gen_n + 1, 0u64, CodexCumulativeCursor::default())
        }
        None => (1, 0u64, CodexCumulativeCursor::default()),
    };

    if offset >= file_len {
        return Ok(());
    }
    file.seek(SeekFrom::Start(offset)).map_err(|_| {
        OrchestrationError::new(ErrorCode::RuntimeUnavailable, false, "orch.error.scanSeek")
    })?;
    let mut reader = BufReader::with_capacity(64 * 1024, file.take(file_len - offset));
    let mut line_bytes = Vec::new();
    report.files_scanned += 1;
    let mut line_no = codex_cur.line_no;
    loop {
        let (len, oversized) = match read_line(
            &mut reader,
            &mut line_bytes,
            MAX_SCAN_LINE_BYTES,
            cancel,
        )
        .map_err(|_| {
            OrchestrationError::new(ErrorCode::RuntimeUnavailable, false, "orch.error.scanOpen")
        })? {
            ScanLine::Complete { len, oversized } => (len, oversized),
            ScanLine::Partial => {
                report.partial_lines_deferred += 1;
                break;
            }
            ScanLine::Cancelled => {
                report.cancelled = true;
                break;
            }
            ScanLine::Eof => break,
        };
        offset += len;
        line_no += 1;
        codex_cur.line_no = line_no;
        if oversized {
            report.malformed_lines_skipped += 1;
            continue;
        }
        if line_bytes.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_slice::<Value>(&line_bytes) else {
            report.malformed_lines_skipped += 1;
            continue;
        };

        let parsed = if provider_hint == "claude"
            || (provider_hint == "auto" && val.get("message").is_some())
        {
            parse_claude_jsonl_entry(&val, account_scope, &fid, generation, line_no, now)
        } else {
            parse_codex_jsonl_entry(
                &val,
                account_scope,
                &fid,
                generation,
                line_no,
                &mut codex_cur,
                now,
            )
        };

        for item in parsed {
            store.upsert_canonical_usage(&item, now)?;
            report.records_upserted += 1;
        }
    }

    let cum_json = serde_json::to_string(&codex_cur).ok();
    store
        .conn
        .execute(
            "INSERT INTO usage_scan_cursors
             (account_scope, file_id, generation, byte_offset, prefix_hash, last_cumulative_json, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(account_scope, file_id) DO UPDATE SET
               generation = excluded.generation,
               byte_offset = excluded.byte_offset,
               prefix_hash = excluded.prefix_hash,
               last_cumulative_json = excluded.last_cumulative_json,
               updated_at_ms = excluded.updated_at_ms",
            params![
                account_scope,
                fid,
                generation,
                offset as i64,
                current_prefix,
                cum_json,
                now
            ],
        )
        .map_err(|e| store_err("save scan cursor failed", e))?;
    Ok(())
}

/// Parse one Claude Code JSONL record (matching T3 Code `claudeUsage.ts` T6):
/// - Skips `<synthetic>` model entries.
/// - Keyed by `claude:<account>:<session>:<message.id>:<requestId>` so duplicate streaming snapshots
///   merge channel-wise via MAX instead of double-counting.
/// - Splits nested advisor tool usage into `category = "advisor"`.
fn parse_claude_jsonl_entry(
    val: &Value,
    account_scope: &str,
    file_id: &str,
    generation: i64,
    line_no: usize,
    fallback_ts: i64,
) -> Vec<CanonicalUsageInput> {
    let mut out = Vec::new();
    let Some(msg) = val.get("message") else {
        return out;
    };
    let model = msg
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if model.is_empty() || model == "<synthetic>" {
        return out;
    }
    let Some(usage) = msg.get("usage") else {
        return out;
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
    let total_cw = usage
        .get("cache_creation_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cw_1h = usage
        .pointer("/cache_creation/ephemeral_1h_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(total_cw);
    let cw_5m = total_cw.saturating_sub(cw_1h);
    let output = usage
        .get("output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);

    out.push(CanonicalUsageInput {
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
        cache_write_5m: cw_5m,
        cache_write_1h: cw_1h,
        output,
        reasoning: 0,
        usage_quality: "confirmed".into(),
        reported_cost_nano: None,
        observed_at_ms,
        correction_reason: None,
    });

    // Optional advisor sub-call split (T6).
    if let Some(adv) = usage.get("advisor_usage") {
        let adv_model = adv
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or(model)
            .to_string();
        out.push(CanonicalUsageInput {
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
            cache_write_5m: adv
                .get("cache_creation_input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            cache_write_1h: 0,
            output: adv
                .get("output_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            reasoning: 0,
            usage_quality: "confirmed".into(),
            reported_cost_nano: None,
            observed_at_ms,
            correction_reason: None,
        });
    }
    out
}

/// Parse one Codex JSONL record (matching T3 Code `codexUsage.ts` T6):
/// - Suppresses copied fork history (`copied_from_fork == true`).
/// - Prefers explicit `response_id` request entries.
/// - Computes positive deltas from cumulative `token_count` snapshots and marks resets/negative
///   deltas as `ambiguous` instead of double-counting or dropping them.
fn parse_codex_jsonl_entry(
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
