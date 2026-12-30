//! Observe the upstream response before it reaches the CLI. Never feed
//! these numbers into the log scanner or the signed settlement ledger.
//! Only numeric counters and a provider-scoped identity digest survive.
use super::{Result, contract::digest, denied, review::Challenge};
use crate::orchestration::store::OrchestrationStore;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct WriteDetails {
    ttl_30m_tokens: u32,
    ttl_12h_tokens: u32,
}

fn provided<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize, Default)]
struct Detail {
    #[serde(default, deserialize_with = "provided")]
    cache_write_tokens: Option<u32>,
    #[serde(default, deserialize_with = "provided")]
    cache_write_tokens_details: Option<WriteDetails>,
    cached_tokens: Option<u32>,
    reasoning_tokens: Option<u32>,
}

#[derive(Deserialize, Default)]
struct Report {
    input_tokens: Option<u32>,
    output_tokens: Option<u32>,
    cache_read_input_tokens: Option<u32>,
    cache_creation_input_tokens: Option<u32>,
    total_tokens: Option<u32>,
    input_tokens_details: Option<Detail>,
    output_tokens_details: Option<Detail>,
}

#[derive(Deserialize)]
struct Message {
    id: String,
    usage: Option<Report>,
}

#[derive(Deserialize)]
struct Frame {
    #[serde(rename = "type")]
    kind: String,
    message: Option<Message>,
    response: Option<Message>,
    usage: Option<Report>,
}

#[derive(Default, Debug, PartialEq)]
pub(super) struct Counts {
    pub input: u32,
    pub output: u32,
    pub cache_read: Option<u32>,
    pub cache_write: Option<u32>,
    pub reasoning: Option<u32>,
}

pub(super) struct Reading {
    response: String,
    provider: &'static str,
    counts: Option<Counts>,
    writes: Option<WriteDetails>,
}

fn response(provider: &str, id: &str) -> Result<String> {
    if id.is_empty() || id.len() > 256 || id.bytes().any(|b| !b.is_ascii_graphic()) {
        return Err(denied());
    }
    Ok(digest(
        json!(["taomni.model.usage.v1", provider, id])
            .to_string()
            .as_bytes(),
    ))
}

impl Reading {
    pub(super) fn single(bytes: &[u8]) -> Result<Self> {
        let msg: Message = serde_json::from_slice(bytes).map_err(|_| denied())?;
        let counts = msg.usage.map(Report::messages).transpose()?;
        Ok(Self {
            provider: "claude-code",
            response: response("claude-code", &msg.id)?,
            counts,
            writes: None,
        })
    }

    pub(super) fn gemini(id: &str, counts: Counts) -> Result<Self> {
        Ok(Self {
            provider: "google-gemini",
            response: response("google-gemini", id)?,
            counts: Some(counts),
            writes: None,
        })
    }

    fn responses(msg: Message) -> Result<Self> {
        let writes = msg
            .usage
            .as_ref()
            .and_then(|r| r.input_tokens_details.as_ref()?.cache_write_tokens_details);
        let counts = msg.usage.map(Report::responses).transpose()?;
        Ok(Self {
            provider: "codex",
            response: response("codex", &msg.id)?,
            counts,
            writes,
        })
    }
}

// Do not relay unrecognized API metadata alongside the measured
// totals. The original usage field is parsed before JSON projection.
pub(super) fn responses_usage(raw: &str, max_output: u64) -> Result<Value> {
    let report: Report = serde_json::from_str(raw).map_err(|_| denied())?;
    let lifetimes = report
        .input_tokens_details
        .as_ref()
        .and_then(|i| i.cache_write_tokens_details);
    let counts = report.responses()?;
    if counts.output == 0 || u64::from(counts.output) > max_output {
        return Err(denied());
    }
    let mut view = json!({"input_tokens":counts.input,"output_tokens":counts.output,
        "total_tokens":counts.input.checked_add(counts.output).ok_or_else(denied)?});
    if let Some(n) = counts.cache_read {
        view["input_tokens_details"]["cached_tokens"] = json!(n);
    }
    if let Some(n) = counts.cache_write {
        view["input_tokens_details"]["cache_write_tokens"] = json!(n);
    }
    if let Some(w) = lifetimes {
        view["input_tokens_details"]["cache_write_tokens_details"] = json!({
            "ttl_30m_tokens":w.ttl_30m_tokens,"ttl_12h_tokens":w.ttl_12h_tokens});
    }
    if let Some(n) = counts.reasoning {
        view["output_tokens_details"]["reasoning_tokens"] = json!(n);
    }
    Ok(view)
}

