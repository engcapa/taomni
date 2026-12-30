//! Check the complete reply before creating an owner review.
//! Raw provider IDs, provider metadata and opaque thought signatures are
//! never the displayed text, a new session or an instruction to a tool.
use super::{Counts, Manifest, Reading, Result, Zeroizing, denied, plain, safe_fields};
use serde::{Deserialize, de::IgnoredAny};
use serde_json::Value;

#[path = "events.rs"]
mod events;
pub(in crate::orchestration::model_gateway) use events::EventStream;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Output {
    model_version: String,
    response_id: String,
    candidates: [Candidate; 1],
    usage_metadata: Usage,
    prompt_feedback: Option<Feedback>,
    #[serde(rename = "modelStatus")]
    _model_status: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Feedback {
    safety_ratings: Option<Vec<Safety>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Candidate {
    index: Option<u32>,
    finish_reason: String,
    content: Content,
    safety_ratings: Option<Vec<Safety>>,
    token_count: Option<u32>,
    #[serde(rename = "avgLogprobs")]
    _probability: Option<f64>,
}

#[derive(Deserialize)]
struct Safety {
    blocked: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Content {
    role: String,
    parts: Vec<Part>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Part {
    text: String,
    thought: Option<bool>,
    #[serde(rename = "thoughtSignature")]
    _signature: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Usage {
    prompt_token_count: u32,
    #[serde(default)]
    candidates_token_count: u32,
    total_token_count: u32,
    cached_content_token_count: Option<u32>,
    tool_use_prompt_token_count: Option<u32>,
    thoughts_token_count: Option<u32>,
    prompt_tokens_details: Option<Vec<Mode>>,
    cache_tokens_details: Option<Vec<Mode>>,
    candidates_tokens_details: Option<Vec<Mode>>,
    tool_use_prompt_tokens_details: Option<Vec<Mode>>,
    #[serde(rename = "serviceTier")]
    _tier: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Mode {
    modality: String,
    token_count: u32,
}

fn consistent(report: Option<&[Mode]>, total: Option<u32>) -> bool {
    match report {
        None => true,
        Some([]) => total.unwrap_or_default() == 0,
        Some([mode]) => mode.modality == "TEXT" && Some(mode.token_count) == total,
        _ => false,
    }
}

impl Usage {
    fn counts(&self, cap: u64) -> Result<Counts> {
        self.verify(cap, true)
    }

    fn verify(&self, cap: u64, final_counts: bool) -> Result<Counts> {
        let prompt = self.prompt_token_count;
        let answer = self.candidates_token_count;
        let reasoning = self.thoughts_token_count;
        let output = answer
            .checked_add(reasoning.unwrap_or_default())
            .ok_or_else(denied)?;
        let cached = self.cached_content_token_count;
        if prompt == 0
            || (final_counts && answer == 0)
            || u64::from(output) > cap
            || prompt.checked_add(output) != Some(self.total_token_count)
            || self.tool_use_prompt_token_count.unwrap_or_default() != 0
            || cached.is_some_and(|n| n > prompt)
            || !consistent(self.prompt_tokens_details.as_deref(), Some(prompt))
            || !consistent(self.candidates_tokens_details.as_deref(), Some(answer))
            || !consistent(self.cache_tokens_details.as_deref(), cached)
            || !consistent(self.tool_use_prompt_tokens_details.as_deref(), Some(0))
        {
            return Err(denied());
        }
        Ok(Counts {
            input: prompt,
            output,
            cache_read: cached,
            cache_write: None,
            reasoning,
        })
    }
}

fn clear(ratings: Option<&[Safety]>) -> bool {
    ratings.is_none_or(|items| items.len() <= 32 && !items.iter().any(|r| r.blocked == Some(true)))
}

fn append(text: &mut String, content: Content) -> Result<()> {
    if content.role != "model" || !(1..=128).contains(&content.parts.len()) {
        return Err(denied());
    }
    for part in content.parts {
        let delta = Zeroizing::new(part.text);
        if part.thought == Some(true) || delta.is_empty() || text.len() + delta.len() > 32 * 1024 {
            return Err(denied());
        }
        text.push_str(&delta);
    }
    Ok(())
}

fn check_text(text: &str, key: &str) -> Result<()> {
    if text.contains(key)
        || !plain(text, 32 * 1024)
        || !safe_fields(&Value::String(text.to_owned()))
    {
        return Err(denied());
    }
    Ok(())
}

pub(in crate::orchestration::model_gateway) fn response(
    raw: &[u8],
    manifest: &Manifest,
    key: &str,
) -> Result<(Zeroizing<String>, Reading)> {
    if !manifest.gemini()
        || manifest.gemini_stream()
        || !manifest.accepts_key(key)
        || raw.len() > 512 * 1024
    {
        return Err(denied());
    }
    let reply: Output = serde_json::from_slice(raw).map_err(|_| denied())?;
    let [candidate] = reply.candidates;
    if reply.model_version != manifest.model
        || candidate.finish_reason != "STOP"
        || candidate.index.unwrap_or(0) != 0
        || candidate
            .token_count
            .is_some_and(|n| n != reply.usage_metadata.candidates_token_count)
        || !clear(candidate.safety_ratings.as_deref())
        || reply
            .prompt_feedback
            .is_some_and(|p| !clear(p.safety_ratings.as_deref()))
        || reply.response_id.contains(key)
    {
        return Err(denied());
    }
    let mut text = Zeroizing::new(String::new());
    append(&mut text, candidate.content)?;
    check_text(&text, key)?;
    let counts = reply.usage_metadata.counts(manifest.max_output_tokens)?;
    Ok((text, Reading::gemini(&reply.response_id, counts)?))
}
