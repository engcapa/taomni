//! The Messages service describes capacity and inference speed separately.
//! Neither field changes the output total or establishes a billing price.
use super::{Counts, Creation, Deserialize, Report, Result, cumulative, denied};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub(super) enum Tier {
    Standard = 1,
    Priority = 2,
    Batch = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub(super) enum Speed {
    Standard = 1,
    Fast = 2,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Output {
    thinking_tokens: u32,
}

impl Report {
    pub(super) fn thinking(&self) -> Result<Option<u32>> {
        if self.input_tokens_details.is_some() || self.total_tokens.is_some() {
            return Err(denied());
        }
        let Some(raw) = &self.output_tokens_details else {
            return Ok(None);
        };
        let detail: Output = serde_json::from_str(raw.get()).map_err(|_| denied())?;
        if self
            .output_tokens
            .is_none_or(|n| detail.thinking_tokens > n)
        {
            return Err(denied());
        }
        Ok(Some(detail.thinking_tokens))
    }

    pub(super) fn messages(self) -> Result<Counts> {
        if let Some(detail) = self.cache_creation {
            detail.check(self.cache_creation_input_tokens, None)?;
        }
        let reasoning = self.thinking()?;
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
            reasoning,
        })
    }

    pub(super) fn advance(
        &mut self,
        change: Report,
        last_creation: &mut Option<Creation>,
        last_thinking: &mut Option<u32>,
    ) -> Result<()> {
        // Capacity and speed belong to the original message. A delta
        // cannot supply them later or replace either decision.
        if change.service_tier.is_some() || change.speed.is_some() {
            return Err(denied());
        }
        let thinking = change.thinking()?;
        cumulative(&mut self.input_tokens, change.input_tokens)?;
        cumulative(
            &mut self.cache_read_input_tokens,
            change.cache_read_input_tokens,
        )?;
        if let Some(detail) = change.cache_creation {
            detail.check(change.cache_creation_input_tokens, *last_creation)?;
            *last_creation = Some(detail);
            self.cache_creation = Some(detail);
        } else if change.cache_creation_input_tokens.is_some()
            && change.cache_creation_input_tokens != self.cache_creation_input_tokens
        {
            self.cache_creation = None;
        }
        cumulative(
            &mut self.cache_creation_input_tokens,
            change.cache_creation_input_tokens,
        )?;
        // A larger cumulative total cannot inherit an earlier partial
        // breakdown. Retain the last observed value as a lower bound.
        cumulative(last_thinking, thinking)?;
        if thinking.is_some()
            || change.output_tokens.is_some() && self.output_tokens != change.output_tokens
        {
            self.output_tokens_details = change.output_tokens_details;
        }
        cumulative(&mut self.output_tokens, change.output_tokens)
    }
}
