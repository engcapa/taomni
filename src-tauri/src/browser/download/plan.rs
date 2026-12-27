//! Pure response planning: decide whether a response may be appended to an
//! existing partial, restarts from zero, completes an existing full partial,
//! or must be rejected before any byte of the body touches disk.
//!
//! No I/O happens here so every range/validator/encoding/digest rule can be
//! unit tested without sockets. The worker in `transfer` executes the plan.

use super::http::{self, ContentRange, HeaderMeta, StatusFailure};
use crate::browser::model::{BrowserError, ErrorCode};

/// Identity recorded for the bytes currently in the partial file.
#[derive(Debug, Clone, Default)]
pub(crate) struct RecordedIdentity {
    pub expected_total: Option<u64>,
    pub expected_sha256: Option<String>,
    pub digest_source: Option<String>,
    pub etag: Option<String>,
    pub strong_etag: Option<String>,
    pub last_modified: Option<String>,
    pub content_type: Option<String>,
    pub content_encoding: Option<String>,
}

/// Identity to persist after accepting a response.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct PlannedIdentity {
    pub expected_total: Option<u64>,
    pub expected_sha256: Option<String>,
    pub digest_source: Option<String>,
    pub etag: Option<String>,
    pub strong_etag: Option<String>,
    pub last_modified: Option<String>,
    pub content_type: Option<String>,
    pub content_encoding: Option<String>,
}

impl PlannedIdentity {
    fn from_recorded(recorded: &RecordedIdentity) -> Self {
        Self {
            expected_total: recorded.expected_total,
            expected_sha256: recorded.expected_sha256.clone(),
            digest_source: recorded.digest_source.clone(),
            etag: recorded.etag.clone(),
            strong_etag: recorded.strong_etag.clone(),
            last_modified: recorded.last_modified.clone(),
            content_type: recorded.content_type.clone(),
            content_encoding: recorded.content_encoding.clone(),
        }
    }

    /// The accepted response is authoritative for the representation's
    /// validators: a response without ETag clears any driver hint so a later
    /// append never requires a validator the server did not actually send.
    fn refresh_validators(&mut self, headers: &HeaderMeta) {
        self.etag = headers.etag.clone();
        self.strong_etag = headers.strong_etag.clone();
        self.last_modified = headers.last_modified.clone();
        self.content_type = headers.content_type.clone();
        // Only identity/no encoding is ever accepted for a managed GET.
        self.content_encoding = None;
    }
}

#[derive(Debug, Clone)]
pub(crate) struct AttemptInput<'a> {
    /// Actual length of the existing partial file at the start of this try.
    pub resume_offset: u64,
    /// Length hint from the native driver metadata, used only for a fresh GET.
    pub offer_total: Option<u64>,
    pub recorded: &'a RecordedIdentity,
}

pub(crate) struct ResponseFacts<'a> {
    pub status: u16,
    pub content_length: Option<u64>,
    pub content_range: Option<&'a str>,
    pub headers: &'a HeaderMeta,
    pub redirect_reason: Option<&'static str>,
}

#[derive(Debug, Clone)]
pub(crate) enum AttemptPlan {
    /// Write the body from byte zero. `restarted` is true when a resumed
    /// request was answered with a full 200 (server ignored Range or the
    /// resource changed).
    Fresh {
        total: Option<u64>,
        segment: Option<u64>,
        restarted: bool,
        identity: PlannedIdentity,
    },
    /// Append the body after `offset` bytes that are already on disk.
    Append {
        offset: u64,
        total: u64,
        segment: u64,
        identity: PlannedIdentity,
    },
    /// The server rejected the range with 416 although the partial length
    /// matches a known total. The caller hashes the partial and only publishes
    /// when a digest verifies.
    VerifyExisting {
        total: u64,
        expected_sha256: Option<String>,
        identity: PlannedIdentity,
    },
    /// The partial cannot be safely continued; the user must explicitly
    /// restart from zero (nothing on disk is modified by this outcome).
    RestartRequired {
        reason: &'static str,
        error: BrowserError,
    },
    Failed {
        error: BrowserError,
    },
    NeedsSource {
        error: BrowserError,
    },
}

fn failure(code: ErrorCode, retryable: bool, detail: &str) -> BrowserError {
    BrowserError::new(code, retryable).detail(detail)
}

fn restart(reason: &'static str) -> AttemptPlan {
    AttemptPlan::RestartRequired {
        reason,
        error: BrowserError::new(ErrorCode::SourceChanged, true).detail(reason),
    }
}

