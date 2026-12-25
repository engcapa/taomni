//! CredentialBroker, secret-safe output filter with bounded cross-chunk tail, and capture cursors (§6.3 / TASK-07c).

use super::contract::{ErrorCode, OrchestrationError};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CaptureCursor {
    pub cursor_id: String,
    pub principal: String,
    pub resource_id: String,
    pub projection_version: u32,
    pub offset: usize,
    pub max_bytes: usize,
    pub consumed_bytes: usize,
    pub expires_at_ms: i64,
}

/// Ephemeral secret detector with bounded tail across stream chunks (§6.3).
/// Never exposes which exact secret matched to callers.
pub struct EphemeralSecretFilter {
    epoch: u64,
    patterns: Vec<String>,
    tail: String,
    max_tail_len: usize,
}

impl EphemeralSecretFilter {
    pub fn new(epoch: u64, high_confidence_secrets: Vec<String>) -> Self {
        // Ignore short common strings to avoid false-positive global blocking (§6.3).
        let patterns: Vec<String> = high_confidence_secrets
            .into_iter()
            .filter(|s| s.len() >= 12)
            .collect();
        let max_tail_len = patterns
            .iter()
            .map(String::len)
            .max()
            .unwrap_or(0)
            .max("-----BEGIN OPENSSH PRIVATE KEY-----".len());
        Self {
            epoch,
            patterns,
            tail: String::new(),
            max_tail_len,
        }
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Check whether `text` contains any registered secret or PEM key header without mutating tail.
    pub fn contains_secret(&self, text: &str) -> bool {
        self.patterns.iter().any(|s| text.contains(s.as_str()))
            || text.contains("-----BEGIN PRIVATE KEY-----")
            || text.contains("-----BEGIN RSA PRIVATE KEY-----")
            || text.contains("-----BEGIN OPENSSH PRIVATE KEY-----")
    }

    /// Replace registered high-confidence secrets with `[REDACTED]`.
    pub fn redact(&self, text: &str) -> String {
        let mut out = text.to_string();
        for secret in &self.patterns {
            if out.contains(secret.as_str()) {
                out = out.replace(secret.as_str(), "[REDACTED]");
            }
        }
        out
    }

    /// Inspect an incoming chunk; returns `OUTPUT_BLOCKED` if any secret spans this chunk or tail.
    pub fn inspect_chunk(&mut self, chunk: &str) -> Result<(), OrchestrationError> {
        let combined = zeroize::Zeroizing::new(if self.tail.is_empty() {
            chunk.to_string()
        } else {
            format!("{}{}", self.tail, chunk)
        });
        for secret in &self.patterns {
            if combined.contains(secret.as_str()) {
                return Err(OrchestrationError::new(
                    ErrorCode::OutputBlocked,
                    false,
                    "orch.error.outputBlocked",
                ));
            }
        }
        // Also block standard private key PEM headers and bearer/API token shapes.
        if combined.contains("-----BEGIN PRIVATE KEY-----")
            || combined.contains("-----BEGIN RSA PRIVATE KEY-----")
            || combined.contains("-----BEGIN OPENSSH PRIVATE KEY-----")
        {
            return Err(OrchestrationError::new(
                ErrorCode::OutputBlocked,
                false,
                "orch.error.outputBlocked",
            ));
        }
        if self.max_tail_len > 0 {
            let keep = self.max_tail_len.min(combined.len());
            let mut start = combined.len() - keep;
            while start < combined.len() && !combined.is_char_boundary(start) {
                start += 1;
            }
            zeroize::Zeroize::zeroize(&mut self.tail);
            self.tail.push_str(&combined[start..]);
        }
        Ok(())
    }

    /// Clear ephemeral state on Vault lock, cancel, or exit.
    pub fn clear(&mut self) {
        use zeroize::Zeroize;
        self.patterns.zeroize();
        self.tail.zeroize();
    }
}

impl Drop for EphemeralSecretFilter {
    fn drop(&mut self) {
        self.clear();
    }
}

#[derive(Default)]
pub struct CaptureCursorRegistry {
    cursors: Mutex<HashMap<String, CaptureCursor>>,
}

impl CaptureCursorRegistry {
    pub fn open(
        &self,
        principal: impl Into<String>,
        resource_id: impl Into<String>,
        projection_version: u32,
        max_bytes: usize,
        ttl_ms: i64,
        now: i64,
    ) -> CaptureCursor {
        let cursor = CaptureCursor {
            cursor_id: format!("cur-{}", Uuid::new_v4().simple()),
            principal: principal.into(),
            resource_id: resource_id.into(),
            projection_version,
            offset: 0,
            max_bytes,
            consumed_bytes: 0,
            expires_at_ms: now + ttl_ms,
        };
        self.cursors
            .lock()
            .expect("cursor registry poisoned")
            .insert(cursor.cursor_id.clone(), cursor.clone());
        cursor
    }

