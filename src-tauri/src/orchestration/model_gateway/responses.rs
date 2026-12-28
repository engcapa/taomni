//! Narrow, stateless, text-only Responses exchange for Codex app-server.
//! Canonicalize both directions. Never forward worker headers, tool definitions,
//! cache IDs, opaque prior state, annotations, or a model-selected action.
use super::{
    Result,
    contract::{MAX_INPUT, MAX_RESPONSE, Manifest, Projection, safe_fields},
    denied,
};
use serde_json::{Value, json};

fn message(item: &Value) -> Result<Value> {
    if item.get("type").is_some_and(|t| t != "message")
        || !matches!(
            item["role"].as_str(),
            Some("user" | "assistant" | "system" | "developer")
        )
    {
        return Err(denied());
    }
    let blocks = item["content"]
        .as_array()
        .filter(|b| !b.is_empty() && b.len() <= 1024)
        .ok_or_else(denied)?;
    let mut content = Vec::with_capacity(blocks.len());
    for block in blocks {
        let kind = block["type"].as_str().ok_or_else(denied)?;
        if !(kind == "input_text" || (kind == "output_text" && item["role"] == "assistant")) {
            return Err(denied());
        }
        let text = block["text"].as_str().ok_or_else(denied)?;
        content.push(json!({"type":kind,"text":text}));
    }
    Ok(json!({"type":"message","role":item["role"],"content":content}))
}

pub(super) fn project(manifest: &Manifest, bytes: &[u8]) -> Result<Projection> {
    let original: Value = serde_json::from_slice(bytes).map_err(|_| denied())?;
    if !original.as_object().is_some_and(|o| {
        o.keys().all(|key| {
            matches!(
                key.as_str(),
                "model"
                    | "stream"
                    | "input"
                    | "instructions"
                    | "tools"
                    | "tool_choice"
                    | "parallel_tool_calls"
                    | "reasoning"
                    | "store"
                    | "include"
                    | "text"
                    | "max_output_tokens"
                    | "stream_options"
                    | "prompt_cache_key"
                    | "prompt_cache_options"
                    | "client_metadata"
                    | "metadata"
            )
        })
    }) || original["model"] != manifest.model
        || original["stream"] != true
        || original["store"] != false
        || original
            .get("tool_choice")
            .is_some_and(|v| v != "none" && v != "auto")
        || !original["tools"].is_null()
            && !original["tools"].as_array().is_some_and(|tools| {
                tools.len() <= 256
                    && tools.iter().all(|tool| {
                        matches!(
                            tool["type"].as_str(),
                            Some("function" | "custom" | "namespace" | "local_shell")
                        )
                    })
            })
    {
        return Err(denied());
    }
    let max = match original.get("max_output_tokens") {
        Some(limit) => limit
            .as_u64()
            .filter(|&n| n > 0 && n <= manifest.max_output_tokens)
            .ok_or_else(denied)?,
        None => manifest.max_output_tokens,
    };
    let items = original["input"]
        .as_array()
        .filter(|i| !i.is_empty() && i.len() <= 1024)
        .ok_or_else(denied)?;
    let mut input = Vec::with_capacity(items.len());
    for item in items {
        // Stateless replay can include prior reasoning records. Exclude
        // them in their entirety, including encrypted model-only state.
        if item["type"] != "reasoning" {
            input.push(message(item)?);
        }
    }
    if input.is_empty() {
        return Err(denied());
    }
    let mut body = json!({
        "model":manifest.model,"stream":true,"store":false,"max_output_tokens":max,
        "input":input,"tools":[],"tool_choice":"none","parallel_tool_calls":false
    });
    if let Some(value) = original.get("instructions") {
        body["instructions"] = json!(value.as_str().ok_or_else(denied)?);
    }
    if let Some(effort) = original["reasoning"].get("effort") {
        if !matches!(
            effort.as_str(),
            Some("none" | "minimal" | "low" | "medium" | "high" | "xhigh")
        ) {
            return Err(denied());
        }
        body["reasoning"] = json!({"effort":effort});
    }
    if !safe_fields(&body) {
        return Err(denied());
    }
    let body = body.to_string();
    if body.len() > MAX_INPUT {
        return Err(denied());
    }
    Ok(Projection {
        body,
        beta: None,
        stream: true,
    })
}

fn text_part(part: &Value) -> bool {
    (part["type"] == "output_text"
        && part["text"].is_string()
        && part
            .get("annotations")
            .is_none_or(|a| a.as_array().is_some_and(Vec::is_empty)))
        || (part["type"] == "refusal" && part["refusal"].is_string())
}

