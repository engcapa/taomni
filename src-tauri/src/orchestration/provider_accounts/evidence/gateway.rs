//! Projection for the original, already verified account turn. It is a
//! separate source of evidence. A verified price can value a matched
//! ledger row, but the gateway measurement itself is never a second row.
use super::{
    Identity, Key, OrchestrationStore, Result, Value, invalid, json, params, response_log,
};

fn epoch(turn: &str) -> Option<i64> {
    if turn == "turn-1" {
        return Some(1);
    }
    let raw = turn.strip_prefix("resume-")?;
    let value = raw.parse::<i64>().ok()?;
    (value > 1 && raw == value.to_string()).then_some(value)
}

#[derive(Default)]
struct Total {
    tokens: u64,
    provided: u32,
}
impl Total {
    fn add(&mut self, value: Option<u32>) {
        if let Some(value) = value {
            self.tokens += u64::from(value);
            self.provided += 1;
        }
    }
    fn complete(&self, requests: u32) -> Option<u64> {
        (self.provided == requests).then_some(self.tokens)
    }
}

// Count each provider declaration independently. A missing tier must not
// be counted as standard, and a partial reasoning sum is never disclosed.
#[derive(Default)]
struct MessagesProfile {
    thinking: u32,
    tier: [u32; 3],
    speed: [u32; 2],
}

impl MessagesProfile {
    fn add(&mut self, thinking: Option<u32>, tier: Option<u32>, speed: Option<u32>) -> Result<()> {
        if thinking.is_some() {
            self.thinking += 1;
        }
        for (counts, code) in [
            (self.tier.as_mut_slice(), tier),
            (self.speed.as_mut_slice(), speed),
        ] {
            if let Some(code) = code {
                let idx = code.checked_sub(1).ok_or_else(invalid)?;
                *counts.get_mut(idx as usize).ok_or_else(invalid)? += 1;
            }
        }
        Ok(())
    }

