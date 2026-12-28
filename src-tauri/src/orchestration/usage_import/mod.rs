//! One opt-in import per profile. Only the caller's original window can
//! observe, cancel or explicitly resume it. Never persist a directory path
//! or transcript contents as part of the job.
use super::{
    admission,
    contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest},
    scheduler::IdempotencyCheck,
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
    usage_scan_jobs,
    usage_scanner::ScanReport,
};
use cursor::{Batch, Cursor, Sink};
use reader::Directory;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use uuid::Uuid;

mod cursor;
#[cfg(all(test, unix))]
mod hosted;
mod reader;
mod source;
pub(crate) use source::{REVIEW, check as check_directory};
#[cfg(test)]
mod tests;

const COMMAND: &str = "usage.scan";
pub(crate) const STATUS: &str = "orchestration_usage_import_status";
type Result<T> = std::result::Result<T, OrchestrationError>;
type Receipt = (u64, Value, Option<&'static str>);

fn stale() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::PreviewStale,
        false,
        "orch.error.scanSourceChanged",
    )
}
fn invalid() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidParams")
}
fn busy() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Conflict, true, "orch.error.requestInFlight")
}

pub(super) fn scan(
    store: &mut OrchestrationStore,
    dir: &Path,
    account: &str,
    provider: &str,
    stop: &AtomicBool,
    now: i64,
) -> Result<ScanReport> {
    if stop.load(Ordering::Acquire) {
        return Ok(ScanReport {
            cancelled: true,
            ..Default::default()
        });
    }
    reader::walk(store, &Directory::new(dir)?, account, provider, stop, now)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Input {
    directory: String,
    provider: Option<String>,
    account_scope: Option<String>,
    resume_ticket: Option<String>,
    directory_review: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Running,
    Cancelled,
    Failed,
    Completed,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Job {
    generation: String,
    instance: String,
    ticket: String,
    request: String,
    source: String,
    provider: String,
    phase: Phase,
    updated: i64,
    report: ScanReport,
    bytes: u64,
    batches: u64,
}

fn key(actor: &AuthenticatedPrincipal) -> String {
    let material = json!([actor.subject, actor.channel, actor.audience]);
    format!(
        "usage.import.v1.{}",
        hex::encode(Sha256::digest(material.to_string()))
    )
}

impl Job {
    fn read(s: &OrchestrationStore, actor: &AuthenticatedPrincipal) -> Result<Option<Self>> {
        let raw: Option<String> = s
            .conn
            .query_row(
                "SELECT value_json FROM settings WHERE key=?1",
                [key(actor)],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| stale())?;
        let Some(raw) = raw else { return Ok(None) };
        let job: Self = serde_json::from_str(&raw).map_err(|_| stale())?;
        Ok((job.generation == s.generation()).then_some(job))
    }
    fn write(&self, s: &OrchestrationStore, actor: &AuthenticatedPrincipal) -> Result<()> {
        s.conn.execute("INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)
          ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
          params![key(actor),serde_json::to_string(self).map_err(|_|stale())?,self.updated]).map_err(|_|stale())?;
        Ok(())
    }
    fn verify(&self, s: &OrchestrationStore, actor: &AuthenticatedPrincipal) -> Result<()> {
        let old = Self::read(s, actor)?.ok_or_else(stale)?;
        if old.ticket != self.ticket
            || old.instance != self.instance
            || old.request != self.request
            || old.phase != Phase::Running
            || old.batches != self.batches
            || old.bytes != self.bytes
        {
            return Err(stale());
        }
        Ok(())
    }
    fn state(
        &self,
        owner: &OrchestrationService,
        actor: &AuthenticatedPrincipal,
    ) -> Result<&'static str> {
        Ok(match self.phase {
            Phase::Cancelled => "cancelled",
            Phase::Completed => "completed",
            Phase::Failed => "failed",
            Phase::Running if self.instance != owner.instance_id() => "interrupted",
            Phase::Running => match owner.scan_jobs.active_for(actor, &self.request)? {
                Some(true) => "cancelling",
                Some(false) => "running",
                None => "interrupted",
            },
        })
    }
}

pub(crate) fn status(
    owner: &OrchestrationService,
    actor: &AuthenticatedPrincipal,
    generation: &str,
    epoch: u64,
) -> Result<Value> {
    usage_scan_jobs::verify_owner(actor)?;
    if generation != owner.generation() || !owner.is_primary_writer() {
        return Err(stale());
    }
    let s = owner.store_guard()?;
    let job = Job::read(&s, actor)?;
    let _release = owner.authority_guard(STATUS, epoch)?;
    let progress = if let Some(job) = job {
        json!({"ticket":job.ticket,"requestId":job.request,"phase":job.state(owner,actor)?,
          "provider":job.provider,"batches":job.batches,"committedBytes":job.bytes.to_string(),
          "updatedAtMs":job.updated,"report":job.report})
    } else {
        Value::Null
    };
    Ok(
        json!({"generation":generation,"windowLabel":actor.channel.strip_prefix("desktop:").ok_or_else(invalid)?,"job":progress}),
    )
}

struct Writer<'a> {
    owner: &'a OrchestrationService,
    actor: &'a AuthenticatedPrincipal,
    epoch: u64,
    stop: &'a AtomicBool,
    job: Job,
}

