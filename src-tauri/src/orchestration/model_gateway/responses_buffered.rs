//! A separately signed Codex login can opt into a final JSON response.
//! The worker still speaks the original local HTTP event protocol. Nothing
//! reaches it before a clean end of body, delivery checks and accounting.
use super::super::{measurement, streamed};
use super::{Manifest, Projection, Result, Value, denied, json};
use serde::{Deserialize, de::IgnoredAny};
use serde_json::value::RawValue;
use zeroize::Zeroizing;

pub(in crate::orchestration::model_gateway) const MAX_BYTES: usize = 512 * 1024;
const MAX_TEXT: usize = 128 * 1024;

// Deserialize directly from the upstream bytes. Known duplicate keys
// must not be hidden by JSON object normalization. Unknown top-level
// metadata is never copied to an event or the account evidence.
#[derive(Deserialize)]
struct Response<'a> {
    id: String,
    object: String,
    model: String,
    status: String,
    created_at: u64,
    completed_at: Option<u64>,
    service_tier: Option<measurement::ResponseTier>,
    error: Option<IgnoredAny>,
    incomplete_details: Option<IgnoredAny>,
    background: Option<bool>,
    access_programs: Option<IgnoredAny>,
    previous_response_id: Option<IgnoredAny>,
    conversation: Option<IgnoredAny>,
    store: bool,
    tool_choice: String,
    tools: Vec<IgnoredAny>,
    parallel_tool_calls: bool,
    max_output_tokens: u64,
    output: Vec<Item>,
    #[serde(borrow)]
    usage: &'a RawValue,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Item {
    Reasoning {
        id: String,
        summary: Vec<IgnoredAny>,
        status: Option<String>,
        encrypted_content: Option<IgnoredAny>,
        content: Option<Vec<IgnoredAny>>,
    },
    Message {
        id: String,
        role: String,
        status: String,
        phase: Option<String>,
        content: Vec<Part>,
    },
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Part {
    OutputText {
        text: String,
        annotations: Vec<IgnoredAny>,
        #[serde(default)]
        logprobs: Vec<IgnoredAny>,
    },
    Refusal {
        refusal: String,
    },
}

fn identifier(id: &str, prefix: &str) -> bool {
    id.len() <= 256
        && id.strip_prefix(prefix).is_some_and(|rest| {
            !rest.is_empty()
                && rest
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        })
}

