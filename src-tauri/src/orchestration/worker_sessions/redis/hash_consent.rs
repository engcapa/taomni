//! Owner consent includes the exact field order, never a wildcard or
//! arbitrary subset. A different subscriber cannot spend a pending ticket.
use super::{Target, fields};
use crate::orchestration::worker_sessions::{OrchestrationService, Result, Review, Scope, denied};
use serde::{Deserialize, Deserializer};
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::orchestration::worker_sessions) struct Consent {
    confirmed: bool,
    target_ref: String,
    hash_owner: String,
    key: String,
    fields: Vec<String>,
}

pub(in crate::orchestration::worker_sessions) fn consent<'de, D: Deserializer<'de>>(
    input: D,
) -> std::result::Result<Option<Consent>, D::Error> {
    Consent::deserialize(input).map(Some)
}

pub(in crate::orchestration::worker_sessions) fn subscriber<'de, D: Deserializer<'de>>(
    input: D,
) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(input).map(Some)
}

pub(in crate::orchestration::worker_sessions) struct Grant {
    subscriber: String,
    confirmed: OnceLock<()>,
    operation: OnceLock<String>,
}

impl Grant {
    pub(in crate::orchestration::worker_sessions) fn new(
        owner: &OrchestrationService,
        target: &Target,
        subscriber: Option<String>,
    ) -> Result<Option<Self>> {
        if target.scope() != Scope::RedisHashFlags {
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
            confirmed: OnceLock::new(),
            operation: OnceLock::new(),
        }))
    }

    pub(in crate::orchestration::worker_sessions) fn subscriber(&self) -> &str {
        &self.subscriber
    }

    pub(in crate::orchestration::worker_sessions) fn opened(&self, id: &str) -> Result<()> {
        if self.confirmed.get().is_none() || id.is_empty() {
            return Err(denied());
        }
        self.operation.set(id.to_owned()).map_err(|_| denied())
    }

    pub(in crate::orchestration::worker_sessions) fn belongs_to(&self, id: &str) -> bool {
        self.operation.get().map(String::as_str) == Some(id)
    }

    pub(in crate::orchestration::worker_sessions) fn verify(
        &self,
        owner: &OrchestrationService,
    ) -> Result<()> {
        // Once the original authorization is committed, a normal refresh
        // must not transfer or duplicate that operation. Its own receipt,
        // confirmed decision and the exact lease govern publication.
        if self.operation.get().is_none() {
            owner.with_owner_subscription(&self.subscriber, || Ok(()))?;
        }
        Ok(())
    }
}

pub(in crate::orchestration::worker_sessions) fn confirm(
    owner: &OrchestrationService,
    review: &Review,
    value: Option<&Consent>,
) -> Result<Option<String>> {
    if review.access.scope != Scope::RedisHashFlags {
        return if value.is_none() {
            Ok(None)
        } else {
            Err(denied())
        };
    }
    let consent = value.ok_or_else(denied)?;
    let remote = review.remote().map_err(|_| denied())?;
    let grant = remote.hash_grant.as_ref().ok_or_else(denied)?;
    let target = &remote.source.target;
    let (key, ordered) = fields(target).map_err(|_| denied())?;
    let reference = target.digest();
    if !consent.confirmed
        || consent.hash_owner != grant.subscriber
        || grant.operation.get().is_some()
        || consent.target_ref != reference
        || consent.key != key
        || consent.fields.as_slice() != ordered
    {
        return Err(denied());
    }
    grant.verify(owner)?;
    grant.confirmed.set(()).map_err(|_| denied())?;
    Ok(Some(reference))
}
