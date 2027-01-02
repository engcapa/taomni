//! A cursor and every measured record in its batch commit together. The
//! previous cursor is a compare-and-swap guard against a stale reader, an
//! intervening retention decision, or another open of the same file.
use super::*;
use crate::orchestration::{
    scheduler::store_err,
    usage_codex::Channels,
    usage_ledger::{CanonicalUsageInput, messages::Measurement},
    usage_scanner::CodexCumulativeCursor,
};
use rusqlite::{OptionalExtension, params};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Cursor {
    pub generation: i64,
    pub offset: i64,
    pub prefix: String,
    pub cumulative: Option<String>,
    pub updated: i64,
}

pub(super) struct Batch<'a> {
    pub scope: &'a str,
    pub file: &'a str,
    pub expected: Option<&'a Cursor>,
    pub next: &'a Cursor,
    pub first_total: Option<Channels>,
    pub inputs: &'a [(CanonicalUsageInput, Measurement)],
    pub previous_keys: &'a [(usize, String)],
    pub bytes: u64,
}

// Old flat records used the recording process as the session even when
// a native thread ID was present. Only use a process explicitly paired
// with this thread and response. Never write the candidate to the cursor.
pub(super) fn previous_key(
    line: &Value,
    input: &CanonicalUsageInput,
    file: &str,
) -> Option<String> {
    let request = input.request_id.as_deref()?;
    if input.source_kind != "codex_jsonl" || input.usage_quality != "confirmed" {
        return None;
    }
    let structured = line.get("type").and_then(Value::as_str) == Some("token_usage_record");
    let row = if structured {
        line.get("payload")?
    } else {
        line
    };
    let thread = row.get("thread_id")?.as_str()?;
    let process = match row.get("session_id")?.as_str() {
        Some(name) => name,
        None if !structured => file,
        None => return None,
    };
    (thread == input.session_id && process != thread)
        .then(|| format!("codex:{}:{process}:{request}", input.account_scope))
}

pub(super) trait Sink {
    fn cursor(&self, scope: &str, file: &str) -> Result<Option<Cursor>>;
    fn write(&mut self, batch: &Batch<'_>, report: &ScanReport) -> Result<()>;
}

impl Cursor {
    pub fn load(s: &OrchestrationStore, scope: &str, file: &str) -> Result<Option<Self>> {
        s.conn
            .query_row(
                "SELECT generation,byte_offset,prefix_hash,last_cumulative_json,updated_at_ms
            FROM usage_scan_cursors WHERE account_scope=?1 AND file_id=?2",
                params![scope, file],
                |row| {
                    Ok(Self {
                        generation: row.get(0)?,
                        offset: row.get(1)?,
                        prefix: row.get(2)?,
                        cumulative: row.get(3)?,
                        updated: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(|e| store_err("load usage cursor", e))
    }
}

impl Batch<'_> {
    // Check after staging all rows so either order of a mixed batch has
    // the same result. An older, independently bound thread can legitimately
    // use the same response ID. A process label alone cannot prove that.
    fn check_previous_keys(&self, store: &OrchestrationStore) -> Result<()> {
        if self.previous_keys.is_empty() {
            return Ok(());
        }
        let mut statement = store.conn.prepare_cached(
                "SELECT CASE WHEN NOT EXISTS (
                  SELECT 1 FROM usage_records WHERE record_key=?1 AND account_scope=?3
                     AND provider_instance='codex' AND request_id=?4)
                 THEN 1 ELSE (
                   SELECT COUNT(DISTINCT u.dispatch_id)=2 AND COUNT(DISTINCT u.session_id)=2
                   FROM usage_records u JOIN sessions s ON s.dispatch_id=u.dispatch_id
                     AND s.id='sess-'||s.dispatch_id AND s.native_session_ref=u.session_id
                     AND s.provider=u.provider_instance AND s.profile_ref=u.account_scope
                   WHERE u.record_key IN (?1,?2) AND u.account_scope=?3 AND u.request_id=?4
                     AND u.provider_instance='codex' AND u.source_kind='codex_jsonl'
                     AND u.usage_quality='confirmed'
                     AND (SELECT COUNT(DISTINCT r.reservation_turn_id)=1 AND MIN(r.reservation_turn_id)!=''
                           AND COUNT(DISTINCT NULLIF(r.native_turn_id,''))=1
                           AND COUNT(DISTINCT NULLIF(r.local_turn_id,''))<=1
                           AND MAX(r.native_turn_id!='' AND
                              (u.turn_id IS NULL OR u.turn_id IN (r.native_turn_id,r.local_turn_id)))
                         FROM reservation_request_links r
                         WHERE r.dispatch_id=s.dispatch_id AND r.provider_request_id=u.request_id)
                 ) END",
        ).map_err(|e|store_err("prepare earlier Codex response check",e))?;
        for (index, previous) in self.previous_keys {
            let (input, _) = self.inputs.get(*index).ok_or_else(stale)?;
            let request = input.request_id.as_deref().ok_or_else(stale)?;
            let compatible: bool = statement
                .query_row(
                    params![previous, input.record_key, self.scope, request],
                    |r| r.get(0),
                )
                .map_err(|e| store_err("verify earlier Codex response identity", e))?;
            if !compatible {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.usageReconciliationAmbiguous",
                ));
            }
        }
        Ok(())
    }

