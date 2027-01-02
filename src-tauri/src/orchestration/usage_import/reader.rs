//! Directory iteration, file reads, JSON parsing and hashing run outside
//! the profile writer. Retain only one batch of complete lines.
use super::cursor::{Batch, Cursor, Sink, previous_key};
use super::*;
use crate::orchestration::{
    directory_identity::directory_id,
    json_fields,
    local_document::file_identity,
    usage_codex::Channels,
    usage_ledger::cache_write::Basis,
    usage_scan_io::{ScanLine, open_log, read_line, single_link},
    usage_scanner::{CodexCumulativeCursor, parse_claude_jsonl_entry, parse_codex_jsonl_entry},
};
use std::{
    fs::{self, File},
    io::{BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const LINE_LIMIT: usize = 2 * 1024 * 1024;
const BATCH_BYTES: u64 = 1024 * 1024;
const BATCH_LINES: usize = 64;
const TAIL: u64 = 4096;

pub(super) struct Directory {
    pub path: PathBuf,
    requested: PathBuf,
    pub identity: String,
}

impl Directory {
    pub fn new(input: &Path) -> Result<Self> {
        let invalid =
            || OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidScanDir");
        if !input.is_absolute() || !input.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(invalid());
        }
        let path = input.canonicalize().map_err(|_| invalid())?;
        let identity = directory_id(&path).map_err(|_| invalid())?;
        let root = Self {
            path,
            identity,
            requested: input.to_owned(),
        };
        root.check()?;
        Ok(root)
    }

    pub(super) fn check(&self) -> Result<()> {
        if !self.requested.symlink_metadata().is_ok_and(|m| m.is_dir())
            || self.requested.canonicalize().map_err(|_| stale())? != self.path
            || directory_id(&self.path).map_err(|_| stale())? != self.identity
        {
            return Err(stale());
        }
        Ok(())
    }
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

fn io(_: std::io::Error) -> OrchestrationError {
    OrchestrationError::new(ErrorCode::RuntimeUnavailable, false, "orch.error.scanOpen")
}
fn boundary(file: &mut File, offset: u64) -> Result<Vec<u8>> {
    let len = offset.min(TAIL);
    file.seek(SeekFrom::Start(offset - len)).map_err(io)?;
    let mut bytes = vec![0; len as usize];
    file.read_exact(&mut bytes).map_err(io)?;
    Ok(bytes)
}

fn extend_tail(tail: &mut Vec<u8>, line: &[u8]) {
    let size = TAIL as usize;
    let slice = &line[line.len().saturating_sub(size - 1)..];
    let cut = (tail.len() + slice.len() + 1).saturating_sub(size);
    tail.drain(..cut);
    tail.extend_from_slice(slice);
    tail.push(b'\n');
}

fn resume(
    previous: Option<&Cursor>,
    file: &mut File,
    file_len: u64,
    prefix: &[u8],
) -> Result<(i64, u64, CodexCumulativeCursor, Vec<u8>)> {
    let Some(old) = previous else {
        return Ok((1, 0, Default::default(), vec![]));
    };
    let offset = u64::try_from(old.offset).map_err(|_| stale())?;
    if old.generation <= 0 {
        return Err(stale());
    }
    if offset <= file_len && (offset == 0 || prefix_matches_previous(prefix, &old.prefix)) {
        let state: CodexCumulativeCursor = old
            .cumulative
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|_| stale())?
            .unwrap_or_default();
        let tail = boundary(file, offset)?;
        if state
            .boundary
            .as_ref()
            .is_none_or(|tag| *tag == hex::encode(Sha256::digest(&tail)))
        {
            return Ok((old.generation, offset, state, tail));
        }
    }
    // Rotation, copy-truncate or replacement of the last committed block.
    Ok((
        old.generation.checked_add(1).ok_or_else(stale)?,
        0,
        Default::default(),
        vec![],
    ))
}

struct Scan<'a> {
    root: &'a Directory,
    account: &'a str,
    provider: &'a str,
    stop: &'a AtomicBool,
    now: i64,
}

