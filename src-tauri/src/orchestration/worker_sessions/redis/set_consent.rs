//! Consent is for the exact scope, source, subscriber, key and order. A
//! hash consent, one selected member or wildcard cannot authorize this.
use super::members;
use crate::orchestration::worker_sessions::{OrchestrationService, Result, Review, Scope, denied};
use serde::{Deserialize, Deserializer};

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::orchestration::worker_sessions) struct Consent {
    confirmed: bool,
    all_members_public: bool,
    target_ref: String,
    set_owner: String,
    key: String,
    members: Vec<String>,
}

pub(in crate::orchestration::worker_sessions) fn consent<'de, D: Deserializer<'de>>(
    input: D,
) -> std::result::Result<Option<Consent>, D::Error> {
    Consent::deserialize(input).map(Some)
}

pub(in crate::orchestration::worker_sessions) fn confirm(
    owner: &OrchestrationService,
    review: &Review,
    value: Option<&Consent>,
) -> Result<Option<String>> {
    if review.access.scope != Scope::RedisSetMembers {
        return if value.is_none() {
            Ok(None)
        } else {
            Err(denied())
        };
    }
    let consent = value.ok_or_else(denied)?;
    let remote = review.remote().map_err(|_| denied())?;
    let target = &remote.source.target;
    let grant = remote.selection_grant.as_ref().ok_or_else(denied)?;
    let (key, ordered) = members(target).map_err(|_| denied())?;
    let reference = target.digest();
    if !consent.confirmed
        || !consent.all_members_public
        || consent.target_ref != reference
        || consent.key != key
        || consent.members.as_slice() != ordered
    {
        return Err(denied());
    }
    grant.accept(owner, Scope::RedisSetMembers, &consent.set_owner)?;
    Ok(Some(reference))
}