/// Decide what to do with a response received for `input`. The partial file
/// is never touched here; callers only modify it after an accept plan.
pub(crate) fn plan_attempt(input: &AttemptInput<'_>, facts: &ResponseFacts<'_>) -> AttemptPlan {
    match facts.status {
        200 => plan_full(input, facts),
        206 => plan_partial(input, facts),
        416 => plan_unsatisfied(input, facts),
        300..=399 => AttemptPlan::Failed {
            error: redirect_failure(facts.redirect_reason),
        },
        other => match http::status_failure(other) {
            Some(StatusFailure::NeedsSource(error)) => AttemptPlan::NeedsSource { error },
            Some(StatusFailure::Failed(error)) => AttemptPlan::Failed { error },
            None => AttemptPlan::Failed {
                error: failure(ErrorCode::Unavailable, false, "http-status"),
            },
        },
    }
}

fn redirect_failure(reason: Option<&'static str>) -> BrowserError {
    match reason {
        Some(detail @ ("redirect-scheme" | "redirect-credentials" | "redirect-reserved")) => {
            BrowserError::new(ErrorCode::PolicyDenied, false).detail(detail)
        }
        Some(detail @ "redirect-limit") => {
            BrowserError::new(ErrorCode::InvalidUrl, false).detail(detail)
        }
        Some(detail) => BrowserError::new(ErrorCode::InvalidUrl, false).detail(detail),
        None => BrowserError::new(ErrorCode::InvalidUrl, false).detail("redirect"),
    }
}

fn response_digest(headers: &HeaderMeta) -> Result<Option<String>, BrowserError> {
    headers.digest_sha256.clone()
}

/// Accept a full `200` response. With existing bytes this is an explicit
/// restart from zero: the response identity is re-recorded and the caller
/// truncates the partial only after all header checks passed.
fn plan_full(input: &AttemptInput<'_>, facts: &ResponseFacts<'_>) -> AttemptPlan {
    if facts.content_range.is_some() {
        return restart("unexpected-content-range");
    }
    // Identity of the representation: the native response recorded a MIME
    // type; a replay that returns a different one (for example an HTML login
    // or error page for a binary download) must never write, truncate a safe
    // partial, or replace the old target. Applies to both fresh transfers and
    // 200 restarts of a ranged request. User-intended HTML downloads match
    // their own recorded `text/html` and remain allowed.
    if let Some(expected_mime) = input.recorded.content_type.as_deref() {
        let matches = facts
            .headers
            .content_type
            .as_deref()
            .is_some_and(|current| http::same_content_type(expected_mime, current));
        if !matches {
            return AttemptPlan::NeedsSource {
                error: failure(ErrorCode::SourceChanged, true, "content-type-changed"),
            };
        }
    }
    let resume = input.resume_offset > 0;
    if let Some(encoding) = &facts.headers.content_encoding {
        return if resume {
            restart("content-encoding-changed")
        } else {
            AttemptPlan::Failed {
                error: failure(ErrorCode::IntegrityFailed, false, "content-encoding")
                    .detail(encoding_suffix(encoding)),
            }
        };
    }
    let digest = match response_digest(facts.headers) {
        Ok(digest) => digest,
        Err(error) => return AttemptPlan::Failed { error },
    };
    let recorded = input.recorded;
    if !resume {
        let hint = recorded.expected_total.or(input.offer_total);
        let length = facts.content_length;
        if let (Some(hint), Some(length)) = (hint, length) {
            if hint != length {
                return restart("size-changed");
            }
        }
        if let Some(reason) = fresh_validator_conflict(recorded, facts.headers) {
            return restart(reason);
        }
        let mut identity = PlannedIdentity::from_recorded(recorded);
        match (&recorded.expected_sha256, digest) {
            (Some(expected), Some(actual)) if expected != &actual => {
                return restart("digest-changed");
            }
            (None, Some(actual)) => {
                identity.expected_sha256 = Some(actual);
                identity.digest_source = Some("response".into());
            }
            _ => {}
        }
        identity.expected_total = length.or(hint);
        identity.refresh_validators(facts.headers);
        // A first GET from byte zero is never itself a restart; an explicit
        // whole-file Retry sets the task's restart fact before this response,
        // and the worker preserves it.
        return AttemptPlan::Fresh {
            total: identity.expected_total,
            segment: length,
            restarted: false,
            identity,
        };
    }
    // A 200 to a Range request: the server ignored Range or the representation
    // changed. Restart from zero and re-record the response identity.
    let mut identity = PlannedIdentity::from_recorded(recorded);
    let conflict = validators_conflict(recorded, facts.headers);
    // Only a response-derived hint follows a changed representation. A
    // digest required by the native offer (including legacy unknown provenance)
    // remains a condition for publication even when Range was ignored.
    let pinned =
        recorded.expected_sha256.is_some() && recorded.digest_source.as_deref() != Some("response");
    if pinned {
        if digest
            .as_ref()
            .is_some_and(|actual| Some(actual) != recorded.expected_sha256.as_ref())
        {
            return restart("digest-changed");
        }
    } else if let Some(actual) = digest {
        identity.expected_sha256 = Some(actual);
        identity.digest_source = Some("response".into());
    } else if conflict {
        // The old expected digest described a different representation.
        identity.expected_sha256 = None;
        identity.digest_source = None;
    }
    identity.expected_total = facts.content_length;
    identity.refresh_validators(facts.headers);
    AttemptPlan::Fresh {
        total: identity.expected_total,
        segment: facts.content_length,
        restarted: true,
        identity,
    }
}