impl Scan<'_> {
    fn cancelled(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    fn file(&self, sink: &mut impl Sink, path: &Path, report: &mut ScanReport) -> Result<()> {
        self.root.check()?;
        let mut file = open_log(&self.root.path, path).map_err(io)?;
        let file_len = file.metadata().map_err(io)?.len();
        let fid = file_identity(&file)?;
        let mut original = sink.cursor(self.account, &fid)?;
        // Older Windows cursors used an absolute path. Continue from a
        // matching legacy prefix only once, then use the handle's file ID.
        #[cfg(windows)]
        let legacy = if original.is_none() {
            sink.cursor(self.account, path.to_str().ok_or_else(stale)?)?
        } else {
            None
        };
        #[cfg(not(windows))]
        let legacy: Option<Cursor> = None;
        let mut prefix = vec![0; file_len.min(256) as usize];
        file.read_exact(&mut prefix).map_err(io)?;
        let (generation, mut offset, mut state, mut tail) = resume(
            original.as_ref().or(legacy.as_ref()),
            &mut file,
            file_len,
            &prefix,
        )?;
        if offset == file_len {
            return Ok(());
        }
        file.seek(SeekFrom::Start(offset)).map_err(io)?;
        let mut reader = BufReader::with_capacity(64 * 1024, file.take(file_len - offset));
        let mut line = Vec::new();
        report.files_scanned += 1;
        loop {
            let begin = offset;
            let mut records = Vec::new();
            let mut previous_keys = Vec::new();
            let mut first_total = None;
            let mut next_report = report.clone();
            let mut finished = false;
            for _ in 0..BATCH_LINES {
                let (len, oversized) =
                    match read_line(&mut reader, &mut line, LINE_LIMIT, self.stop).map_err(io)? {
                        ScanLine::Complete { len, oversized } => (len, oversized),
                        ScanLine::Cancelled => {
                            report.cancelled = true;
                            return Ok(());
                        }
                        ScanLine::Partial => {
                            next_report.partial_lines_deferred += 1;
                            finished = true;
                            break;
                        }
                        ScanLine::Eof => {
                            finished = true;
                            break;
                        }
                    };
                offset = offset.checked_add(len).ok_or_else(stale)?;
                state.line_no = state.line_no.checked_add(1).ok_or_else(stale)?;
                if oversized {
                    // The reader deliberately discarded this entire line.
                    state.damaged_input();
                    next_report.malformed_lines_skipped += 1;
                    tail = boundary(&mut open_log(&self.root.path, path).map_err(io)?, offset)?;
                } else {
                    extend_tail(&mut tail, &line);
                    if !line.is_empty() {
                        if json_fields::unique(&line)
                            && let Ok(val) = serde_json::from_slice::<Value>(&line)
                        {
                            let parsed = if self.provider == "claude"
                                || (self.provider == "auto" && val.get("message").is_some())
                            {
                                parse_claude_jsonl_entry(
                                    &val,
                                    self.account,
                                    &fid,
                                    generation,
                                    state.line_no,
                                    self.now,
                                )
                            } else {
                                parse_codex_jsonl_entry(
                                    &val,
                                    self.account,
                                    &fid,
                                    generation,
                                    state.line_no,
                                    &mut state,
                                    self.now,
                                )
                                .map(|rows| {
                                    rows.into_iter()
                                        .map(|input| (input, Basis::Total.into()))
                                        .collect()
                                })
                            };
                            if let Some(rows) = parsed {
                                if generation > 1
                                    && state.line_no == 1
                                    && val.get("type").and_then(Value::as_str)
                                        == Some("token_count")
                                    && val.get("session_id").and_then(Value::as_str).is_some()
                                    && val.get("thread_id").is_none()
                                    && val.get("response_id").is_none()
                                    && val.get("timestamp_ms").and_then(Value::as_i64).is_some()
                                    && val["info"].get("last_token_usage").is_none()
                                {
                                    // A legacy recording may restart with one total
                                    // for a new session. Keep the ordinary zero baseline
                                    // unless the writer verifies the old boundary too.
                                    first_total =
                                        Channels::parse(&val["info"]["total_token_usage"]);
                                }
                                for (input, measurement) in rows {
                                    if let Some(key) = previous_key(&val, &input, &fid) {
                                        previous_keys.push((records.len(), key));
                                    }
                                    records.push((input, measurement));
                                }
                            } else {
                                next_report.malformed_lines_skipped += 1;
                            }
                        } else {
                            state.damaged_input();
                            next_report.malformed_lines_skipped += 1;
                        }
                    }
                }
                if offset - begin >= BATCH_BYTES {
                    break;
                }
            }
            if self.cancelled() {
                report.cancelled = true;
                return Ok(());
            }
            if offset == begin {
                *report = next_report;
                break;
            }
            self.root.check()?;
            let mut current = open_log(&self.root.path, path).map_err(io)?;
            let mut checked = vec![0; prefix.len().min(offset as usize)];
            current.read_exact(&mut checked).map_err(io)?;
            if file_identity(&current)? != fid
                || current.metadata().map_err(io)?.len() < file_len
                || checked != prefix[..checked.len()]
                || boundary(&mut current, offset)? != tail
            {
                return Err(stale());
            }
            state.boundary = Some(hex::encode(Sha256::digest(&tail)));
            let next = Cursor {
                generation,
                offset: i64::try_from(offset).map_err(|_| stale())?,
                prefix: sha256_prefix_tagged(&checked),
                cumulative: Some(serde_json::to_string(&state).map_err(|_| stale())?),
                updated: self.now,
            };
            next_report.records_upserted += records.len();
            if self.cancelled() {
                report.cancelled = true;
                return Ok(());
            }
            sink.write(
                &Batch {
                    scope: self.account,
                    file: &fid,
                    expected: original.as_ref(),
                    next: &next,
                    first_total,
                    inputs: &records,
                    previous_keys: &previous_keys,
                    bytes: offset - begin,
                },
                &next_report,
            )?;
            *report = next_report;
            original = Some(next);
            if finished || offset == file_len {
                break;
            }
        }
        Ok(())
    }
}

pub(super) fn walk(
    sink: &mut impl Sink,
    root: &Directory,
    account: &str,
    provider: &str,
    stop: &AtomicBool,
    now: i64,
) -> Result<ScanReport> {
    let scan = Scan {
        root,
        account,
        provider,
        stop,
        now,
    };
    let mut report = ScanReport::default();
    let mut stack = vec![root.path.clone()];
    while let Some(dir) = stack.pop() {
        if scan.cancelled() {
            break;
        }
        root.check()?;
        if dir.canonicalize().map_err(io)? != dir {
            return Err(stale());
        }
        for item in fs::read_dir(&dir).map_err(io)? {
            if scan.cancelled() {
                break;
            }
            let entry = item.map_err(io)?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).map_err(io)?;
            if meta.file_type().is_symlink() || (meta.is_file() && !single_link(&meta)) {
                report.symlinks_skipped += 1;
            } else if meta.is_dir() {
                if path.canonicalize().map_err(io)? == path {
                    stack.push(path);
                } else {
                    report.symlinks_skipped += 1;
                }
            } else if meta.is_file() && path.extension().and_then(|s| s.to_str()) == Some("jsonl") {
                scan.file(sink, &path, &mut report)?;
            }
        }
    }
    report.cancelled |= scan.cancelled();
    if !report.cancelled {
        root.check()?;
    }
    Ok(report)
}