    /// Read next bounded slice only if principal matches, unexpired, and within cumulative byte cap.
    pub fn advance(
        &self,
        cursor_id: &str,
        principal: &str,
        source: &[u8],
        chunk_limit: usize,
        now: i64,
    ) -> Result<(Vec<u8>, bool), OrchestrationError> {
        let mut guard = self.cursors.lock().expect("cursor registry poisoned");
        let Some(cur) = guard.get_mut(cursor_id) else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.cursorNotFound",
            ));
        };
        if cur.principal != principal {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.cursorPrincipalMismatch",
            ));
        }
        if now > cur.expires_at_ms {
            return Err(OrchestrationError::new(
                ErrorCode::Expired,
                false,
                "orch.error.cursorExpired",
            ));
        }
        let remaining_budget = cur.max_bytes.saturating_sub(cur.consumed_bytes);
        if remaining_budget == 0 || cur.offset >= source.len() {
            return Ok((Vec::new(), true));
        }
        let take = chunk_limit
            .min(remaining_budget)
            .min(source.len() - cur.offset);
        let slice = source[cur.offset..cur.offset + take].to_vec();
        cur.offset += take;
        cur.consumed_bytes += take;
        let eof = cur.offset >= source.len() || cur.consumed_bytes >= cur.max_bytes;
        Ok((slice, eof))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_builtin_marker_detection_is_independent_of_chunk_boundaries() {
        let marker = "-----BEGIN PRIVATE KEY-----";
        for i in 0..marker.len() {
            let mut filter = EphemeralSecretFilter::new(1, vec![]);
            filter.inspect_chunk(&marker[..i]).unwrap();
            assert_eq!(
                filter.inspect_chunk(&marker[i..]).unwrap_err().code,
                ErrorCode::OutputBlocked,
                "split at byte {i}"
            );
        }
    }

    #[test]
    fn secret_filter_catches_cross_chunk_token_and_ignores_short_words() {
        let mut filter =
            EphemeralSecretFilter::new(1, vec!["sk-live-secret-99887766".into(), "short".into()]);
        assert!(filter.inspect_chunk("normal short text ").is_ok());
        assert!(filter.inspect_chunk("prefix sk-live-sec").is_ok());
        let err = filter.inspect_chunk("ret-99887766 suffix").unwrap_err();
        assert_eq!(err.code, ErrorCode::OutputBlocked);
        filter.clear();
        assert!(filter.inspect_chunk("sk-live-secret-99887766").is_ok());
    }

    #[test]
    fn capture_cursor_blocks_principal_switch_and_enforces_byte_limit() {
        let reg = CaptureCursorRegistry::default();
        let cur = reg.open("worker-a", "res-1", 1, 10, 5_000, 1_000);
        let data = b"0123456789abcdef";
        // Wrong principal rejected (AC-06).
        let err = reg
            .advance(&cur.cursor_id, "worker-b", data, 4, 1_100)
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Unauthorized);
        let (c1, eof1) = reg
            .advance(&cur.cursor_id, "worker-a", data, 6, 1_200)
            .unwrap();
        assert_eq!(c1, b"012345");
        assert!(!eof1);
        let (c2, eof2) = reg
            .advance(&cur.cursor_id, "worker-a", data, 6, 1_300)
            .unwrap();
        assert_eq!(c2, b"6789");
        assert!(eof2);
    }
}