fn encoding_suffix(_encoding: &str) -> &'static str {
    "content-encoding"
}

/// Accept only a complete, strictly matching `206` remainder.
fn plan_partial(input: &AttemptInput<'_>, facts: &ResponseFacts<'_>) -> AttemptPlan {
    let recorded = input.recorded;
    let offset = input.resume_offset;
    let Some(raw_range) = facts.content_range else {
        return restart("missing-content-range");
    };
    let range = match http::parse_content_range(raw_range) {
        Some(ContentRange::Range { start, end, total }) => (start, end, total),
        _ => return restart("invalid-content-range"),
    };
    let (start, end, total) = range;
    if start != offset {
        return restart("range-start-mismatch");
    }
    let Some(total) = total else {
        return restart("range-total-missing");
    };
    if let Some(expected) = recorded.expected_total {
        if expected != total {
            return restart("range-total-mismatch");
        }
    }
    if end + 1 != total {
        return restart("range-end-mismatch");
    }
    let segment = total - offset;
    if let Some(length) = facts.content_length {
        if length != segment {
            return restart("range-length-mismatch");
        }
    }
    let resuming = offset > 0;
    if facts.headers.content_encoding.is_some() {
        return if resuming {
            restart("content-encoding-changed")
        } else {
            AttemptPlan::Failed {
                error: failure(ErrorCode::IntegrityFailed, false, "content-encoding"),
            }
        };
    }
    if resuming {
        if let Some(reason) = identity_conflict(recorded, facts.headers) {
            return restart(reason);
        }
    }
    let digest = match response_digest(facts.headers) {
        Ok(digest) => digest,
        Err(error) => return AttemptPlan::Failed { error },
    };
    let mut identity = PlannedIdentity::from_recorded(recorded);
    if resuming {
        match (recorded.expected_sha256.as_ref(), digest) {
            (Some(expected), Some(actual)) if expected != &actual => {
                return restart("digest-changed");
            }
            (None, Some(actual)) => {
                identity.expected_sha256 = Some(actual);
                identity.digest_source = Some("response".into());
            }
            _ => {}
        }
    } else {
        // First request answered with a partial range: only a full 0..total-1
        // representation is acceptable.
        if let Some(expected_mime) = recorded.content_type.as_deref() {
            let matches = facts
                .headers
                .content_type
                .as_deref()
                .is_some_and(|current| http::same_content_type(expected_mime, current));
            if !matches {
                return AttemptPlan::NeedsSource {
                    error: failure(ErrorCode::SourceChanged, true, "content-type-changed"),
                };
            }
        }
        if let Some(reason) = fresh_validator_conflict(recorded, facts.headers) {
            return restart(reason);
        }
        let hint = recorded.expected_total.or(input.offer_total);
        if let Some(hint) = hint {
            if hint != total {
                return restart("size-changed");
            }
        }
        match (recorded.expected_sha256.as_ref(), digest) {
            (Some(expected), Some(actual)) if expected != &actual => {
                return restart("digest-changed");
            }
            (None, Some(actual)) => {
                identity.expected_sha256 = Some(actual);
                identity.digest_source = Some("response".into());
            }
            _ => {}
        }
    }
    identity.expected_total = Some(total);
    identity.refresh_validators(facts.headers);
    if resuming {
        AttemptPlan::Append {
            offset,
            total,
            segment,
            identity,
        }
    } else {
        AttemptPlan::Fresh {
            total: Some(total),
            segment: Some(segment),
            restarted: false,
            identity,
        }
    }
}

