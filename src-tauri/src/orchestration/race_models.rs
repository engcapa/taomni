//! A contestant always gets a writable checkout. Only model routes which
//! survive that exact launch contract can be registered. In particular, the
//! accounting label "acp" alone cannot prove a v2 peer was authorized.
use super::{ErrorCode, OrchestrationError};
use crate::orchestration::provider_label::{Rejection, Route, Target, parse};
use serde_json::{Value, json};

pub(super) struct Model<'a> {
    input: &'a str,
    target: Target<'a>,
}

impl<'a> Model<'a> {
    pub(super) fn is_default(&self) -> bool {
        self.target.model.is_none()
    }

    pub(super) fn provider(&self) -> &'static str {
        self.target.route.provider()
    }

    // Keep the receipt, task title and branch label compatible. A default
    // display label is never a CLI argument or a quoted model identifier.
    pub(super) fn label(&self) -> &'a str {
        self.target.model.unwrap_or(self.input)
    }

    pub(super) fn spec(&self, race: &str, objective: &str, key: &str, limit: u128) -> Value {
        let mut spec = json!({
            "raceId": race,
            "providerInstance": self.provider(),
            "objective": objective,
            "budgetScopeKey": key,
            "budgetLimitNano": limit.to_string(),
            "estimatedTurnNano": limit.clamp(1,100_000_000).to_string(),
            "planOnly": false
        });
        match self.target.model {
            Some(model) => spec["modelId"] = json!(model),
            None => spec["raceDefault"] = json!(self.input),
        }
        spec
    }
}

pub(super) fn is_default(label: &str, provider: &str) -> bool {
    parse(label, None).is_ok_and(|target| {
        target.model.is_none()
            && target.route != Route::AcpV2
            && target.route.provider() == provider
    })
}

pub(super) fn resolve(inputs: &[String]) -> Result<Vec<Model<'_>>, OrchestrationError> {
    let mut models: Vec<Model<'_>> = Vec::with_capacity(inputs.len());
    for input in inputs {
        if input.trim().eq_ignore_ascii_case("Taomni Built-in") {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.builtInCannotSpawnExternalActor",
            ));
        }
        // The generic resolver also accepts individually approved PTY and
        // personal API plans. A race does not supply those dedicated grants.
        let target = parse(input, None).map_err(|reason| {
            OrchestrationError::new(
                match reason {
                    Rejection::Unavailable => ErrorCode::ToolUnavailable,
                    Rejection::Invalid => ErrorCode::InvalidInput,
                },
                false,
                "orch.error.unsupportedAgent",
            )
        })?;
        if target.route == Route::AcpV2 {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.scopeDenied",
            ));
        }
        let duplicate = models.iter().any(|old| {
            old.target.route == target.route
                && match (old.target.model, target.model) {
                    (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
                    // A default may resolve to any explicit model on that route.
                    _ => true,
                }
        });
        if duplicate {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.raceNeedsMultipleModels",
            ));
        }
        models.push(Model { input, target });
    }
    Ok(models)
}
