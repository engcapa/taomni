//! A total and a later breakdown describe the same cache writes. Never
//! add the long-lived part to an earlier aggregate saved in the first column.
use super::{ErrorCode, OrchestrationError};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::orchestration) enum Basis {
    Legacy,
    Total,
    Reported,
    Conflict,
}

impl Basis {
    pub(in crate::orchestration) fn read(value: &str) -> Option<Self> {
        Some(match value {
            "legacy" => Self::Legacy,
            "total" => Self::Total,
            "reported" => Self::Reported,
            "conflict" => Self::Conflict,
            _ => return None,
        })
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Legacy => "legacy",
            Self::Total => "total",
            Self::Reported => "reported",
            Self::Conflict => "conflict",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::orchestration) struct Writes {
    pub short: u64,
    pub long: u64,
    pub basis: Basis,
}

fn invalid() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidPricing")
}

fn count(value: &Value) -> Option<u64> {
    value.as_u64().filter(|n| *n <= i64::MAX as u64)
}

impl Writes {
    pub(in crate::orchestration) fn transcript(usage: &Value) -> Option<Self> {
        let data = usage.as_object()?;
        for key in ["input_tokens", "output_tokens", "cache_read_input_tokens"] {
            if let Some(val) = data.get(key) {
                count(val)?;
            }
        }
        let total = match data.get("cache_creation_input_tokens") {
            Some(value) => count(value)?,
            None => 0,
        };
        match data.get("cache_creation") {
            None | Some(Value::Null) => Some(Self {
                short: total,
                long: 0,
                basis: Basis::Total,
            }),
            Some(value) => {
                let detail = value.as_object()?;
                if detail.len() != 2 || !data.contains_key("cache_creation_input_tokens") {
                    return None;
                }
                let short = count(detail.get("ephemeral_5m_input_tokens")?)?;
                let long = count(detail.get("ephemeral_1h_input_tokens")?)?;
                (short.checked_add(long)? == total).then_some(Self {
                    short,
                    long,
                    basis: Basis::Reported,
                })
            }
        }
    }

    pub(in crate::orchestration) fn checked(
        short: u64,
        long: u64,
        basis: Basis,
    ) -> Result<Self, OrchestrationError> {
        let writes = Self { short, long, basis };
        if short.checked_add(long).is_none_or(|n| n > i64::MAX as u64)
            || (matches!(basis, Basis::Total | Basis::Conflict) && long != 0)
            || (basis == Basis::Conflict && short == 0)
        {
            return Err(invalid());
        }
        Ok(writes)
    }

    // Both inputs have passed checked(). The order of repeated streaming
    // snapshots must not change the total or confer a longer lifetime.
    pub(super) fn cumulative(self, next: Self) -> Self {
        use Basis::*;
        let left = self.short + self.long;
        let right = next.short + next.long;
        let total = left.max(right);
        let reported = self.basis == Reported && next.basis == Reported;
        let conflict = self.basis == Conflict
            || next.basis == Conflict
            || (reported
                && ((self.short > next.short && self.long < next.long)
                    || (self.short < next.short && self.long > next.long)));
        if conflict {
            return Self {
                short: total,
                long: 0,
                basis: Conflict,
            };
        }
        if self.basis == Reported && left >= right {
            return self;
        }
        if next.basis == Reported && right >= left {
            return next;
        }
        Self {
            short: total,
            long: 0,
            basis: Total,
        }
    }
}
