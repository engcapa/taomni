//! Codex log observations and live thread notifications share the same
//! channel semantics. Counts and correlation IDs are the only input retained.
use super::{usage_ledger::CanonicalUsageInput, usage_scanner::EventTime};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub(super) struct Channels {
    pub input: u64,
    pub read: u64,
    pub write: u64,
    pub output: u64,
    pub reasoning: u64,
}

fn count(row: &Value, snake: &str, camel: &str, optional: bool) -> Option<u64> {
    let value = match (row.get(snake), row.get(camel)) {
        (Some(a), Some(b)) if a != b => return None,
        (Some(v), _) | (_, Some(v)) => v.as_u64()?,
        (None, None) => return optional.then_some(0),
    };
    (value <= i64::MAX as u64).then_some(value)
}

impl Channels {
    pub(super) fn parse(row: &Value) -> Option<Self> {
        let total_in = count(row, "input_tokens", "inputTokens", false)?;
        let read = count(row, "cached_input_tokens", "cachedInputTokens", true)?;
        let write = count(
            row,
            "cache_write_input_tokens",
            "cacheWriteInputTokens",
            true,
        )?;
        let output = count(row, "output_tokens", "outputTokens", false)?;
        let reasoning = count(
            row,
            "reasoning_output_tokens",
            "reasoningOutputTokens",
            true,
        )?;
        let input = total_in.checked_sub(read)?.checked_sub(write)?;
        if reasoning > output || total_in.checked_add(output)? > i64::MAX as u64 {
            return None;
        }
        if row.get("total_tokens").is_some() || row.get("totalTokens").is_some() {
            let reported = count(row, "total_tokens", "totalTokens", false)?;
            if reported != total_in + output {
                return None;
            }
        }
        Some(Self {
            input,
            read,
            write,
            output,
            reasoning,
        })
    }

    fn record(
        self,
        account: &str,
        thread: &str,
        turn: Option<&str>,
        response: &str,
        model: &str,
        at: i64,
    ) -> CanonicalUsageInput {
        CanonicalUsageInput {
            record_key: format!("codex:{account}:{thread}:{response}"),
            source_kind: "codex_jsonl".into(),
            provider_instance: "codex".into(),
            account_scope: account.into(),
            model: model.into(),
            session_id: thread.into(),
            turn_id: turn.map(str::to_owned),
            request_id: Some(response.into()),
            dispatch_id: None,
            category: "primary".into(),
            non_cached_input: self.input,
            cache_read: self.read,
            cache_write_5m: self.write,
            cache_write_1h: 0,
            output: self.output,
            reasoning: self.reasoning,
            usage_quality: "confirmed".into(),
            reported_cost_nano: None,
            observed_at_ms: at,
            correction_reason: None,
        }
    }
}

// Do not persist an arbitrary rollout payload, current directory, account
// credentials, user instructions or tool definitions in the scan cursor.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub(super) struct History {
    thread: Option<String>,
    fork: bool,
    #[serde(default)]
    invalid_header: bool,
    context: Option<(String, String)>,
    // Older cursors may contain a context that was not checked against
    // its native thread. Preserve the cursor, but require fresh binding
    // before it can contribute a model or an anonymous observation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    context_thread: Option<String>,
}

pub(super) fn id(value: &Value) -> Option<&str> {
    let s = value.as_str()?;
    (!s.is_empty()
        && s.len() <= 256
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.')))
    .then_some(s)
}

// The native conversation survives a change of recording process. Prefer
// its explicit ID for both flat response records and cumulative boundaries.
// Legacy responses used untyped session labels and a per-file fallback.
pub(super) fn flat_thread<'a>(row: &'a Value, file: &'a str) -> Option<&'a str> {
    if let Some(thread) = row.get("thread_id") {
        return id(thread);
    }
    match row.get("session_id") {
        Some(session) if row.get("response_id").is_some() => Some(session.as_str().unwrap_or(file)),
        Some(session) => id(session),
        None => Some(file),
    }
}

pub(super) fn model_name(value: &Value) -> Option<&str> {
    let s = value.as_str()?;
    (!s.is_empty()
        && s.len() <= 256
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b'/' | b':')))
    .then_some(s)
}

fn copied(row: &Value) -> Option<bool> {
    row.get("copied_from_fork")
        .map_or(Some(false), Value::as_bool)
}

impl History {
    pub(super) fn clear_context(&mut self) {
        self.context = None;
        self.context_thread = None;
    }

