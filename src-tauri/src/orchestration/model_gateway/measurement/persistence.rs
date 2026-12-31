//! Bind a price only while admitting the original request. The receipt
//! and its usage are published by the same transaction at confirmation.
use super::{Binding, Result, denied};
use crate::orchestration::{pricing_authority, store::OrchestrationStore};
use rusqlite::params;

impl Binding {
    pub(in crate::orchestration::model_gateway) fn at_dispatch(
        mut self,
        store: &OrchestrationStore,
        model: &str,
        now: i64,
    ) -> Self {
        if self.provider == "codex" {
            let prices = store.latest_pricing_snapshot();
            if pricing_authority::signed(&prices.version)
                && prices
                    .reference_rate_at(model, now)
                    .is_some_and(|r| r.model_id == model && r.responses_by_service.is_some())
            {
                self.pricing_window = prices.window_id.filter(|id| *id > 0);
            }
        }
        self
    }

    pub(in crate::orchestration::model_gateway) fn record(
        &self,
        store: &OrchestrationStore,
        operation: &str,
    ) -> Result<()> {
        let Some(value) = &self.reading else {
            return Ok(());
        };
        let counts = value.counts.as_ref();
        let input = counts.map(|v| v.input);
        let output = counts.map(|v| v.output);
        let read = counts.and_then(|v| v.cache_read);
        let write = counts.and_then(|v| v.cache_write);
        let reasoning = counts.and_then(|v| v.reasoning);
        // v31 cache_write is specific to Messages. Each lifetime pair
        // belongs to the same insert as its own total and response ID.
        let changed = match self.provider {
            "claude-code" | "codex" => store.conn.execute(
                "INSERT INTO model_response_usage(operation_id,dispatch_id,epoch,profile_generation,
                    provider,response_ref,input_tokens,output_tokens,cache_read,reasoning,
                    cache_write,claude_writes_5m,claude_writes_1h,
                    codex_writes,codex_writes_30m,codex_writes_12h,
                    claude_thinking,claude_service_tier,claude_speed,codex_service_tier,codex_pricing_window_id)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)",
                params![
                    operation, self.dispatch, self.epoch, store.generation(), self.provider, value.response,
                    input, output, read, reasoning.filter(|_| self.provider == "codex"),
                    write.filter(|_| self.provider == "claude-code"),
                    value.creation.map(|v| v.ephemeral_5m_input_tokens),
                    value.creation.map(|v| v.ephemeral_1h_input_tokens),
                    write.filter(|_| self.provider == "codex"),
                    value.writes.map(|v| v.ttl_30m_tokens),
                    value.writes.map(|v| v.ttl_12h_tokens),
                    reasoning.filter(|_| self.provider == "claude-code"),
                    value.tier.map(|tier| tier as u8),
                    value.speed.map(|speed| speed as u8),
                    value.response_tier.map(|tier| tier as u8),
                    self.pricing_window.filter(|_|counts.is_some())
                ],
            ),
            "deepseek" => store.conn.execute(
                "INSERT INTO deepseek_response_usage(operation_id,dispatch_id,epoch,profile_generation,
                    provider,response_ref,input_tokens,output_tokens,cache_read)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![
                    operation, self.dispatch, self.epoch, store.generation(), self.provider, value.response,
                    input, output, read
                ],
            ),
            "google-gemini" => store.conn.execute(
                "INSERT INTO gemini_response_usage(operation_id,dispatch_id,epoch,profile_generation,
                    provider,response_ref,input_tokens,output_tokens,cache_read,cache_write,reasoning)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                params![
                    operation, self.dispatch, self.epoch, store.generation(), self.provider, value.response,
                    input, output, read, write, reasoning
                ],
            ),
            _ => return Err(denied()),
        }
        .map_err(|_| denied())?;
        if changed != 1 {
            return Err(denied());
        }
        Ok(())
    }
}