impl Sink for Writer<'_> {
    fn cursor(&self, scope: &str, file: &str) -> Result<Option<Cursor>> {
        let s = self.owner.store_guard()?;
        self.job.verify(&s, self.actor)?;
        let _gate = self.owner.authority_guard(COMMAND, self.epoch)?;
        Cursor::load(&s, scope, file)
    }

    fn write(&mut self, batch: &Batch<'_>, report: &ScanReport) -> Result<()> {
        let mut next = self.job.clone();
        next.batches = next.batches.checked_add(1).ok_or_else(stale)?;
        next.bytes = next.bytes.checked_add(batch.bytes).ok_or_else(stale)?;
        next.report = report.clone();
        next.updated = now_ms();
        self.owner.commit_admitted(COMMAND, self.epoch, |s| {
            self.job.verify(s, self.actor)?;
            if self.stop.load(Ordering::Acquire) {
                return Err(stale());
            }
            batch.commit(s)?;
            #[cfg(all(test, unix))]
            hosted::cut(&next, "during");
            if self.stop.load(Ordering::Acquire) {
                return Err(stale());
            }
            next.write(s, self.actor)
        })?;
        self.job = next;
        #[cfg(all(test, unix))]
        hosted::cut(&self.job, "after");
        std::thread::yield_now();
        Ok(())
    }
}

impl Writer<'_> {
    fn finish(&mut self, result: Result<ScanReport>) -> Result<Receipt> {
        let mut failed = None;
        let mut job = self.job.clone();
        match result {
            Ok(report) => job.report = report,
            Err(error) if !self.stop.load(Ordering::Acquire) => failed = Some(error),
            Err(_) => job.report.cancelled = true,
        }
        let (seq, body) = self.owner.commit_admitted(COMMAND, self.epoch, |s| {
            self.job.verify(s, self.actor)?;
            job.report.cancelled |= self.stop.load(Ordering::Acquire);
            job.phase = if failed.is_some() {
                Phase::Failed
            } else if job.report.cancelled {
                Phase::Cancelled
            } else {
                Phase::Completed
            };
            job.updated = now_ms();
            job.write(s, self.actor)?;
            let body = json!(job.report);
            let receipt = if failed.is_some() {
                json!({"scanFailed":true})
            } else {
                body.clone()
            };
            s.idempotency_commit(
                &format!("{}:{}", self.actor.channel, self.actor.subject),
                COMMAND,
                &job.request,
                "usage-scan",
                &receipt,
            )?;
            let seq = s
                .append_event(
                    None,
                    "usage-scan",
                    1,
                    if failed.is_some() {
                        "usage.scan_failed"
                    } else {
                        "usage.scan_finished"
                    },
                    &json!({"scanRequestId":job.request,"report":body,"owner":self.actor.channel}),
                    job.updated,
                )
                .map_err(|_| stale())?;
            Ok((seq, body))
        })?;
        if let Some(error) = failed {
            return Err(error);
        }
        let _release = self.owner.authority_guard(COMMAND, self.epoch)?;
        Ok((seq, body, None))
    }
}