    // Check under the same transaction as the cursor CAS. Never infer
    // a new origin from a generation, a new timestamp, or an unseen ID
    // on its own. A legacy path cursor is not a file-identity witness.
    fn restarted(&self, s: &OrchestrationStore) -> Result<Option<CanonicalUsageInput>> {
        let (Some(total), Some(old), Some((input, _))) =
            (self.first_total, self.expected, self.inputs.first())
        else {
            return Ok(None);
        };
        let key = |generation, line| {
            format!(
                "codex-cum:{}:{}:g{generation}:{line}",
                self.scope, self.file
            )
        };
        if old.generation.checked_add(1) != Some(self.next.generation)
            || old.offset <= 0
            || old.updated >= input.observed_at_ms
            || self.next.updated < input.observed_at_ms
            || input.correction_reason.as_deref() != Some("cumulative_baseline")
            || input.usage_quality != "unallocated"
            || input.record_key != key(self.next.generation, 1usize)
            || input.session_id == self.file
            || total == Channels::default()
        {
            return Ok(None);
        }
        let Some(state) = old
            .cumulative
            .as_deref()
            .and_then(|raw| serde_json::from_str::<CodexCumulativeCursor>(raw).ok())
        else {
            return Ok(None);
        };
        let Some(prior) = state.complete_counter() else {
            return Ok(None);
        };
        if prior == self.file || prior == input.session_id {
            return Ok(None);
        }
        let new_session: bool = s
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM usage_records
               WHERE record_key=?1 AND account_scope=?2 AND session_id=?3
               AND provider_instance='codex' AND source_kind='codex_jsonl'
               AND usage_quality='confirmed' AND observed_at_ms<=?4)
             AND NOT EXISTS(SELECT 1 FROM usage_records
               WHERE account_scope=?2 AND session_id=?5 AND provider_instance='codex')",
                params![
                    key(old.generation, state.line_no),
                    self.scope,
                    prior,
                    old.updated,
                    input.session_id
                ],
                |r| r.get(0),
            )
            .map_err(|e| store_err("check rotated usage session", e))?;
        if !new_session {
            return Ok(None);
        }
        let mut next = input.clone();
        next.non_cached_input = total.input;
        next.cache_read = total.read;
        next.cache_write_5m = total.write;
        next.output = total.output;
        next.reasoning = total.reasoning;
        next.usage_quality = "confirmed".into();
        next.correction_reason = None;
        Ok(Some(next))
    }

    pub fn commit(&self, s: &mut OrchestrationStore) -> Result<()> {
        if s.conn.is_autocommit() {
            return s.atomic(|s| self.commit(s));
        }
        if self.next.offset < 0
            || self.next.generation <= 0
            || Cursor::load(s, self.scope, self.file)?.as_ref() != self.expected
        {
            return Err(stale());
        }
        let restarted = self.restarted(s)?;
        for (index, (input, basis)) in self.inputs.iter().enumerate() {
            let input = if index == 0 {
                restarted.as_ref().unwrap_or(input)
            } else {
                input
            };
            s.upsert_measured_usage(input, *basis, self.next.updated)?;
        }
        self.check_previous_keys(s)?;
        s.conn.execute(
            "INSERT INTO usage_scan_cursors
             (account_scope,file_id,generation,byte_offset,prefix_hash,last_cumulative_json,updated_at_ms)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(account_scope,file_id) DO UPDATE SET
               generation=excluded.generation,byte_offset=excluded.byte_offset,
               prefix_hash=excluded.prefix_hash,last_cumulative_json=excluded.last_cumulative_json,
               updated_at_ms=excluded.updated_at_ms",
            params![self.scope,self.file,self.next.generation,self.next.offset,self.next.prefix,self.next.cumulative,self.next.updated],
        ).map_err(|e|store_err("commit usage cursor",e))?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "codex_thread_tests.rs"]
mod codex_thread_tests;

impl Sink for OrchestrationStore {
    fn cursor(&self, scope: &str, file: &str) -> Result<Option<Cursor>> {
        Cursor::load(self, scope, file)
    }
    fn write(&mut self, batch: &Batch<'_>, _: &ScanReport) -> Result<()> {
        batch.commit(self)
    }
}