impl Report {
    fn messages(self) -> Result<Counts> {
        if self.input_tokens_details.is_some()
            || self.output_tokens_details.is_some()
            || self.total_tokens.is_some()
        {
            return Err(denied());
        }
        let input = self
            .input_tokens
            .ok_or_else(denied)?
            .checked_add(self.cache_read_input_tokens.unwrap_or(0))
            .and_then(|n| n.checked_add(self.cache_creation_input_tokens.unwrap_or(0)))
            .ok_or_else(denied)?;
        Ok(Counts {
            input,
            output: self.output_tokens.ok_or_else(denied)?,
            cache_read: self.cache_read_input_tokens,
            cache_write: self.cache_creation_input_tokens,
            reasoning: None,
        })
    }

    fn responses(self) -> Result<Counts> {
        let input = self.input_tokens.ok_or_else(denied)?;
        let output = self.output_tokens.ok_or_else(denied)?;
        let i = self.input_tokens_details.unwrap_or_default();
        let o = self.output_tokens_details.unwrap_or_default();
        // Cache hits and reasoning are subsets of the reported totals.
        if self.total_tokens.ok_or_else(denied)? != input.checked_add(output).ok_or_else(denied)?
            || self.cache_read_input_tokens.is_some()
            || self.cache_creation_input_tokens.is_some()
            || i.reasoning_tokens.is_some()
            || o.cached_tokens.is_some()
            || o.cache_write_tokens.is_some()
            || o.cache_write_tokens_details.is_some()
            || i.cached_tokens
                .unwrap_or(0)
                .checked_add(i.cache_write_tokens.unwrap_or(0))
                .is_none_or(|n| n > input)
            || i.cache_write_tokens_details.is_some_and(|w| {
                i.cache_write_tokens.is_none()
                    || w.ttl_30m_tokens.checked_add(w.ttl_12h_tokens) != i.cache_write_tokens
            })
            || o.reasoning_tokens.is_some_and(|n| n > output)
        {
            return Err(denied());
        }
        Ok(Counts {
            input,
            output,
            cache_read: i.cached_tokens,
            cache_write: i.cache_write_tokens,
            reasoning: o.reasoning_tokens,
        })
    }
}

#[derive(Default)]
pub(super) struct Capture {
    start: Option<Message>,
    final_output: bool,
    completed: Option<Reading>,
}

fn cumulative(original: &mut Option<u32>, incoming: Option<u32>) -> Result<()> {
    if let Some(n) = incoming {
        if original.is_some_and(|old| n < old) {
            return Err(denied());
        }
        *original = Some(n);
    }
    Ok(())
}

impl Capture {
    // Parse the original bytes so duplicate counters, IDs and usage blocks
    // cannot disappear in a last-key-wins JSON projection. The protocol
    // decoder separately validates identity, content and frame ordering.
    pub(super) fn observe(&mut self, kind: &str, data: &str) -> Result<()> {
        if !matches!(
            kind,
            "message_start" | "message_delta" | "response.completed"
        ) {
            return Ok(());
        }
        let frame: Frame = serde_json::from_str(data).map_err(|_| denied())?;
        if frame.kind != kind {
            return Err(denied());
        }
        match kind {
            "message_start"
                if self.start.is_none() && frame.usage.is_none() && frame.response.is_none() =>
            {
                self.start = Some(frame.message.ok_or_else(denied)?);
            }
            "message_delta" if frame.message.is_none() && frame.response.is_none() => {
                let msg = self.start.as_mut().ok_or_else(denied)?;
                let Some(change) = frame.usage else {
                    return Ok(());
                };
                if change.input_tokens_details.is_some()
                    || change.output_tokens_details.is_some()
                    || change.total_tokens.is_some()
                {
                    return Err(denied());
                }
                let report = msg.usage.get_or_insert_default();
                cumulative(&mut report.input_tokens, change.input_tokens)?;
                cumulative(
                    &mut report.cache_read_input_tokens,
                    change.cache_read_input_tokens,
                )?;
                cumulative(
                    &mut report.cache_creation_input_tokens,
                    change.cache_creation_input_tokens,
                )?;
                cumulative(&mut report.output_tokens, change.output_tokens)?;
                self.final_output |= change.output_tokens.is_some();
            }
            "response.completed"
                if self.completed.is_none() && frame.message.is_none() && frame.usage.is_none() =>
            {
                self.completed = Some(Reading::responses(frame.response.ok_or_else(denied)?)?);
            }
            _ => return Err(denied()),
        }
        Ok(())
    }

