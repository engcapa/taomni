//! Capacity and thinking observations belong to one canonical Messages
//! request. Only a verified schedule can turn the pair into a price.
use super::{Basis, ErrorCode, OrchestrationError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const CONFLICT: i64 = -1;
type Result<T> = std::result::Result<T, OrchestrationError>;

fn invalid() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidPricing")
}

#[derive(Clone, Copy, Debug)]
pub(in crate::orchestration) struct Measurement {
    pub basis: Basis,
    pub profile: Profile,
}

impl From<Basis> for Measurement {
    fn from(basis: Basis) -> Self {
        Self {
            basis,
            profile: Profile::default(),
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::orchestration) struct Profile {
    pub tier: Option<i64>,
    pub speed: Option<i64>,
    // Output total at which the stored thinking count was reported.
    // A subsequent larger total needs a new breakdown.
    pub thinking_at: Option<i64>,
}

fn label(value: Option<&Value>, allowed: &[&str]) -> Option<Option<i64>> {
    match value {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(raw)) => allowed
            .iter()
            .position(|s| *s == raw)
            .map(|i| Some(i as i64 + 1)),
        _ => None,
    }
}

impl Measurement {
    pub(in crate::orchestration) fn transcript(usage: &Value, basis: Basis) -> Option<(Self, u64)> {
        let tier = label(
            usage.get("service_tier"),
            &["standard", "priority", "batch"],
        )?;
        let speed = label(usage.get("speed"), &["standard", "fast"])?;
        let (thinking_at, thinking) = match usage.get("output_tokens_details") {
            None | Some(Value::Null) => (None, 0),
            Some(v) => {
                let detail = v.as_object()?;
                let output = usage.get("output_tokens")?.as_u64()?;
                let thinking = detail.get("thinking_tokens")?.as_u64()?;
                if detail.len() != 1 || thinking > output {
                    return None;
                }
                (Some(i64::try_from(output).ok()?), thinking)
            }
        };
        Some((
            Self {
                basis,
                profile: Profile {
                    tier,
                    speed,
                    thinking_at,
                },
            },
            thinking,
        ))
    }
}

fn combine(left: Option<i64>, right: Option<i64>) -> Option<i64> {
    match (left, right) {
        (Some(a), Some(b)) if a != b => Some(CONFLICT),
        _ => left.or(right),
    }
}

impl Profile {
    pub(in crate::orchestration) fn checked(
        self,
        source: &str,
        output: u64,
        thinking: u64,
    ) -> Result<Self> {
        if self == Self::default() {
            return Ok(self);
        }
        if source != "claude_jsonl"
            || thinking > output
            || self
                .tier
                .is_some_and(|n| n != CONFLICT && !(1..=3).contains(&n))
            || self
                .speed
                .is_some_and(|n| n != CONFLICT && !(1..=2).contains(&n))
            || self.thinking_at.is_some_and(|n| {
                n != CONFLICT && (n < 0 || n as u64 > output || thinking > n as u64)
            })
        {
            return Err(invalid());
        }
        Ok(self)
    }

    // Duplicate snapshots arrive in either order. A lower output may
    // only carry a lower or equal thinking count. Conflicts are sticky
    // until an explicitly corrected observation replaces the old row.
    pub(super) fn cumulative(self, before: u64, next: Self, after: u64) -> Self {
        let thinking_at = match (self.thinking_at, next.thinking_at) {
            (Some(a), Some(b))
                if a == CONFLICT
                    || b == CONFLICT
                    || (a == b && before != after)
                    || (a < b && before > after)
                    || (b < a && after > before) =>
            {
                Some(CONFLICT)
            }
            (a, b) => a.max(b),
        };
        Self {
            tier: combine(self.tier, next.tier),
            speed: combine(self.speed, next.speed),
            thinking_at,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagesCoverage {
    pub standard_tier: u64,
    pub priority_tier: u64,
    pub batch_tier: u64,
    pub tier_conflicts: u64,
    pub standard_speed: u64,
    pub fast_speed: u64,
    pub speed_conflicts: u64,
    pub thinking_reports: u64,
    pub thinking_conflicts: u64,
}

impl MessagesCoverage {
    /// Return only the amount suitable for the visible reasoning subtotal.
    /// Older rows without the new provenance keep their original counters.
    pub(super) fn record(
        &mut self,
        profile: Profile,
        source: &str,
        output: u64,
        thinking: u64,
    ) -> Result<u64> {
        profile.checked(source, output, thinking)?;
        match profile.tier {
            Some(1) => self.standard_tier += 1,
            Some(2) => self.priority_tier += 1,
            Some(3) => self.batch_tier += 1,
            Some(CONFLICT) => self.tier_conflicts += 1,
            _ => {}
        }
        match profile.speed {
            Some(1) => self.standard_speed += 1,
            Some(2) => self.fast_speed += 1,
            Some(CONFLICT) => self.speed_conflicts += 1,
            _ => {}
        }
        match profile.thinking_at {
            Some(CONFLICT) => {
                self.thinking_conflicts += 1;
                Ok(0)
            }
            Some(n) if n as u64 == output => {
                self.thinking_reports += 1;
                Ok(thinking)
            }
            Some(_) => Ok(0),
            None => Ok(thinking),
        }
    }
}
