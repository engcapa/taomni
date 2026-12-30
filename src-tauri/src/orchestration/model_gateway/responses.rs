//! Narrow, stateless, text-only Responses exchange for Codex app-server.
//! Canonicalize both directions. Never forward worker headers, tool definitions,
//! cache IDs, opaque prior state, annotations, or a model-selected action.
use super::{
    Result,
    contract::{MAX_INPUT, Manifest, Projection, safe_fields},
    denied,
};
use serde_json::{Value, json};

#[path = "responses_buffered.rs"]
pub(super) mod buffered;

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
        "model":manifest.model,"stream":!manifest.buffered(),"store":false,"max_output_tokens":max,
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
        stream: !manifest.buffered(),
        local_session: None,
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
pub(super) struct Stream {
    id: Option<String>,
    sequence: Option<u64>,
    done: bool,
    partial: String,
    part: Option<(u64, u64, String)>,
    active: Option<(u64, String)>,
    items: Vec<Item>,
    item_ids: std::collections::BTreeSet<String>,
    part_done: bool,
    rendered: String,
    indexed: Option<bool>,
}

/// Preserve exact part boundaries as well as the concatenated text. A
/// completion cannot swap identical-looking messages or refusal types.
struct Item {
    id: String,
    message: bool,
    parts: Vec<(String, String)>,
}

impl Item {
    fn matches(&self, item: &Value) -> bool {
        if item["id"] != self.id || (item["type"] == "message") != self.message {
            return false;
        }
        if !self.message {
            return self.parts.is_empty() && item["type"] == "reasoning";
        }
        item["content"].as_array().is_some_and(|parts| {
            parts.len() == self.parts.len()
                && self.parts.iter().zip(parts).all(|((kind, text), part)| {
                    part["type"].as_str() == Some(kind.as_str())
                        && text_value(part).ok() == Some(text.as_str())
                })
        })
    }
}

