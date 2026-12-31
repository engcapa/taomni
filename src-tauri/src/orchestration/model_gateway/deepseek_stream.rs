//! DeepSeek puts final usage and a finish reason on the same choice, then
//! sends [DONE]. Neither a checkpoint nor a closed connection is a receipt.
use super::{Manifest, Reading, Result, Usage, denied, public_text};
use serde::{Deserialize, Deserializer};
use zeroize::Zeroizing;

const MAX_FRAMES: usize = 16_384;
const MAX_ANSWER: usize = 32 * 1024;

// include_usage is true on the signed request. Require an explicit null
// on every intermediate frame, never confuse a missing field with null.
fn nullable<'de, D, T>(d: D) -> std::result::Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(d)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    id: String,
    object: String,
    created: u64,
    model: String,
    system_fingerprint: String,
    choices: [Choice; 1],
    #[serde(deserialize_with = "nullable")]
    usage: Option<Usage>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    index: u8,
    delta: Delta,
    #[serde(deserialize_with = "nullable")]
    finish_reason: Option<String>,
    #[serde(default, rename = "logprobs")]
    _logprobs: (),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delta {
    #[serde(default, deserialize_with = "role")]
    role: Option<String>,
    content: Option<String>,
    #[serde(default, rename = "reasoning_content")]
    _reasoning: (),
    #[serde(default, rename = "tool_calls")]
    _tools: (),
}

fn role<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

struct Identity {
    id: Zeroizing<String>,
    created: u64,
    fingerprint: Zeroizing<String>,
}

#[derive(Default)]
pub(in crate::orchestration::model_gateway) struct Frames {
    identity: Option<Identity>,
    count: usize,
    text: Zeroizing<String>,
    usage: Option<Reading>,
    done: bool,
}

impl Frames {
    pub(in crate::orchestration::model_gateway) fn accept(
        &mut self,
        raw: &[u8],
        manifest: &Manifest,
        key: &str,
    ) -> Result<()> {
        if self.done {
            return Err(denied());
        }
        if self.usage.is_some() {
            if raw.strip_prefix(b" ").unwrap_or(raw) != b"[DONE]" {
                return Err(denied());
            }
            self.done = true;
            return Ok(());
        }
        if self.count >= MAX_FRAMES {
            return Err(denied());
        }
        let frame: Frame = serde_json::from_slice(raw).map_err(|_| denied())?;
        let [choice] = frame.choices;
        let id = Zeroizing::new(frame.id);
        let fingerprint = Zeroizing::new(frame.system_fingerprint);
        let content = Zeroizing::new(choice.delta.content.unwrap_or_default());
        if frame.object != "chat.completion.chunk"
            || frame.model != manifest.model
            || frame.created == 0
            || choice.index != 0
            || [&id, &fingerprint].iter().any(|v| {
                v.is_empty()
                    || v.len() > 256
                    || v.contains(key)
                    || !v.bytes().all(|b| b.is_ascii_graphic())
            })
        {
            return Err(denied());
        }
        match &self.identity {
            None => {
                if choice.delta.role.as_deref() != Some("assistant") {
                    return Err(denied());
                }
                self.identity = Some(Identity {
                    id,
                    created: frame.created,
                    fingerprint,
                });
            }
            Some(first) => {
                if choice.delta.role.is_some()
                    || first.id.as_str() != id.as_str()
                    || first.fingerprint.as_str() != fingerprint.as_str()
                    || first.created != frame.created
                {
                    return Err(denied());
                }
            }
        }
        match (choice.finish_reason.as_deref(), frame.usage) {
            (None, None) => {
                if (self.count > 0 && content.is_empty())
                    || self.text.len().saturating_add(content.len()) > MAX_ANSWER
                {
                    return Err(denied());
                }
                self.text.push_str(&content);
            }
            (Some("stop"), Some(usage)) => {
                if !content.is_empty()
                    || !public_text(&self.text, MAX_ANSWER)
                    || self.text.contains(key)
                {
                    return Err(denied());
                }
                let counts = usage.checked(manifest.max_output_tokens)?;
                let first = self.identity.as_ref().ok_or_else(denied)?;
                self.usage = Some(Reading::deepseek(&first.id, counts)?);
            }
            _ => return Err(denied()),
        }
        self.count += 1;
        Ok(())
    }

    pub(in crate::orchestration::model_gateway) fn complete(&self) -> bool {
        self.done
    }

    pub(in crate::orchestration::model_gateway) fn finish(
        self,
    ) -> Result<(Zeroizing<String>, Reading)> {
        if !self.done {
            return Err(denied());
        }
        Ok((self.text, self.usage.ok_or_else(denied)?))
    }
}