    fn project(self, result: &mut Value) {
        if self.thinking != 0 || self.tier != [0; 3] || self.speed != [0; 2] {
            result["messagesProfile"] = json!({
                "thinkingReports": self.thinking,
                "standardTier": self.tier[0], "priorityTier": self.tier[1], "batchTier": self.tier[2],
                "standardSpeed": self.speed[0], "fastSpeed": self.speed[1],
            });
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Basis {
    CountsOnly,
    ConfirmedLogs,
    Unlogged { now: i64 },
}

pub(super) struct Review {
    pub view: Value,
    pub quote: Option<response_log::Quote>,
}

pub(super) fn read(
    s: &OrchestrationStore,
    key: &Key,
    identity: &Identity,
    basis: Basis,
) -> Result<Option<Review>> {
    let Some(epoch) = epoch(&key.turn) else {
        return Ok(None);
    };
    let encoded = serde_json::to_string(identity).map_err(|_| invalid())?;
    let mut stmt=s.conn.prepare(
        "SELECT m.input_tokens,m.output_tokens,m.cache_read,m.cache_write,m.reasoning,
           COALESCE(m.profile_generation=?3 AND m.provider=?4 AND p.profile_generation=?3 AND p.identity_json=?5
               AND e.state='confirmed' AND e.kind='model.request' AND e.dispatch_id=m.dispatch_id
               AND d.task_id=e.task_id AND d.environment_id='local' AND p.verified_at_ms BETWEEN 0 AND e.created_at
               AND length(m.response_ref)=64 AND m.response_ref NOT GLOB '*[^0-9a-f]*'
               AND (m.provider IN ('google-gemini','deepseek') OR cm.operation_id IS NOT NULL),0),
           cm.codex_writes, cm.codex_writes_30m, cm.codex_writes_12h, cm.claude_writes_5m, cm.claude_writes_1h,
           cm.claude_thinking, cm.claude_service_tier, cm.claude_speed, cm.codex_service_tier,m.response_ref, e.target_ref,e.created_at,e.updated_at,
           cm.codex_pricing_window_id
         FROM (
            SELECT seq,operation_id,dispatch_id,epoch,profile_generation,provider,response_ref,
                input_tokens,output_tokens,cache_read,cache_write,reasoning FROM all_model_response_usage
            UNION ALL
            SELECT seq,operation_id,dispatch_id,epoch,profile_generation,provider,response_ref,
                input_tokens,output_tokens,cache_read,NULL,NULL FROM deepseek_response_usage
         ) m LEFT JOIN model_response_usage cm
            ON cm.operation_id=m.operation_id AND cm.provider=m.provider AND cm.seq=m.seq
         LEFT JOIN effects e ON e.operation_id=m.operation_id
         LEFT JOIN dispatch_billing_pins p ON p.dispatch_id=m.dispatch_id AND p.epoch=m.epoch
         LEFT JOIN dispatches d ON d.id=m.dispatch_id
         WHERE m.dispatch_id=?1 AND m.epoch=?2 ORDER BY m.seq LIMIT 17"
    ).map_err(|_|invalid())?;
    let mut results = stmt
        .query(params![
            key.dispatch,
            epoch,
            s.generation(),
            identity.provider,
            encoded
        ])
        .map_err(|_| invalid())?;
    let mut input = Total::default();
    let mut output = Total::default();
    let mut cache_read = Total::default();
    let mut cache_write = Total::default();
    let mut reasoning = Total::default();
    let mut writes = Total::default();
    let mut short = Total::default();
    let mut long = Total::default();
    let mut five_minutes = Total::default();
    let mut one_hour = Total::default();
    let mut profile = MessagesProfile::default();
    let mut tiers = [0_u32; 7];
    let mut observations = Vec::new();
    let mut requests = 0;
    while let Some(row) = results.next().map_err(|_| invalid())? {
        if requests >= 16 || !row.get::<_, bool>(5).map_err(|_| invalid())? {
            return Err(invalid());
        }
        requests += 1;
        let field = |n: usize| row.get::<_, Option<u32>>(n).map_err(|_| invalid());
        let (i, o, read, write, reason) = (field(0)?, field(1)?, field(2)?, field(3)?, field(4)?);
        let (new, minutes, hours) = (field(6)?, field(7)?, field(8)?);
        let (five, hour) = (field(9)?, field(10)?);
        let (thinking, tier, speed) = (field(11)?, field(12)?, field(13)?);
        if (identity.provider == "deepseek"
            && (requests != 1
                || epoch != 1
                || !i.is_some_and(|n| (1..=393216).contains(&n))
                || !o.is_some_and(|n| (1..=8192).contains(&n))
                || read.is_none()))
            || thinking > o
            || ((thinking.is_some() || tier.is_some() || speed.is_some())
                && (identity.provider != "claude-code" || i.is_none()))
            || five.is_some() != hour.is_some()
            || five.zip(hour).is_some_and(|(a, b)| {
                identity.provider != "claude-code" || write.is_none() || a.checked_add(b) != write
            })
            || new.is_some() && (identity.provider != "codex" || i.is_none())
            || minutes.is_some() != hours.is_some()
            || minutes
                .zip(hours)
                .is_some_and(|(a, b)| new.is_none() || a.checked_add(b) != new)
            || read
                .unwrap_or(0)
                .checked_add(new.unwrap_or(0))
                .is_none_or(|n| n > i.unwrap_or(0))
            || i.is_some() != o.is_some()
            // Responses includes one u32 total per request. A second
            // response's spare capacity cannot make an overflow valid.
            || (identity.provider == "codex"
                && i.zip(o).is_some_and(|(input, output)| input.checked_add(output).is_none()))
            || i.is_none() && (read.is_some() || write.is_some() || reason.is_some())
            || u64::from(read.unwrap_or_default()) + u64::from(write.unwrap_or_default())
                > u64::from(i.unwrap_or_default())
            || o.is_some_and(|v| v > 65536)
            || reason > o
            || (!matches!(identity.provider.as_str(), "codex" | "google-gemini")
                && reason.is_some())
            || (identity.provider != "claude-code" && write.is_some())
        {
            return Err(invalid());
        }
        input.add(i);
        output.add(o);
        cache_read.add(read);
        cache_write.add(write);
        reasoning.add(reason.or(thinking));
        profile.add(thinking, tier, speed)?;
        if let Some(code) = field(14)? {
            if identity.provider != "codex" || i.is_none() || o.is_none() {
                return Err(invalid());
            }
            let index = code.checked_sub(1).ok_or_else(invalid)? as usize;
            *tiers.get_mut(index).ok_or_else(invalid)? += 1;
        }
        if !matches!(basis, Basis::CountsOnly) && identity.provider == "codex" {
            observations.push(response_log::Observed {
                reference: row.get(15).map_err(|_| invalid())?,
                input: i,
                output: o,
                cached: read,
                writes: new,
                reasoning: reason,
                tier: field(14)?,
                lifetimes: minutes.zip(hours),
                model: row.get(16).map_err(|_| invalid())?,
                sent: row.get(17).map_err(|_| invalid())?,
                received: row.get(18).map_err(|_| invalid())?,
                pinned: row.get("codex_pricing_window_id").map_err(|_| invalid())?,
            });
        }
        writes.add(new);
        short.add(minutes);
        long.add(hours);
        five_minutes.add(five);
        one_hour.add(hour);
    }
    if requests == 0 {
        return Ok(None);
    }
    // Omitted category counts are unknown. Showing a partial sum would
    // silently turn missing evidence into a zero-valued response.
    let mut evidence = json!({
        "requests":requests,"measured":input.provided,
        "inputTokens":input.complete(requests),"outputTokens":output.complete(requests),
        "cacheRead":cache_read.complete(requests),"cacheWrite":cache_write.complete(requests),
        "reasoning":reasoning.complete(requests),
    });
    if let Some(tokens) = writes.complete(requests) {
        evidence["responsesCache"] = json!({"tokens":tokens, "ttl30mTokens":short.complete(requests),
            "ttl12hTokens":long.complete(requests)});
    }
    if let (Some(five), Some(hour)) = (five_minutes.complete(requests), one_hour.complete(requests))
    {
        evidence["messagesCache"] = json!({"ttl5mTokens":five, "ttl1hTokens":hour});
    }
    profile.project(&mut evidence);
    if tiers.iter().any(|count| *count != 0) {
        // Keep priority, fast and the unresolved auto value separate.
        // Missing reports do not contribute to the default bucket.
        evidence["responsesService"] = response_log::services(tiers);
    }
    let quote = match basis {
        Basis::ConfirmedLogs if !observations.is_empty() => {
            response_log::project(s, key, &observations, &mut evidence)?
        }
        Basis::Unlogged { now } if !observations.is_empty() => {
            if let Some(amount) = response_log::pending(s, key, &observations, now) {
                evidence["responsesEstimate"] = amount;
            }
            // Only the independent log path can return chargeable keys.
            None
        }
        _ => None,
    };
    Ok(Some(Review {
        view: evidence,
        quote,
    }))
}
