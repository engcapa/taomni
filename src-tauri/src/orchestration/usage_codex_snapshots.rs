//! Preserve a verified counter boundary across incremental reads. A reset
//! or a missing prefix contributes evidence, never the entire new total.
use super::{CanonicalUsageInput, CodexCumulativeCursor as Cursor};
use crate::orchestration::usage_codex::{Channels, id, model_name};
use serde_json::Value;

pub(super) struct Sample<'a> {
    pub account: &'a str,
    pub file: &'a str,
    pub generation: i64,
    pub line_no: usize,
    pub fallback_ts: i64,
}

fn values(c: Channels) -> [u64; 5] {
    [c.input, c.read, c.write, c.output, c.reasoning]
}

fn difference(next: Channels, prior: Channels) -> Option<Channels> {
    let delta = Channels {
        input: next.input.checked_sub(prior.input)?,
        read: next.read.checked_sub(prior.read)?,
        write: next.write.checked_sub(prior.write)?,
        output: next.output.checked_sub(prior.output)?,
        reasoning: next.reasoning.checked_sub(prior.reasoning)?,
    };
    (delta.reasoning <= delta.output).then_some(delta)
}

impl Cursor {
    fn previous(&self) -> Option<Channels> {
        let input = self
            .last_input
            .checked_sub(self.last_cached)?
            .checked_sub(self.last_written)?;
        if self.last_reasoning > self.last_output
            || self.last_input.checked_add(self.last_output)? > i64::MAX as u64
        {
            return None;
        }
        Some(Channels {
            input,
            read: self.last_cached,
            write: self.last_written,
            output: self.last_output,
            reasoning: self.last_reasoning,
        })
    }
    fn boundary(&mut self, session: &str, total: Channels, delta: Option<Channels>) {
        self.initialized = true;
        self.interrupted = false;
        self.counter_session = Some(session.into());
        self.last_input = total.input + total.read + total.write;
        self.last_cached = total.read;
        self.last_written = total.write;
        self.last_output = total.output;
        self.last_reasoning = total.reasoning;
        self.latest_delta = delta.map(values);
    }
}

enum Observation {
    Charge(Channels),
    Baseline,
    Conflict(&'static str),
    Duplicate,
}

impl Sample<'_> {
    pub(super) fn event(&self, cur: &mut Cursor, line: &Value) -> Option<Vec<CanonicalUsageInput>> {
        let row = line.get("payload")?;
        if row.get("type")?.as_str()? != "token_count" {
            return Some(Vec::new());
        }
        let Some(info) = row.get("info").filter(|v| !v.is_null()) else {
            return Some(Vec::new());
        };
        if cur.history.fork() {
            return Some(Vec::new());
        }
        for source in [line, row] {
            if source
                .get("copied_from_fork")
                .map_or(Some(false), Value::as_bool)?
            {
                cur.interrupted = true;
                return Some(Vec::new());
            }
        }
        let (thread, turn, model) = cur.history.anonymous()?;
        for (key, expected) in [("thread_id", thread), ("turn_id", turn), ("model", model)] {
            if let Some(value) = row.get(key).filter(|v| !v.is_null()) {
                if value.as_str()? != expected {
                    return None;
                }
            }
        }
        let at = chrono::DateTime::parse_from_rfc3339(line.get("timestamp")?.as_str()?)
            .ok()?
            .timestamp_millis();
        if at < 0 {
            return None;
        }
        let (thread, turn, model) = (thread.to_owned(), turn.to_owned(), model.to_owned());
        let mut rows = self.read(cur, &format!("rollout@{thread}"), &model, at, info, true)?;
        if let Some(entry) = rows.first_mut() {
            // Leave the exact request key namespace to the response record.
            // A fixed-width ordinal allows the summary to compare files
            // without parsing an account label or exposing a filesystem path.
            entry.record_key = format!(
                "codex-event:{}:{}:g{}:{:020}",
                self.account, self.file, self.generation, self.line_no
            );
            entry.session_id = thread;
            if entry.usage_quality == "confirmed" {
                entry.turn_id = Some(turn);
                entry.usage_quality = "snapshot".into();
            }
        }
        Some(rows)
    }

