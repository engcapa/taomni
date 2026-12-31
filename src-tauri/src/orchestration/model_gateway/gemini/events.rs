//! Google's streaming method emits GenerateContentResponse objects, not
//! the Messages or Responses event vocabulary. Partial chunks are private.
use super::{
    Content, Counts, Feedback, Manifest, Reading, Result, Safety, Usage, Zeroizing, append,
    check_text, clear, denied,
};
use serde::{Deserialize, de::IgnoredAny};

const MAX_FRAMES: usize = 8192;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Frame {
    response_id: String,
    model_version: String,
    candidates: [Segment; 1],
    prompt_feedback: Option<Feedback>,
    usage_metadata: Option<Usage>,
    #[serde(rename = "modelStatus")]
    _model_status: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Segment {
    index: Option<u32>,
    content: Option<Content>,
    #[serde(default, deserialize_with = "reason")]
    finish_reason: Option<String>,
    safety_ratings: Option<Vec<Safety>>,
    token_count: Option<u32>,
    #[serde(rename = "avgLogprobs")]
    _probability: Option<f64>,
}

fn reason<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

// Usage on non-terminal events is a checkpoint. Never sum snapshots or
// substitute an earlier checkpoint for the last authenticated response.
fn consistent(prior: &Counts, next: &Counts) -> bool {
    let thoughts = |r: &Counts| r.reasoning.unwrap_or_default();
    prior.input == next.input
        && prior.cache_read.is_none_or(|n| next.cache_read == Some(n))
        && thoughts(prior) <= thoughts(next)
        && prior.output - thoughts(prior) <= next.output - thoughts(next)
}

#[derive(Default)]
pub(in crate::orchestration::model_gateway) struct Frames {
    id: Option<Zeroizing<String>>,
    text: Zeroizing<String>,
    prior: Option<Counts>,
    frames: usize,
    final_usage: Option<Reading>,
}

impl Frames {
    pub(in crate::orchestration::model_gateway) fn accept(
        &mut self,
        raw: &[u8],
        manifest: &Manifest,
        key: &str,
    ) -> Result<()> {
        if self.final_usage.is_some() || self.frames >= MAX_FRAMES {
            return Err(denied());
        }
        let reply: Frame = serde_json::from_slice(raw).map_err(|_| denied())?;
        let [segment] = reply.candidates;
        let id = Zeroizing::new(reply.response_id);
        if reply.model_version != manifest.model
            || id.is_empty()
            || id.len() > 256
            || id.contains(key)
            || !id.bytes().all(|b| b.is_ascii_graphic())
            || self
                .id
                .as_ref()
                .is_some_and(|known| known.as_str() != id.as_str())
            || segment.index.unwrap_or(0) != 0
            || !clear(segment.safety_ratings.as_deref())
            || reply
                .prompt_feedback
                .is_some_and(|p| self.frames != 0 || !clear(p.safety_ratings.as_deref()))
        {
            return Err(denied());
        }
        let complete = match segment.finish_reason.as_deref() {
            Some("STOP") => true,
            None => false,
            _ => return Err(denied()),
        };
        if let Some(content) = segment.content {
            append(&mut self.text, content)?;
        } else if !complete || self.text.is_empty() {
            return Err(denied());
        }
        if let Some(report) = reply.usage_metadata {
            let counts = report.verify(manifest.max_output_tokens, complete)?;
            if self
                .prior
                .as_ref()
                .is_some_and(|old| !consistent(old, &counts))
                || segment
                    .token_count
                    .is_some_and(|n| n != report.candidates_token_count)
            {
                return Err(denied());
            }
            if complete {
                check_text(&self.text, key)?;
                self.final_usage = Some(Reading::gemini(&id, counts)?);
            } else {
                self.prior = Some(counts);
            }
        } else if complete || segment.token_count.is_some() {
            return Err(denied());
        }
        self.frames += 1;
        self.id = Some(id);
        Ok(())
    }

    pub(in crate::orchestration::model_gateway) fn complete(&self) -> bool {
        self.final_usage.is_some()
    }

    pub(in crate::orchestration::model_gateway) fn finish(
        self,
    ) -> Result<(Zeroizing<String>, Reading)> {
        Ok((self.text, self.final_usage.ok_or_else(denied)?))
    }
}
