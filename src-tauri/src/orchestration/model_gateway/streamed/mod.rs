//! Strict, bounded SSE framing. Do not forward raw control fields, comments,
//! split secrets, unreviewed tools or a terminal frame followed by bad data.
use super::{Result, contract::MAX_RESPONSE, denied, responses};
use serde_json::Value;

mod messages;
mod output;
pub(super) use messages::Messages;
pub(super) use output::outgoing;
#[cfg(test)]
mod tests;

const MAX_EVENTS: usize = 48 * 1024;

enum Protocol {
    Messages(Messages),
    Responses(responses::Stream),
}

struct Decoder {
    protocol: Protocol,
    measurement: super::measurement::Capture,
    line: Vec<u8>,
    name: Option<String>,
    data: Option<String>,
    frames: usize,
    received: usize,
    encoded: usize,
    pending: Vec<u8>,
    prefix: Vec<u8>,
    buffered: bool,
}

pub(super) fn contains_key_material(value: &Value, key: &str) -> bool {
    match value {
        Value::Object(map) => map
            .iter()
            .any(|(name, v)| name.contains(key) || contains_key_material(v, key)),
        Value::Array(items) => items.iter().any(|v| contains_key_material(v, key)),
        Value::String(text) => text.contains(key),
        _ => false,
    }
}

impl Decoder {
    fn new(responses: bool, approved: &str) -> Result<Self> {
        let protocol = if responses {
            Protocol::Responses(responses::Stream::default())
        } else {
            Protocol::Messages(Messages::from_request(approved)?)
        };
        Ok(Self {
            protocol,
            measurement: super::measurement::Capture::default(),
            line: vec![],
            name: None,
            data: None,
            frames: 0,
            received: 0,
            encoded: 0,
            pending: vec![],
            prefix: vec![],
            buffered: false,
        })
    }

    /// Hold back complete frames that end in a possible credential prefix.
    /// This also catches JSON-escaped and cross-event text echoes.
    fn protect(&mut self, text: &str, key: &str) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let mut joined = std::str::from_utf8(&self.prefix)
            .map_err(|_| denied())?
            .to_owned();
        joined.push_str(text);
        if joined.contains(key) {
            return Err(denied());
        }
        let pattern = key.as_bytes();
        let bytes = joined.as_bytes();
        let end = pattern.len().saturating_sub(1).min(bytes.len());
        let common = (1..=end)
            .rev()
            .find(|&n| bytes.ends_with(&pattern[..n]))
            .unwrap_or(0);
        self.prefix.clear();
        self.prefix.extend_from_slice(&pattern[..common]);
        Ok(())
    }

    fn frame(&mut self, model: &str, secret: &str, ready: &mut Vec<u8>) -> Result<()> {
        let Some(data) = self.data.take() else {
            return if self.name.is_none() {
                Ok(())
            } else {
                Err(denied())
            };
        };
        self.frames += 1;
        if self.frames > MAX_EVENTS {
            return Err(denied());
        }
        let mut value: Value = serde_json::from_str(&data).map_err(|_| denied())?;
        if contains_key_material(&value, secret) {
            return Err(denied());
        }
        let kind = value["type"].as_str().ok_or_else(denied)?.to_owned();
        if self.name.take().is_some_and(|n| n != kind) {
            return Err(denied());
        }
        let buffer = match &mut self.protocol {
            Protocol::Messages(state) => state.check(&kind, &value, model, secret)?,
            Protocol::Responses(state) => state.check(&kind, &value, model, secret)?,
        };
        self.measurement.observe(&kind, &data)?;
        self.buffered |= buffer;
        if kind == "message_start" {
            // A start cannot carry a final reason, even from a legacy peer.
            value["message"]["stop_reason"] = Value::Null;
        }
        let text = match kind.as_str() {
            "content_block_start" => value["content_block"]["text"].as_str(),
            "content_block_delta" => value["delta"]["text"].as_str(),
            "response.output_text.delta" | "response.refusal.delta" => value["delta"].as_str(),
            _ => None,
        };
        if let Some(delta) = text {
            self.protect(delta, secret)?;
        }
        let encoded = format!("event: {kind}\ndata: {value}\n\n");
        self.encoded = self.encoded.checked_add(encoded.len()).ok_or_else(denied)?;
        if self.encoded > MAX_RESPONSE as usize || encoded.contains(secret) {
            return Err(denied());
        }
        self.pending.extend_from_slice(encoded.as_bytes());
        if !self.buffered && self.prefix.is_empty() {
            ready.append(&mut self.pending);
        }
        Ok(())
    }

    fn push(&mut self, mut bytes: &[u8], model: &str, secret: &str) -> Result<Vec<u8>> {
        self.received = self.received.checked_add(bytes.len()).ok_or_else(denied)?;
        if self.received > MAX_RESPONSE as usize || !secret.is_ascii() || secret.is_empty() {
            return Err(denied());
        }
        let mut ready = Vec::new();
        while !bytes.is_empty() {
            let Some(len) = bytes.iter().position(|v| *v == b'\n') else {
                self.line.extend_from_slice(bytes);
                break;
            };
            self.line.extend_from_slice(&bytes[..len]);
            bytes = &bytes[len + 1..];
            if self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            let line = std::str::from_utf8(&self.line).map_err(|_| denied())?;
            if line.contains(['\r', '\0']) || line.contains(secret) {
                return Err(denied());
            }
            if line.is_empty() {
                self.frame(model, secret, &mut ready)?;
            } else if line.starts_with(':') {
                // Ignore SSE comments. No arbitrary text reaches the client.
            } else if let Some(name) = line.strip_prefix("event:").filter(|_| self.name.is_none()) {
                self.name = Some(name.trim_start().to_owned());
            } else if let Some(data) = line.strip_prefix("data:").filter(|_| self.data.is_none()) {
                self.data = Some(data.trim_start().to_owned());
            } else {
                return Err(denied());
            }
            self.line.clear();
        }
        Ok(ready)
    }

    #[cfg(test)]
    fn finish(self) -> Result<Vec<u8>> {
        self.finish_with_usage().map(|(data, _)| data)
    }

    fn finish_with_usage(self) -> Result<(Vec<u8>, super::measurement::Reading)> {
        let done = match self.protocol {
            Protocol::Messages(m) => m.complete(),
            Protocol::Responses(r) => r.complete(),
        };
        if !done
            || self.name.is_some()
            || self.data.is_some()
            || !self.line.is_empty()
            || self.pending.is_empty()
        {
            return Err(denied());
        }
        Ok((self.pending, self.measurement.finish()?))
    }
}

// A non-streaming upstream can serve the local streaming client only
// after the complete projected event sequence has passed the normal
// framing, credential, identity, usage and terminal checks.
pub(super) fn buffered(
    bytes: &[u8],
    model: &str,
    secret: &str,
) -> Result<(Vec<u8>, super::measurement::Reading)> {
    let mut parser = Decoder::new(true, "{}")?;
    let mut out = parser.push(bytes, model, secret)?;
    let (last, reading) = parser.finish_with_usage()?;
    out.extend_from_slice(&last);
    Ok((out, reading))
}

#[cfg(test)]
pub(super) fn verify(bytes: &[u8], model: &str, secret: &str, responses: bool) -> Result<Vec<u8>> {
    let mut parser = Decoder::new(responses, "{}")?;
    let mut output = parser.push(bytes, model, secret)?;
    output.extend(parser.finish()?);
    Ok(output)
}