    pub(super) fn native_header(&self) -> Option<(&str, bool)> {
        if self.invalid_header {
            return None;
        }
        Some((self.thread.as_deref()?, self.fork))
    }

    pub(super) fn bound_context(&self) -> Option<(&str, &str, &str)> {
        let (thread, _) = self.native_header()?;
        if self.context_thread.as_deref() != Some(thread) {
            return None;
        }
        let (turn, model) = self.context.as_ref()?;
        Some((thread, turn, model))
    }

    // A copied event lacks its own thread ID. Without the fork boundary
    // we cannot distinguish the parent's totals from an actual new turn.
    pub(super) fn anonymous(&self) -> Option<(&str, &str, &str)> {
        if self.fork {
            return None;
        }
        self.bound_context()
    }

    pub(super) fn fork(&self) -> bool {
        self.fork
    }

    pub(super) fn ingest(
        &mut self,
        line: &Value,
        account: &str,
    ) -> Option<Vec<CanonicalUsageInput>> {
        let kind = line.get("type")?.as_str()?;
        // Invalidate stale attribution before accepting even a malformed or
        // explicitly skipped header. Only a valid session can re-enable it.
        if kind == "session_meta" {
            *self = Self {
                invalid_header: true,
                ..Self::default()
            };
        } else if kind == "turn_context" {
            self.clear_context();
        }
        if copied(line)? {
            return Some(Vec::new());
        }
        let row = line.get("payload")?;
        row.as_object()?;
        if copied(row)? {
            return Some(Vec::new());
        }
        match kind {
            "session_meta" => {
                let thread = id(row.get("id")?)?;
                if let Some(parent) = row.get("forked_from_id").filter(|v| !v.is_null()) {
                    if id(parent)? == thread {
                        return None;
                    }
                    self.fork = true;
                }
                self.thread = Some(thread.to_owned());
                self.invalid_header = false;
            }
            "turn_context" => {
                let header = self.thread.as_deref().filter(|_| !self.invalid_header);
                // An omitted native thread is compatible with logs whose
                // validated session header supplies it. A present field
                // must agree exactly; it cannot replace the header.
                if let Some(thread) = row.get("thread_id") {
                    if Some(id(thread)?) != header {
                        return None;
                    }
                }
                // Some prior versions do not retain a turn ID. Also accept
                // a well-formed headerless context without deriving a model.
                if let Some(turn) = row.get("turn_id").filter(|v| !v.is_null()) {
                    let pair = (id(turn)?.into(), model_name(row.get("model")?)?.into());
                    if let Some(thread) = header {
                        self.context = Some(pair);
                        self.context_thread = Some(thread.into());
                    }
                }
            }
            "token_usage_record" => {
                if self.invalid_header {
                    return None;
                }
                let thread = id(row.get("thread_id")?)?;
                if self
                    .thread
                    .as_deref()
                    .is_some_and(|current| current != thread)
                {
                    return self.fork.then(Vec::new);
                }
                let turn = id(row.get("turn_id")?)?;
                let response = id(row.get("response_id")?)?;
                let model = match row.get("model").filter(|v| !v.is_null()) {
                    Some(v) => model_name(v)?,
                    None => {
                        let (bound_thread, original, model) = self.bound_context()?;
                        if bound_thread != thread || original != turn {
                            return None;
                        }
                        model
                    }
                };
                let at = EventTime::Rollout.read(line)?;
                // The resident adapter also uses the thread ID as session_ref.
                // session_id identifies a process, not the resumed conversation.
                // Cumulative per-turn and per-thread counters are not new charges.
                let usage = Channels::parse(row.get("usage")?)?;
                return Some(vec![usage.record(
                    account,
                    thread,
                    Some(turn),
                    response,
                    model,
                    at,
                )]);
            }
            _ => {}
        }
        Some(Vec::new())
    }
}

pub(super) fn explicit(
    line: &Value,
    account: &str,
    thread: &str,
    model: &str,
    at: i64,
) -> Option<CanonicalUsageInput> {
    let response = id(line.get("response_id")?)?;
    let turn = match line.get("turn_id") {
        Some(v) if !v.is_null() => Some(id(v)?),
        _ => None,
    };
    let usage = Channels::parse(line.get("usage").unwrap_or(line))?;
    Some(usage.record(account, thread, turn, response, model, at))
}

#[cfg(test)]
#[path = "usage_codex_tests.rs"]
mod tests;