fn output(item: &Value) -> bool {
    match item["type"].as_str() {
        Some("message") => {
            item["role"] == "assistant"
                && item["content"]
                    .as_array()
                    .is_some_and(|items| items.iter().all(text_part))
        }
        Some("reasoning") => item["encrypted_content"].is_null(),
        _ => false,
    }
}

#[derive(Default)]
struct Stream {
    id: Option<String>,
    sequence: Option<u64>,
    done: bool,
    bytes: Vec<u8>,
}

impl Stream {
    fn response(&mut self, value: &Value, model: &str, kind: &str) -> Result<()> {
        let id = value["id"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 256)
            .ok_or_else(denied)?;
        let items = value["output"].as_array().ok_or_else(denied)?;
        if value["object"] != "response"
            || value["model"] != model
            || value["store"] != false
            || !value["error"].is_null()
            || !value["previous_response_id"].is_null()
            || !value["conversation"].is_null()
            || !value["access_programs"].is_null()
            || value
                .get("tools")
                .is_some_and(|v| !v.as_array().is_some_and(Vec::is_empty))
            || !items.iter().all(output)
            || self.id.as_ref().is_some_and(|expected| expected != id)
        {
            return Err(denied());
        }
        match kind {
            "response.created" if self.id.is_none() && value["status"] == "in_progress" => {
                self.id = Some(id.to_owned())
            }
            "response.in_progress" if self.id.is_some() && value["status"] == "in_progress" => {}
            "response.completed"
                if self.id.is_some()
                    && value["status"] == "completed"
                    && items.iter().any(|v| {
                        v["type"] == "message"
                            && v["content"].as_array().is_some_and(|c| !c.is_empty())
                    }) =>
            {
                self.done = true;
            }
            _ => return Err(denied()),
        }
        Ok(())
    }

    fn event(&mut self, name: Option<&str>, data: &str, model: &str, secret: &str) -> Result<()> {
        if self.done {
            return Err(denied());
        }
        let value: Value = serde_json::from_str(data).map_err(|_| denied())?;
        let kind = value["type"].as_str().ok_or_else(denied)?;
        let sequence = value["sequence_number"].as_u64().ok_or_else(denied)?;
        if self
            .sequence
            .map_or(sequence > 1, |prev| prev.checked_add(1) != Some(sequence))
            || name.is_some_and(|n| n != kind)
            || (self.id.is_none() && kind != "response.created")
        {
            return Err(denied());
        }
        self.sequence = Some(sequence);
        match kind {
            "response.created" | "response.in_progress" | "response.completed" => {
                self.response(&value["response"], model, kind)?
            }
            "response.output_item.added" | "response.output_item.done"
                if output(&value["item"]) => {}
            "response.content_part.added" | "response.content_part.done"
                if text_part(&value["part"]) => {}
            "response.output_text.delta" | "response.refusal.delta"
                if value["delta"].is_string() => {}
            "response.output_text.done" if value["text"].is_string() => {}
            "response.refusal.done" if value["refusal"].is_string() => {}
            _ => return Err(denied()),
        }
        let frame = format!("event: {kind}\ndata: {value}\n\n");
        if frame.contains(secret)
            || self.bytes.len().saturating_add(frame.len()) > MAX_RESPONSE as usize
        {
            return Err(denied());
        }
        self.bytes.extend_from_slice(frame.as_bytes());
        Ok(())
    }
}

// Re-encode each validated event to remove SSE control lines, duplicate
// JSON fields and other differences between the host and worker parsers.
pub(super) fn verify(bytes: &[u8], model: &str, secret: &str) -> Result<Vec<u8>> {
    if bytes.is_empty() || bytes.len() > MAX_RESPONSE as usize {
        return Err(denied());
    }
    let s = std::str::from_utf8(bytes).map_err(|_| denied())?;
    if s.contains(secret) {
        return Err(denied());
    }
    let mut stream = Stream::default();
    let mut event = None;
    let mut data = None;
    for line in s.lines() {
        if line.is_empty() {
            if let Some(json) = data.take() {
                stream.event(event.take(), json, model, secret)?;
            } else if event.is_some() {
                return Err(denied());
            }
        } else if line.starts_with(':') {
            continue;
        } else if let Some(name) = line.strip_prefix("event:").filter(|_| event.is_none()) {
            event = Some(name.trim_start());
        } else if let Some(json) = line.strip_prefix("data:").filter(|_| data.is_none()) {
            data = Some(json.trim_start());
        } else {
            return Err(denied());
        }
    }
    if !stream.done || event.is_some() || data.is_some() {
        return Err(denied());
    }
    Ok(stream.bytes)
}