    pub(super) fn finish(self) -> Result<Reading> {
        match (self.start, self.completed) {
            (Some(msg), None) => {
                let counts = if self.final_output {
                    Some(msg.usage.ok_or_else(denied)?.messages()?)
                } else {
                    // An initial sample alone never proves the final total.
                    None
                };
                Ok(Reading {
                    provider: "claude-code",
                    response: response("claude-code", &msg.id)?,
                    counts,
                    writes: None,
                })
            }
            (None, Some(reading)) => Ok(reading),
            _ => Err(denied()),
        }
    }
}

pub(super) struct Binding {
    epoch: i64,
    dispatch: String,
    provider: &'static str,
    max_output: u64,
    reading: Option<Reading>,
}

impl Binding {
    pub(super) fn new(challenge: &Challenge) -> Result<Self> {
        let manifest = &challenge.state.manifest;
        let request: Value = serde_json::from_str(&challenge.request.body).map_err(|_| denied())?;
        let raw_limit = if manifest.gemini() {
            &request["generationConfig"]["maxOutputTokens"]
        } else if manifest.responses() {
            &request["max_output_tokens"]
        } else {
            &request["max_tokens"]
        };
        let max_output = raw_limit
            .as_u64()
            .filter(|n| *n > 0 && *n <= manifest.max_output_tokens)
            .ok_or_else(denied)?;
        Ok(Self {
            epoch: challenge.access.epoch,
            dispatch: challenge.state.dispatch.clone(),
            provider: manifest.provider(),
            max_output,
            reading: None,
        })
    }

    pub(super) fn accept(&mut self, reading: Reading) -> Result<()> {
        if self.reading.is_some()
            || reading.provider != self.provider
            || reading
                .counts
                .as_ref()
                .is_some_and(|c| u64::from(c.output) > self.max_output)
        {
            return Err(denied());
        }
        self.reading = Some(reading);
        Ok(())
    }

    pub(super) fn record(&self, store: &OrchestrationStore, operation: &str) -> Result<()> {
        let Some(value) = &self.reading else {
            return Ok(());
        };
        let counts = value.counts.as_ref();
        let table = if self.provider == "google-gemini" {
            "gemini_response_usage"
        } else {
            "model_response_usage"
        };
        // The v31 cache_write column belongs to Messages only. A
        // Responses write and its optional lifetime split are part of the
        // same insert as the response identity and input measurement.
        let changed=if self.provider=="codex" {
            store.conn.execute(
                "INSERT INTO model_response_usage(operation_id,dispatch_id,epoch,profile_generation,provider,response_ref,
                  input_tokens,output_tokens,cache_read,reasoning,codex_writes,codex_writes_30m,codex_writes_12h)
                  VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                params![operation,self.dispatch,self.epoch,store.generation(),self.provider,value.response,
                    counts.map(|v|v.input),counts.map(|v|v.output),counts.and_then(|v|v.cache_read),
                    counts.and_then(|v|v.reasoning),counts.and_then(|v|v.cache_write),
                    value.writes.map(|w|w.ttl_30m_tokens),value.writes.map(|w|w.ttl_12h_tokens)]
            )
        } else {store.conn.execute(
            &format!("INSERT INTO {table}(operation_id,dispatch_id,epoch,profile_generation,provider,response_ref,
                input_tokens,output_tokens,cache_read,cache_write,reasoning)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)"),
            params![operation,self.dispatch,self.epoch,store.generation(),self.provider,value.response,
              counts.map(|v|v.input),counts.map(|v|v.output),counts.and_then(|v|v.cache_read),
              counts.and_then(|v|v.cache_write),counts.and_then(|v|v.reasoning)]
        )}.map_err(|_|denied())?;
        if changed != 1 {
            return Err(denied());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