impl Response<'_> {
    fn message(&self) -> Result<(&str, &str, &'static str)> {
        let mut parts = self.output.as_slice();
        if let [
            Item::Reasoning {
                id,
                summary,
                status,
                encrypted_content,
                content,
            },
            other @ ..,
        ] = parts
        {
            if !identifier(id, "rs_")
                || !summary.is_empty()
                || status.as_deref().is_some_and(|value| value != "completed")
                || encrypted_content.is_some()
                || content.as_ref().is_some_and(|rows| !rows.is_empty())
            {
                return Err(denied());
            }
            parts = other;
        }
        let [
            Item::Message {
                id,
                role,
                status,
                phase,
                content,
            },
        ] = parts
        else {
            return Err(denied());
        };
        if !identifier(id, "msg_")
            || role != "assistant"
            || status != "completed"
            || phase.as_deref().is_some_and(|v| v != "final_answer")
        {
            return Err(denied());
        }
        let (text, kind) = match content.as_slice() {
            [
                Part::OutputText {
                    text,
                    annotations,
                    logprobs,
                },
            ] if annotations.is_empty() && logprobs.is_empty() => (text, "output_text"),
            [Part::Refusal { refusal }] => (refusal, "refusal"),
            _ => return Err(denied()),
        };
        if text.trim().is_empty()
            || text.len() > MAX_TEXT
            || text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
        {
            return Err(denied());
        }
        Ok((id, text, kind))
    }

    fn project(&self, model: &str, limit: u64) -> Result<Zeroizing<Vec<u8>>> {
        if self.object != "response"
            || !identifier(&self.id, "resp_")
            || self.model != model
            || self.status != "completed"
            || self.error.is_some()
            || self.incomplete_details.is_some()
            || self.created_at == 0
            || self.completed_at.is_some_and(|n| n < self.created_at)
            || self.store
            || self.background == Some(true)
            || self.previous_response_id.is_some()
            || self.conversation.is_some()
            || self.access_programs.is_some()
            || !self.tools.is_empty()
            || self.tool_choice != "none"
            || self.parallel_tool_calls
            || self.max_output_tokens != limit
        {
            return Err(denied());
        }
        let (message_id, text, kind) = self.message()?;
        let usage = measurement::responses_usage(self.usage.get(), limit)?;
        let mut envelope = json!({"object":"response","id":self.id,"model":model,
            "created_at":self.created_at,"status":"in_progress","store":false,
            "tools":[],"parallel_tool_calls":false,"tool_choice":"none","output":[],
            "error":null,"incomplete_details":null,"max_output_tokens":limit});
        let mut message = json!({"id":message_id,"type":"message","role":"assistant","status":"in_progress","content":[]});
        let part = |value: &str| {
            if kind == "output_text" {
                json!({"type":"output_text","text":value,"annotations":[],"logprobs":[]})
            } else {
                json!({"type":"refusal","refusal":value})
            }
        };
        let mut bytes = Zeroizing::new(Vec::new());
        let mut seq = 0_u64;
        let mut emit = |name: &str, mut frame: Value| -> Result<()> {
            frame["type"] = json!(name);
            frame["sequence_number"] = json!(seq);
            seq += 1;
            bytes.extend_from_slice(b"data: ");
            serde_json::to_writer(&mut *bytes, &frame).map_err(|_| denied())?;
            bytes.extend_from_slice(b"\n\n");
            Ok(())
        };
        let head = |message: &Value| json!({"output_index":0,"item":message});
        let at = || json!({"output_index":0,"content_index":0,"item_id":message_id});
        emit("response.created", json!({"response":envelope}))?;
        emit("response.output_item.added", head(&message))?;
        let mut block = at();
        block["part"] = part("");
        emit("response.content_part.added", block)?;
        let mut delta = at();
        delta["delta"] = json!(text);
        emit(&format!("response.{kind}.delta"), delta)?;
        let mut done = at();
        done[if kind == "output_text" {
            "text"
        } else {
            "refusal"
        }] = json!(text);
        emit(&format!("response.{kind}.done"), done)?;
        let mut last = at();
        last["part"] = part(text);
        emit("response.content_part.done", last)?;
        message["content"] = json!([part(text)]);
        message["status"] = json!("completed");
        emit("response.output_item.done", head(&message))?;
        envelope["output"] = json!([message]);
        envelope["status"] = json!("completed");
        envelope["usage"] = usage;
        if let Some(time) = self.completed_at {
            envelope["completed_at"] = json!(time);
        }
        emit("response.completed", json!({"response":envelope}))?;
        Ok(bytes)
    }
}

pub(in crate::orchestration::model_gateway) fn request_limit(
    manifest: &Manifest,
    request: &Projection,
) -> Result<u64> {
    if !manifest.responses()
        || request.stream == manifest.buffered()
        || request.beta.is_some()
        || request.local_session.is_some()
    {
        return Err(denied());
    }
    // Round-trip only the admitted local shape. Anything added between
    // review and forwarding, including duplicate fields, defeats equality.
    let mut body: Value = serde_json::from_str(&request.body).map_err(|_| denied())?;
    let limit = body["max_output_tokens"].as_u64().ok_or_else(denied)?;
    if body["stream"] != request.stream {
        return Err(denied());
    }
    body["stream"] = json!(true);
    let expected = super::project(manifest, body.to_string().as_bytes())?;
    if expected.body != request.body {
        return Err(denied());
    }
    Ok(limit)
}

pub(in crate::orchestration::model_gateway) fn complete(
    manifest: &Manifest,
    request: &Projection,
    raw: &[u8],
    secret: &str,
) -> Result<(Vec<u8>, measurement::Reading)> {
    if !manifest.buffered()
        || !manifest.accepts_key(secret)
        || raw.is_empty()
        || raw.len() > MAX_BYTES
    {
        return Err(denied());
    }
    let limit = request_limit(manifest, request)?;
    let all: Value = serde_json::from_slice(raw).map_err(|_| denied())?;
    if streamed::contains_key_material(&all, secret) {
        return Err(denied());
    }
    drop(all);
    let response: Response<'_> = serde_json::from_slice(raw).map_err(|_| denied())?;
    let bytes = response.project(&manifest.model, limit)?;
    let (bytes, reading) = streamed::buffered(&bytes, &manifest.model, secret)?;
    let reading = reading.with_buffered_tier(&response.id, response.service_tier)?;
    Ok((bytes, reading))
}
