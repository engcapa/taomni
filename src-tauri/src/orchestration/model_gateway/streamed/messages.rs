//! Strict Claude Messages stream order. Only a leading sequence of text
//! blocks is provisional. A tool, opaque block or stop reason fences the
//! remaining output until the full terminal response has been verified.
use super::{Result, denied};
use serde_json::Value;
use std::collections::BTreeSet;

enum Block {
    Text,
    Tool { partial: String, initial: bool },
    Thinking,
    Redacted,
}

#[derive(Default)]
pub(in crate::orchestration::model_gateway) struct Messages {
    started: bool,
    delta: bool,
    stop: bool,
    done: bool,
    index: u64,
    current: Option<Block>,
    tool_used: bool,
    tools: BTreeSet<String>,
    buffered: bool,
}

fn valid_message(value: &Value, model: &str) -> bool {
    value["type"] == "message"
        && value["model"] == model
        && value["role"] == "assistant"
        && value["id"]
            .as_str()
            .is_some_and(|s| !s.is_empty() && s.len() <= 256)
}

fn approved(body: &str) -> Result<BTreeSet<String>> {
    let request: Value = serde_json::from_str(body).map_err(|_| denied())?;
    let mut allowed = BTreeSet::new();
    if let Some(tools) = request.get("tools") {
        for tool in tools.as_array().ok_or_else(denied)? {
            let name = tool["name"]
                .as_str()
                .filter(|v| !v.is_empty())
                .ok_or_else(denied)?;
            if !allowed.insert(name.to_owned()) {
                return Err(denied());
            }
        }
    }
    Ok(allowed)
}

impl Messages {
    pub fn from_request(body: &str) -> Result<Self> {
        Ok(Self {
            tools: approved(body)?,
            ..Self::default()
        })
    }

    fn start(&mut self, block: &Value) -> Result<()> {
        if self.current.is_some() {
            return Err(denied());
        }
        let current = match block["type"].as_str() {
            Some("text") if block["text"].is_string() => Block::Text,
            Some("tool_use")
                if block["name"]
                    .as_str()
                    .is_some_and(|s| self.tools.contains(s))
                    && block["id"].as_str().is_some_and(|s| !s.is_empty())
                    && block["input"].is_object() =>
            {
                self.tool_used = true;
                Block::Tool {
                    partial: String::new(),
                    initial: block["input"].as_object().is_some_and(|v| !v.is_empty()),
                }
            }
            Some("thinking") if block["thinking"].is_string() => Block::Thinking,
            Some("redacted_thinking") if block["data"].is_string() => Block::Redacted,
            _ => return Err(denied()),
        };
        if !matches!(current, Block::Text) {
            self.buffered = true;
        }
        self.current = Some(current);
        Ok(())
    }

    fn append(&mut self, delta: &Value) -> Result<()> {
        match (&mut self.current, delta["type"].as_str()) {
            (Some(Block::Text), Some("text_delta")) if delta["text"].is_string() => {}
            (
                Some(Block::Tool {
                    partial,
                    initial: false,
                }),
                Some("input_json_delta"),
            ) => {
                partial.push_str(delta["partial_json"].as_str().ok_or_else(denied)?);
            }
            (Some(Block::Thinking), Some("thinking_delta")) if delta["thinking"].is_string() => {}
            (Some(Block::Thinking), Some("signature_delta")) if delta["signature"].is_string() => {}
            _ => return Err(denied()),
        }
        Ok(())
    }

    fn close(&mut self, secret: &str) -> Result<()> {
        let block = self.current.take().ok_or_else(denied)?;
        if let Block::Tool { partial, .. } = block
            && !partial.is_empty()
        {
            let args: Value = serde_json::from_str(&partial).map_err(|_| denied())?;
            if !args.is_object() || super::contains_key_material(&args, secret) {
                return Err(denied());
            }
        }
        self.index = self.index.checked_add(1).ok_or_else(denied)?;
        Ok(())
    }

    fn reason(&mut self, why: &Value) -> Result<()> {
        if why.is_null() {
            return Ok(());
        }
        if self.stop
            || !matches!(
                why.as_str(),
                Some(
                    "end_turn"
                        | "max_tokens"
                        | "stop_sequence"
                        | "refusal"
                        | "tool_use"
                        | "model_context_window_exceeded"
                )
            )
            || (why == "tool_use") != self.tool_used
        {
            return Err(denied());
        }
        self.stop = true;
        Ok(())
    }

    pub fn check(&mut self, kind: &str, val: &Value, model: &str, secret: &str) -> Result<bool> {
        if self.done {
            return Err(denied());
        }
        match kind {
            "ping" => {}
            "message_start"
                if !self.started
                    && valid_message(&val["message"], model)
                    && val["message"]["content"]
                        .as_array()
                        .is_some_and(Vec::is_empty) =>
            {
                self.started = true;
            }
            "content_block_start" | "content_block_delta" | "content_block_stop"
                if self.started && !self.delta && val["index"].as_u64() == Some(self.index) =>
            {
                match kind {
                    "content_block_start" => self.start(&val["content_block"])?,
                    "content_block_delta" => self.append(&val["delta"])?,
                    _ => self.close(secret)?,
                }
            }
            "message_delta"
                if self.started && self.current.is_none() && val["delta"].is_object() =>
            {
                self.delta = true;
                self.buffered = true;
                self.reason(&val["delta"]["stop_reason"])?;
            }
            "message_stop" if self.delta && self.stop => self.done = true,
            _ => return Err(denied()),
        }
        Ok(self.buffered)
    }

    pub fn complete(&self) -> bool {
        self.done
    }

    pub fn single(mut self, bytes: &[u8], model: &str, secret: &str) -> Result<Vec<u8>> {
        let msg: Value = serde_json::from_slice(bytes).map_err(|_| denied())?;
        if !valid_message(&msg, model) || super::contains_key_material(&msg, secret) {
            return Err(denied());
        }
        let mut combined = String::new();
        for part in msg["content"].as_array().ok_or_else(denied)? {
            self.start(part)?;
            if let Some(text) = part["text"].as_str() {
                combined.push_str(text);
            }
            self.close(secret)?;
        }
        self.reason(&msg["stop_reason"])?;
        let canonical = serde_json::to_vec(&msg).map_err(|_| denied())?;
        if !self.stop || combined.contains(secret) || canonical.len() > super::MAX_RESPONSE as usize
        {
            return Err(denied());
        }
        Ok(canonical)
    }
}