impl Stream {
    fn response(&mut self, value: &Value, model: &str, kind: &str, secret: &str) -> Result<()> {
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
            "response.created"
                if self.id.is_none() && value["status"] == "in_progress" && items.is_empty() =>
            {
                self.id = Some(id.to_owned())
            }
            "response.in_progress"
                if self.id.is_some()
                    && value["status"] == "in_progress"
                    && items.is_empty()
                    && self.rendered.is_empty() => {}
            "response.completed"
                if self.id.is_some()
                    && value["status"] == "completed"
                    && items.iter().any(|v| {
                        v["type"] == "message"
                            && v["content"].as_array().is_some_and(|c| !c.is_empty())
                    }) =>
            {
                if self.active.is_some() || self.part.is_some() {
                    return Err(denied());
                }
                let mut final_text = String::new();
                for item in items.iter().filter(|v| v["type"] == "message") {
                    for part in item["content"].as_array().ok_or_else(denied)? {
                        final_text.push_str(text_value(part)?);
                    }
                }
                if self.indexed == Some(true)
                    && (self.items.len() != items.len()
                        || !self.items.iter().zip(items).all(|(a, b)| a.matches(b)))
                {
                    return Err(denied());
                }
                if final_text.contains(secret)
                    || (self.indexed.is_some() && self.rendered != final_text)
                {
                    return Err(denied());
                }
                self.done = true;
            }
            _ => return Err(denied()),
        }
        Ok(())
    }

    fn item(&mut self, kind: &str, value: &Value) -> Result<()> {
        let index = value["output_index"].as_u64().ok_or_else(denied)?;
        let item = &value["item"];
        let id = item["id"]
            .as_str()
            .filter(|v| !v.is_empty() && v.len() <= 256)
            .ok_or_else(denied)?;
        if !output(item) || self.part.is_some() || self.indexed == Some(false) {
            return Err(denied());
        }
        if kind == "response.output_item.added" {
            if self.active.is_some()
                || index != self.items.len() as u64
                || !self.item_ids.insert(id.to_owned())
                || (item["type"] == "message"
                    && !item["content"].as_array().is_some_and(Vec::is_empty))
            {
                return Err(denied());
            }
            self.indexed = Some(true);
            self.active = Some((index, id.to_owned()));
            self.items.push(Item {
                id: id.to_owned(),
                message: item["type"] == "message",
                parts: Vec::new(),
            });
        } else if self.active.take() != Some((index, id.to_owned()))
            || !self.items.last().is_some_and(|record| record.matches(item))
        {
            return Err(denied());
        }
        Ok(())
    }

    fn text(&mut self, kind: &str, value: &Value) -> Result<()> {
        let labeled = ["item_id", "content_index", "output_index"]
            .iter()
            .any(|k| value.get(k).is_some());
        if self.indexed.is_some_and(|old| old != labeled) {
            return Err(denied());
        }
        self.indexed = Some(labeled);
        if labeled {
            let output = value["output_index"].as_u64().ok_or_else(denied)?;
            let content = value["content_index"].as_u64().ok_or_else(denied)?;
            let item = value["item_id"].as_str().ok_or_else(denied)?;
            if !self
                .active
                .as_ref()
                .is_some_and(|(i, id)| *i == output && id == item)
            {
                return Err(denied());
            }
            let record = self
                .items
                .last_mut()
                .filter(|r| r.message)
                .ok_or_else(denied)?;
            if kind == "response.content_part.added" {
                if self.part.is_some()
                    || content != record.parts.len() as u64
                    || !text_part(&value["part"])
                    || !text_value(&value["part"])?.is_empty()
                {
                    return Err(denied());
                }
                self.part = Some((
                    output,
                    content,
                    value["part"]["type"]
                        .as_str()
                        .ok_or_else(denied)?
                        .to_owned(),
                ));
                self.part_done = false;
                return Ok(());
            }
            let (_, index, part) = self.part.as_ref().ok_or_else(denied)?;
            if content != *index {
                return Err(denied());
            }
            if kind == "response.content_part.done" {
                if !self.part_done
                    || value["part"]["type"].as_str() != Some(part.as_str())
                    || !text_part(&value["part"])
                    || text_value(&value["part"])? != self.partial
                {
                    return Err(denied());
                }
                record
                    .parts
                    .push((part.clone(), std::mem::take(&mut self.partial)));
                self.part = None;
                return Ok(());
            }
            if !kind.starts_with(&format!("response.{part}.")) {
                return Err(denied());
            }
        }
        if self.part_done {
            return Err(denied());
        }
        match kind {
            "response.output_text.delta" | "response.refusal.delta" => {
                let text = value["delta"].as_str().ok_or_else(denied)?;
                self.partial.push_str(text);
                self.rendered.push_str(text);
            }
            "response.output_text.done" | "response.refusal.done" => {
                let key = if kind == "response.refusal.done" {
                    "refusal"
                } else {
                    "text"
                };
                if value[key].as_str() != Some(self.partial.as_str()) {
                    return Err(denied());
                }
                self.part_done = true;
            }
            _ => return Err(denied()),
        }
        Ok(())
    }

    pub(super) fn complete(&self) -> bool {
        self.done
    }

    pub(super) fn check(
        &mut self,
        kind: &str,
        value: &Value,
        model: &str,
        secret: &str,
    ) -> Result<bool> {
        let sequence = value["sequence_number"].as_u64().ok_or_else(denied)?;
        if self.done
            || self
                .sequence
                .map_or(sequence > 1, |prev| prev.checked_add(1) != Some(sequence))
            || (self.id.is_none() && kind != "response.created")
            || value
                .get("response_id")
                .is_some_and(|id| id.as_str() != self.id.as_deref())
        {
            return Err(denied());
        }
        self.sequence = Some(sequence);
        match kind {
            "response.created" | "response.in_progress" | "response.completed" => {
                self.response(&value["response"], model, kind, secret)?
            }
            "response.output_item.added" | "response.output_item.done" => self.item(kind, value)?,
            "response.content_part.added"
            | "response.content_part.done"
            | "response.output_text.delta"
            | "response.output_text.done"
            | "response.refusal.delta"
            | "response.refusal.done" => self.text(kind, value)?,
            _ => return Err(denied()),
        }
        Ok(self.done)
    }
}

fn text_value(part: &Value) -> Result<&str> {
    let key = if part["type"] == "refusal" {
        "refusal"
    } else {
        "text"
    };
    part[key].as_str().ok_or_else(denied)
}

#[cfg(test)]
pub(super) fn verify(bytes: &[u8], model: &str, secret: &str) -> Result<Vec<u8>> {
    super::streamed::verify(bytes, model, secret, true)
}
