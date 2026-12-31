//! Signed one-turn Chat Completions. The local peer sends only a session,
//! a question and the already signed model/limit. Core constructs the body.
use super::{
    Result,
    contract::{Manifest, Projection, safe_fields},
    denied,
    gemini::plain,
    measurement::{Counts, Reading},
};
use serde::Deserialize;
use serde_json::{Value, json};
use zeroize::Zeroizing;

#[path = "deepseek_stream.rs"]
mod events;
pub(super) use events::Frames;

pub(super) const ENDPOINT: &str = "https://api.deepseek.com/chat/completions";
pub(super) const LOCAL: &str = "/v1/taomni/deepseek";
pub(super) const MAX_BYTES: u64 = 256 * 1024;

pub(super) fn model(name: &str) -> bool {
    matches!(name, "deepseek-flash" | "deepseek-v4-pro")
}

fn public_text(text: &str, limit: usize) -> bool {
    plain(text, limit)
        && safe_fields(&Value::String(text.to_owned()))
        && !text
            .to_ascii_lowercase()
            .match_indices("sk-")
            .any(|(i, _)| i == 0 || !text.as_bytes()[i - 1].is_ascii_alphanumeric())
        && !text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

pub(super) fn canonical(manifest: &Manifest, text: &str) -> Result<String> {
    if !manifest.deepseek() || !public_text(text, 16 * 1024) {
        return Err(denied());
    }
    let mut body = json!({
        "model": manifest.model,
        "messages": [{"role":"user", "content":text}],
        "max_tokens": manifest.max_output_tokens,
        "thinking": {"type":"disabled"},
        "stream": manifest.deepseek_stream()
    });
    if manifest.deepseek_stream() {
        body["stream_options"] = json!({"include_usage": true});
    }
    Ok(body.to_string())
}

// Re-derive the privileged request, even when a previously reviewed
// projection is passed down by a different caller.
pub(super) fn check(manifest: &Manifest, request: &Projection, key: &str) -> Result<()> {
    let body: Value = serde_json::from_str(&request.body).map_err(|_| denied())?;
    let text = body["messages"][0]["content"].as_str().ok_or_else(denied)?;
    if request.stream != manifest.deepseek_stream()
        || request.beta.is_some()
        || request.local_session.is_none()
        || text.contains(key)
        || canonical(manifest, text)? != request.body
    {
        return Err(denied());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    id: String,
    object: String,
    created: u64,
    model: String,
    system_fingerprint: String,
    choices: [Choice; 1],
    usage: Usage,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    index: u8,
    message: Message,
    finish_reason: String,
    // The documented non-logprobs response can omit this key or carry null.
    #[serde(default, rename = "logprobs")]
    _logprobs: (),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Message {
    role: String,
    content: String,
    #[serde(default, rename = "reasoning_content")]
    _reasoning: (),
    #[serde(default, rename = "tool_calls")]
    _tools: (),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Usage {
    prompt_tokens: u32,
    completion_tokens: u32,
    total_tokens: u32,
    prompt_tokens_details: Input,
    prompt_cache_hit_tokens: u32,
    prompt_cache_miss_tokens: u32,
    #[serde(default)]
    completion_tokens_details: Output,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    cached_tokens: u32,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Output {
    #[serde(default)]
    reasoning_tokens: u32,
    #[serde(default)]
    safety_tokens: u32,
}

impl Usage {
    fn checked(&self, limit: u64) -> Result<Counts> {
        let hit = self.prompt_cache_hit_tokens;
        let miss = self.prompt_cache_miss_tokens;
        let out = self.completion_tokens;
        if out == 0
            || u64::from(out) > limit
            || self.prompt_tokens == 0
            || self.prompt_tokens > 393_216
            || self.prompt_tokens.checked_add(out) != Some(self.total_tokens)
            || hit.checked_add(miss) != Some(self.prompt_tokens)
            || hit != self.prompt_tokens_details.cached_tokens
            || self.completion_tokens_details.reasoning_tokens != 0
            || self.completion_tokens_details.safety_tokens > out
        {
            return Err(denied());
        }
        // Prompt tokens already include hits. Safety review tokens are a
        // subset of completion_tokens, never a separate charge.
        Ok(Counts {
            input: self.prompt_tokens,
            output: out,
            cache_read: Some(hit),
            cache_write: None,
            reasoning: None,
        })
    }
}

pub(super) fn response(
    raw: &[u8],
    manifest: &Manifest,
    key: &str,
) -> Result<(Zeroizing<String>, Reading)> {
    if !manifest.deepseek()
        || manifest.deepseek_stream()
        || raw.len() as u64 > MAX_BYTES
        || !manifest.accepts_key(key)
    {
        return Err(denied());
    }
    let reply: Response = serde_json::from_slice(raw).map_err(|_| denied())?;
    let [choice] = reply.choices;
    let answer = Zeroizing::new(choice.message.content);
    if reply.object != "chat.completion"
        || reply.model != manifest.model
        || reply.created == 0
        || reply.system_fingerprint.is_empty()
        || reply.system_fingerprint.len() > 256
        || !reply
            .system_fingerprint
            .bytes()
            .all(|b| b.is_ascii_graphic())
        || choice.index != 0
        || choice.finish_reason != "stop"
        || choice.message.role != "assistant"
        || !public_text(&answer, 32 * 1024)
        || answer.contains(key)
    {
        return Err(denied());
    }
    let counts = reply.usage.checked(manifest.max_output_tokens)?;
    Ok((answer, Reading::deepseek(&reply.id, counts)?))
}

#[cfg(test)]
#[path = "deepseek_tests.rs"]
mod tests;
