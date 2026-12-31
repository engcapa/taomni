//! Owner and operation binding shared only by exact, individually
//! acknowledged metadata selections. Each action checks its own fields.
use super::{OrchestrationService, Result, Scope, catalog::Target, denied};
use serde::{Deserialize, Deserializer};
use std::sync::OnceLock;

pub(super) fn subscriber<'de, D: Deserializer<'de>>(
    input: D,
) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(input).map(Some)
}

// Exactly the bound field of this scope may identify the subscriber.
// Matching textual values in two different fields are not interchangeable.
pub(super) fn original(
    requested: Scope,
    fields: impl IntoIterator<Item = (Scope, Option<String>)>,
) -> Result<Option<String>> {
    let mut matched = None;
    for (scope, id) in fields {
        if (requested == scope) != id.is_some() {
            return Err(denied());
        }
        if let Some(id) = id
            && matched.replace(id).is_some()
        {
            return Err(denied());
        }
    }
    if requested.bound_selection() != matched.is_some() {
        return Err(denied());
    }
    Ok(matched)
}

pub(super) struct Grant {
    subscriber: String,
    scope: Scope,
    confirmed: OnceLock<()>,
    operation: OnceLock<String>,
}

impl Grant {
    pub(super) fn new(
        owner: &OrchestrationService,
        target: &Target,
        subscriber: Option<String>,
    ) -> Result<Option<Self>> {
        if !target.scope().bound_selection() {
            return if subscriber.is_none() {
                Ok(None)
            } else {
                Err(denied())
            };
        }
        let subscriber = subscriber
            .filter(|s| !s.is_empty() && s.len() <= 128)
            .ok_or_else(denied)?;
        if !cfg!(target_os = "linux") || owner.is_read_only() {
            return Err(denied());
        }
        owner.with_owner_subscription(&subscriber, || Ok(()))?;
        Ok(Some(Self {
            subscriber,
            scope: target.scope(),
            confirmed: OnceLock::new(),
            operation: OnceLock::new(),
        }))
    }

    pub(super) fn subscriber(&self) -> &str {
        &self.subscriber
    }

    pub(super) fn opened(&self, id: &str) -> Result<()> {
        if self.confirmed.get().is_none() || id.is_empty() {
            return Err(denied());
        }
        self.operation.set(id.to_owned()).map_err(|_| denied())
    }

    pub(super) fn belongs_to(&self, scope: Scope, id: &str) -> bool {
        scope == self.scope && self.operation.get().map(String::as_str) == Some(id)
    }

    pub(super) fn accept(
        &self,
        owner: &OrchestrationService,
        scope: Scope,
        subscriber: &str,
    ) -> Result<()> {
        if self.scope != scope || self.subscriber != subscriber || self.operation.get().is_some() {
            return Err(denied());
        }
        self.verify(owner)?;
        self.confirmed.set(()).map_err(|_| denied())
    }

    pub(super) fn verify(&self, owner: &OrchestrationService) -> Result<()> {
        // Grouped HBase, public Redis scores and versioned object reads require the same subscription
        // through delivery and cancellation. Existing metadata operations
        // retain their reviewed lease across ordinary catalog refreshes.
        if matches!(
            self.scope,
            Scope::HbaseFlags | Scope::ObjectPaths | Scope::RedisPublicScores
        ) || self.operation.get().is_none()
        {
            owner.with_owner_subscription(&self.subscriber, || Ok(()))?;
        }
        Ok(())
    }
}