pub(super) fn execute(
    service: &OrchestrationService,
    actor: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    epoch: u64,
) -> Result<Receipt> {
    // Authorization must precede even parameter decoding. Unsupported
    // principals cannot probe the scanner by comparing input diagnostics.
    usage_scan_jobs::verify_owner(actor)?;
    let input: Input = serde_json::from_value(req.params.clone()).map_err(|_| invalid())?;
    let account = input.account_scope.as_deref().unwrap_or("default");
    let provider = input.provider.as_deref().unwrap_or("auto");
    if !service.is_primary_writer()
        || !matches!(provider, "auto" | "claude" | "codex")
        || account.trim().is_empty()
        || account.len() > 128
        || account.chars().any(char::is_control)
        || req.request_id.len() > 256
        || !req
            .request_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
    {
        return Err(invalid());
    }
    let guard = service.scan_jobs.begin(actor, &req.request_id)?;
    let stop = guard.token();
    let principal = format!("{}:{}", actor.channel, actor.subject);
    {
        let s = service.store_guard()?;
        admission::authorize(&s, actor, req)?;
        let _gate = service.authority_guard(COMMAND, epoch)?;
        // A replay returns its original committed receipt even when the
        // source was removed later. Never reopen a directory on replay.
        let known: bool = s
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM idempotency_keys
            WHERE generation=?1 AND principal_id=?2 AND command=?3 AND request_id=?4)",
                params![s.generation(), principal, COMMAND, req.request_id],
                |r| r.get(0),
            )
            .map_err(|_| stale())?;
        if known {
            return match s.idempotency_check(
                &principal,
                COMMAND,
                &req.request_id,
                &req.params,
                now_ms(),
            )? {
                IdempotencyCheck::Cached(body)
                    if serde_json::from_value::<ScanReport>(body.clone()).is_ok() =>
                {
                    Ok((
                        s.watermark_seq().map_err(|_| stale())?,
                        body,
                        Some("idempotent_replay"),
                    ))
                }
                IdempotencyCheck::Cached(_) => Err(stale()),
                _ => Err(busy()),
            };
        }
    }
    let root = source::open(&input.directory)?;
    if input
        .directory_review
        .is_some_and(|digest| digest != source::review(service, actor, epoch, &root))
    {
        return Err(stale());
    }
    let source = hex::encode(Sha256::digest(
        json!([root.path, root.identity, account, provider]).to_string(),
    ));
    let now = now_ms();
    let job = Job {
        generation: service.generation().to_owned(),
        instance: service.instance_id().to_owned(),
        ticket: Uuid::new_v4().to_string(),
        request: req.request_id.clone(),
        source,
        provider: provider.to_owned(),
        phase: Phase::Running,
        updated: now,
        report: ScanReport::default(),
        bytes: 0,
        batches: 0,
    };
    service.commit_admitted(COMMAND, epoch, |s| {
        admission::authorize(s, actor, req)?;
        if let Some(ticket) = input.resume_ticket {
            let old = Job::read(s, actor)?.ok_or_else(stale)?;
            if old.ticket != ticket
                || old.source != job.source
                || old.provider != provider
                || !matches!(
                    old.state(service, actor)?,
                    "cancelled" | "failed" | "interrupted"
                )
            {
                return Err(stale());
            }
        }
        if !matches!(
            s.idempotency_check(&principal, COMMAND, &req.request_id, &req.params, now)?,
            IdempotencyCheck::Proceed
        ) {
            return Err(busy());
        }
        job.write(s, actor)
    })?;
    let mut writer = Writer {
        owner: service,
        actor,
        epoch,
        stop: &stop,
        job,
    };
    let result = reader::walk(&mut writer, &root, account, provider, &stop, now);
    writer.finish(result)
}