/// Interpret a `416`. A complete partial of known length may only proceed to
/// verification when a SHA-256 digest is available; anything else requires an
/// explicit restart (or a new source when the resource shrank).
fn plan_unsatisfied(input: &AttemptInput<'_>, facts: &ResponseFacts<'_>) -> AttemptPlan {
    let recorded = input.recorded;
    let offset = input.resume_offset;
    if offset == 0 {
        return restart("range-unsatisfiable");
    }
    let range_total = match facts.content_range {
        None => None,
        Some(raw) => match http::parse_content_range(raw) {
            Some(ContentRange::Unsatisfied { total }) => total,
            _ => return restart("invalid-content-range"),
        },
    };
    if let (Some(expected), Some(total)) = (recorded.expected_total, range_total) {
        if expected != total {
            return restart("range-total-mismatch");
        }
    }
    let Some(total) = recorded.expected_total.or(range_total) else {
        return restart("range-total-unknown");
    };
    if offset > total {
        return restart("partial-too-large");
    }
    if offset < total {
        return restart("range-unsatisfiable");
    }
    if facts.headers.content_encoding.is_some() {
        return restart("content-encoding-changed");
    }
    if let Some(reason) = identity_conflict(recorded, facts.headers) {
        return restart(reason);
    }
    let digest = match response_digest(facts.headers) {
        Ok(digest) => digest,
        Err(error) => return AttemptPlan::Failed { error },
    };
    if let (Some(expected), Some(actual)) = (recorded.expected_sha256.as_ref(), digest.as_ref()) {
        if expected != actual {
            return restart("digest-changed");
        }
    }
    let expected_sha256 = digest.or_else(|| recorded.expected_sha256.clone());
    let mut identity = PlannedIdentity::from_recorded(recorded);
    identity.expected_total = Some(total);
    if let Some(digest) = &expected_sha256 {
        if identity.expected_sha256.is_none() {
            identity.digest_source = Some("response".into());
        }
        identity.expected_sha256 = Some(digest.clone());
    }
    identity.refresh_validators(facts.headers);
    AttemptPlan::VerifyExisting {
        total,
        expected_sha256,
        identity,
    }
}

/// Validator identity mismatch while appending to existing bytes.
fn identity_conflict(recorded: &RecordedIdentity, headers: &HeaderMeta) -> Option<&'static str> {
    if let Some(strong) = &recorded.strong_etag {
        match &headers.etag {
            Some(etag) if etag == strong => {}
            Some(_) => return Some("validator-changed"),
            None => return Some("validator-missing"),
        }
    } else if let (Some(previous), Some(current)) = (&recorded.etag, &headers.etag) {
        if previous != current {
            return Some("validator-changed");
        }
    }
    if let (Some(previous), Some(current)) = (&recorded.last_modified, &headers.last_modified) {
        if previous != current {
            return Some("last-modified-changed");
        }
    }
    if let (Some(previous), Some(current)) = (&recorded.content_type, &headers.content_type) {
        if !http::same_content_type(previous, current) {
            return Some("content-type-changed");
        }
    }
    None
}

/// Whether a 200 restart response describes a different representation than
/// the bytes already on disk.
fn validators_conflict(recorded: &RecordedIdentity, headers: &HeaderMeta) -> bool {
    if let (Some(previous), Some(current)) = (&recorded.etag, &headers.etag) {
        if previous != current {
            return true;
        }
    }
    if let (Some(previous), Some(current)) = (&recorded.last_modified, &headers.last_modified) {
        if previous != current {
            return true;
        }
    }
    if let (Some(previous), Some(current)) = (&recorded.content_type, &headers.content_type) {
        if !http::same_content_type(previous, current) {
            return true;
        }
    }
    false
}

/// Strict validator identity for a fresh response against the native
/// response's recorded validators: a different OR missing ETag when one was
/// recorded means the representation cannot be proven identical (for example
/// a login page or a regenerated file with a new ETag); last-modified is
/// compared when both sides provide it.
fn fresh_validator_conflict(
    recorded: &RecordedIdentity,
    headers: &HeaderMeta,
) -> Option<&'static str> {
    if let Some(expected) = recorded.etag.as_deref() {
        match headers.etag.as_deref() {
            Some(actual) if actual == expected => {}
            _ => return Some("validator-changed"),
        }
    }
    if let (Some(previous), Some(current)) = (
        recorded.last_modified.as_deref(),
        headers.last_modified.as_deref(),
    ) {
        if previous != current {
            return Some("last-modified-changed");
        }
    }
    None
}

#[cfg(test)]
#[path = "tests/plan.rs"]
mod tests;
