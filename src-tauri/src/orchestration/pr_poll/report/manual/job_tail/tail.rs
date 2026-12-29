//! An ephemeral byte-range query, never an artifact. Do not materialize
//! a job log, an archive, a resumable file or a signed URL on disk.
use super::*;
use crate::orchestration::pr_poll::report::feedback;
use reqwest::header::{CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, HeaderMap};
use zeroize::Zeroizing;

pub(super) const LIMIT: usize = 128 * 1024;
const MAX_LINE: usize = 240;
const MAX_ROWS: usize = 8;

pub(super) struct Slice {
    pub start: u64,
    pub size: usize,
    pub total: u64,
}

fn header<'a>(headers: &'a HeaderMap, key: reqwest::header::HeaderName) -> Result<Option<&'a str>> {
    if headers.get_all(&key).iter().count() > 1 {
        return Err(unavailable());
    }
    headers
        .get(key)
        .map(|v| v.to_str().map_err(|_| unavailable()))
        .transpose()
}

pub(super) fn span(code: u16, headers: &HeaderMap) -> Result<Slice> {
    if header(headers, CONTENT_ENCODING)?.is_some_and(|s| !s.eq_ignore_ascii_case("identity"))
        || header(headers, CONTENT_TYPE)?.is_some_and(|s| {
            !matches!(
                s.split(';').next().unwrap_or("").trim(),
                "text/plain" | "application/octet-stream"
            )
        })
    {
        return Err(unavailable());
    }
    let length = header(headers, CONTENT_LENGTH)?
        .map(|v| {
            if !source::canonical(v) {
                return Err(unavailable());
            }
            v.parse::<usize>().map_err(|_| unavailable())
        })
        .transpose()?;
    let range = header(headers, CONTENT_RANGE)?;
    match (code, range) {
        (200, None) => {
            let size = length.filter(|n| *n <= LIMIT).ok_or_else(unavailable)?;
            Ok(Slice {
                start: 0,
                size,
                total: size as u64,
            })
        }
        (206, Some(text)) => {
            let (part, total) = text
                .strip_prefix("bytes ")
                .and_then(|s| s.split_once('/'))
                .ok_or_else(unavailable)?;
            if !source::canonical(total) {
                return Err(unavailable());
            }
            let total = total.parse::<u64>().map_err(|_| unavailable())?;
            let start = total.saturating_sub(LIMIT as u64);
            let size = (total - start) as usize;
            if part != format!("{start}-{}", total - 1) || length.is_some_and(|n| n != size) {
                return Err(unavailable());
            }
            Ok(Slice { start, size, total })
        }
        _ => Err(unavailable()),
    }
}

pub(super) async fn receive(
    mut response: reqwest::Response,
    progress: &Progress,
    secret: Option<&str>,
) -> Result<Value> {
    let slice = span(response.status().as_u16(), response.headers())?;
    progress.change("receiving", 0, Some(slice.size))?;
    let mut bytes = Zeroizing::new(Vec::with_capacity(slice.size));
    while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
        if chunk.len() > slice.size.saturating_sub(bytes.len()) {
            return Err(unavailable());
        }
        bytes.extend_from_slice(&chunk);
        progress.change("receiving", bytes.len(), Some(slice.size))?;
    }
    progress.change("verifying", bytes.len(), Some(slice.size))?;
    extract(&slice, &bytes, secret)
}

fn candidate(line: &str) -> Option<(&'static str, &str)> {
    let line = match line.split_once(' ') {
        Some((at, rest)) if at.len() <= 40 && chrono::DateTime::parse_from_rfc3339(at).is_ok() => {
            rest
        }
        _ => line,
    };
    for (prefix, severity) in [
        ("##[error]", "error"),
        ("##[warning]", "warning"),
        ("error:", "error"),
        ("Error:", "error"),
        ("ERROR:", "error"),
        ("fatal:", "error"),
        ("FAIL ", "error"),
        ("AssertionError:", "error"),
        ("warning:", "warning"),
    ] {
        if let Some(text) = line.strip_prefix(prefix) {
            return Some((severity, text.trim()));
        }
    }
    None
}

pub(super) fn extract(slice: &Slice, bytes: &[u8], secret: Option<&str>) -> Result<Value> {
    if bytes.is_empty() || bytes.len() != slice.size || bytes.contains(&0) {
        return Err(unavailable());
    }
    // The first visible line of a partial response can begin inside a
    // credential, an escape sequence or a multi-byte character. Drop it.
    let start = if slice.start == 0 {
        0
    } else {
        bytes
            .iter()
            .position(|b| *b == b'\n')
            .map_or(bytes.len(), |i| i + 1)
    };
    let text = std::str::from_utf8(&bytes[start..]).map_err(|_| unavailable())?;
    let mut rows = Vec::new();
    let mut withheld = 0;
    let mut omitted = 0;
    let screen = feedback::LogScreen::new(secret);
    for (index, line) in text.lines().rev().enumerate() {
        let Some((level, message)) = candidate(line) else {
            continue;
        };
        if line.len() > 320
            || message.is_empty()
            || message.len() > MAX_LINE
            || !screen.allowed(line, message)
            || message.contains(['/', ':', '=', '%', '?', '&', '#', '$', '*', '|', '`'])
            || message.split_whitespace().any(|s| s.len() > 48)
        {
            withheld += 1;
            continue;
        }
        if rows.len() >= MAX_ROWS {
            omitted += 1;
            continue;
        }
        rows.push(json!({"fromEnd":index+1,"level":level,"text":message}));
    }
    Ok(
        json!({"sourceBytes":slice.total.to_string(),"received":bytes.len(),"partial":slice.start>0,
        "withheld":withheld,"omitted":omitted,"rows":rows}),
    )
}