    pub(super) fn flat(&self, cur: &mut Cursor, row: &Value) -> Option<Vec<CanonicalUsageInput>> {
        let session = match row.get("session_id").or_else(|| row.get("thread_id")) {
            Some(v) => id(v)?,
            None => self.file,
        };
        let model = match row.get("model") {
            Some(v) => model_name(v)?,
            None => "unknown",
        };
        let at = match row.get("timestamp_ms") {
            Some(v) => v.as_i64().filter(|n| *n >= 0)?,
            None => self.fallback_ts,
        };
        let Some(info) = row.get("info").filter(|value| !value.is_null()) else {
            // Some updates report rate limits only.
            return Some(Vec::new());
        };
        self.read(cur, session, model, at, info, false)
    }

    fn observe(
        &self,
        cur: &Cursor,
        session: &str,
        total: Channels,
        last: Option<Channels>,
        needs_origin: bool,
    ) -> Observation {
        if last.is_some_and(|v| difference(total, v).is_none()) {
            return Observation::Conflict("cumulative_last_exceeds_total");
        }
        if cur.interrupted || (cur.initialized && cur.counter_session.as_deref() != Some(session)) {
            return Observation::Baseline;
        }
        if !cur.initialized {
            // A truncated or rotated file can start with the running total of
            // another recording. Only explicit origin evidence can explain it.
            if self.generation > 1
                || last.is_some_and(|v| v != total)
                || (needs_origin && last.is_none())
            {
                return Observation::Baseline;
            }
            return Observation::Charge(total);
        }
        let Some(delta) = cur
            .previous()
            .and_then(|previous| difference(total, previous))
        else {
            return Observation::Conflict("cumulative_reset");
        };
        if delta == Channels::default() {
            return if last.is_none_or(|v| v == delta || cur.latest_delta == Some(values(v))) {
                Observation::Duplicate
            } else {
                Observation::Conflict("cumulative_last_mismatch")
            };
        }
        if last.is_some_and(|v| v != delta) {
            return Observation::Conflict("cumulative_last_mismatch");
        }
        Observation::Charge(delta)
    }

    fn read(
        &self,
        cur: &mut Cursor,
        session: &str,
        model: &str,
        at: i64,
        info: &Value,
        needs_origin: bool,
    ) -> Option<Vec<CanonicalUsageInput>> {
        let total = Channels::parse(info.get("total_token_usage")?)?;
        let last = match info.get("last_token_usage") {
            Some(v) if !v.is_null() => Some(Channels::parse(v)?),
            _ => None,
        };
        let (counts, quality, reason) = match self.observe(cur, session, total, last, needs_origin)
        {
            Observation::Charge(c) => (c, "confirmed", None),
            Observation::Baseline => (
                Channels::default(),
                "unallocated",
                Some("cumulative_baseline"),
            ),
            Observation::Conflict(reason) => (Channels::default(), "ambiguous", Some(reason)),
            Observation::Duplicate => return Some(Vec::new()),
        };
        // Even a contradictory last sample can have a usable new total.
        // Never trust it as a bill, but compare the next sample to this one.
        cur.boundary(
            session,
            total,
            if reason.is_some() { last } else { Some(counts) },
        );
        if reason.is_none() && counts == Channels::default() {
            return Some(Vec::new());
        }
        Some(vec![CanonicalUsageInput {
            record_key: format!(
                "codex-cum:{}:{}:g{}:{}",
                self.account, self.file, self.generation, self.line_no
            ),
            source_kind: "codex_jsonl".into(),
            provider_instance: "codex".into(),
            account_scope: self.account.into(),
            model: model.into(),
            session_id: session.into(),
            turn_id: None,
            request_id: None,
            dispatch_id: None,
            category: "primary".into(),
            non_cached_input: counts.input,
            cache_read: counts.read,
            cache_write_5m: counts.write,
            cache_write_1h: 0,
            output: counts.output,
            reasoning: counts.reasoning,
            usage_quality: quality.into(),
            reported_cost_nano: None,
            observed_at_ms: at,
            correction_reason: reason.map(str::to_owned),
        }])
    }
}

#[cfg(test)]
#[path = "usage_codex_snapshot_tests.rs"]
mod tests;
