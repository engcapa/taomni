//! One public sorted set, one batch of scores in catalog order. Only the
//! original owner sees the key and member names. The worker cannot supply
//! a key, member, range, order, threshold, operation view, route or command.
use super::{Connection, Result, Review, Target, current};
use crate::orchestration::worker_sessions::{
    self,
    Failure::*,
    OrchestrationService, Projection, Scope,
    catalog::{RedisPin, RedisProjection},
    denied,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use zeroize::Zeroizing;

#[path = "score_wire.rs"]
mod wire;

#[derive(Deserialize, Serialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
struct Member {
    name: String,
    alias: String,
}

#[derive(Deserialize, Serialize, PartialEq, Eq, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in super::super) struct Spec {
    all_scores_public: bool,
    members: Vec<Member>,
}

pub(in super::super) fn spec<'de, D: Deserializer<'de>>(
    input: D,
) -> std::result::Result<Option<Spec>, D::Error> {
    Spec::deserialize(input).map(Some)
}

fn label(value: &str) -> bool {
    super::set_members::label(value)
        && !value.split('_').any(|part| {
            matches!(
                part,
                "person"
                    | "salary"
                    | "finance"
                    | "balance"
                    | "credit"
                    | "billing"
                    | "pay"
                    | "wallet"
                    | "location"
                    | "address"
                    | "ip"
                    | "device"
                    | "access"
            )
        })
}

fn selection(key: &str, members: &[Member]) -> bool {
    let Some(suffix) = key
        .strip_prefix("public_scores:")
        .filter(|name| label(name))
    else {
        return false;
    };
    // Disjoint names and aliases prevent an approved alias of one row
    // from exposing another selected member. Never sort the resulting list.
    let mut unique = BTreeSet::from([suffix]);
    (1..=8).contains(&members.len())
        && members.iter().all(|entry| {
            label(&entry.name)
                && label(&entry.alias)
                && unique.insert(entry.name.as_str())
                && unique.insert(entry.alias.as_str())
        })
}

pub(in super::super) fn scope(pin: &RedisPin) -> bool {
    if pin.projection != RedisProjection::PublicScores {
        return pin.public_scores.is_none();
    }
    let [key] = pin.keys.as_slice() else {
        return false;
    };
    pin.public_hash.is_none()
        && pin.public_set.is_none()
        && pin.run_id.bytes().any(|b| b != b'0')
        && pin
            .root_sha256
            .as_ref()
            .is_some_and(|v| v.bytes().any(|b| b != b'0'))
        && pin
            .public_scores
            .as_ref()
            .is_some_and(|spec| spec.all_scores_public && selection(key, &spec.members))
}

pub(in super::super) fn dedicated(target: &Target) -> bool {
    let Some(spec) = target
        .redis
        .as_ref()
        .and_then(|pin| pin.public_scores.as_ref())
    else {
        return false;
    };
    !matches!(
        target.principal.as_str(),
        "default" | "root" | "admin" | "administrator" | "superuser"
    ) && spec.members.iter().all(|entry| {
        entry.name != target.principal
            && entry.alias != target.principal
            && entry.alias != target.id
            && !target.host.split('.').any(|part| entry.alias == part)
    })
}

fn approved(target: &Target) -> Result<(&str, &[Member])> {
    let pin = target.redis.as_ref().ok_or(Failed)?;
    if target.scope() != Scope::RedisPublicScores || !scope(pin) || !dedicated(target) {
        return Err(Failed);
    }
    Ok((
        &pin.keys[0],
        &pin.public_scores.as_ref().ok_or(Failed)?.members,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in super::super) struct Consent {
    confirmed: bool,
    all_scores_public: bool,
    aliases_only: bool,
    score_owner: String,
    target_ref: String,
    key: String,
    members: Vec<Member>,
}

pub(in super::super) fn consent<'de, D: Deserializer<'de>>(
    input: D,
) -> std::result::Result<Option<Consent>, D::Error> {
    Consent::deserialize(input).map(Some)
}

pub(in super::super) fn confirm(
    owner: &OrchestrationService,
    review: &Review,
    input: Option<&Consent>,
) -> worker_sessions::Result<Option<String>> {
    if review.access.scope != Scope::RedisPublicScores {
        return if input.is_none() {
            Ok(None)
        } else {
            Err(denied())
        };
    }
    let value = input.ok_or_else(denied)?;
    let remote = review.remote().map_err(|_| denied())?;
    let target = &remote.source.target;
    let (key, members) = approved(target).map_err(|_| denied())?;
    let reference = target.digest();
    if !value.confirmed
        || !value.all_scores_public
        || !value.aliases_only
        || value.key != key
        || value.members.as_slice() != members
        || value.target_ref != reference
    {
        return Err(denied());
    }
    remote.selection_grant.as_ref().ok_or_else(denied)?.accept(
        owner,
        Scope::RedisPublicScores,
        &value.score_owner,
    )?;
    Ok(Some(reference))
}

pub(in super::super) struct Batch {
    token: String,
    digest: String,
    scores: Zeroizing<Vec<i32>>,
}

pub(in super::super) fn bound(review: &Review, projection: &Projection) -> bool {
    match projection {
        Projection::PublicScores(value) => {
            review.access.scope == Scope::RedisPublicScores
                && !value.token.is_empty()
                && value.token == review.token
                && value.digest == review.resource.digest()
        }
        _ => review.access.scope != Scope::RedisPublicScores,
    }
}

impl Batch {
    pub(in super::super) fn response(
        &self,
        target: &Target,
        id: &str,
    ) -> worker_sessions::Result<Value> {
        let (_, members) = approved(target).map_err(|_| denied())?;
        if self.token.is_empty()
            || self.digest != target.digest()
            || self.scores.len() != members.len()
        {
            return Err(denied());
        }
        let scores = members
            .iter()
            .zip(self.scores.iter())
            .map(|(member, score)| json!({"alias":member.alias,"score":score}))
            .collect::<Vec<_>>();
        Ok(json!({"action":target.scope().action(),"operationId":id,"scores":scores}))
    }
}

pub(super) async fn check(channel: &mut Connection, review: &Review) -> Result<()> {
    let target = &review.remote()?.source.target;
    let (key, members) = approved(target)?;
    let outside = format!("taomni-deny-{}", uuid::Uuid::new_v4().simple());
    let child = format!("{key}:taomni-deny-{}", uuid::Uuid::new_v4().simple());
    for (allowed, command) in wire::rules(key, members, &outside, &child, &target.principal) {
        current(review)?;
        super::permissions::decision(channel, target, &command, allowed).await?;
    }
    current(review)
}

pub(super) async fn read(channel: &mut Connection, review: &Review) -> Result<Projection> {
    if !cfg!(target_os = "linux")
        || review.access.scope != Scope::RedisPublicScores
        || review.token.is_empty()
    {
        return Err(Revoked);
    }
    let target = &review.remote()?.source.target;
    let (key, members) = approved(target)?;
    let scores = wire::read(channel, key, members, || current(review)).await?;
    Ok(Projection::PublicScores(Batch {
        token: review.token.clone(),
        digest: target.digest(),
        scores,
    }))
}

#[cfg(all(test, target_os = "linux"))]
pub(in super::super) fn sample(token: &str, target: &Target, scores: &[i32]) -> Projection {
    Projection::PublicScores(Batch {
        token: token.into(),
        digest: target.digest(),
        scores: Zeroizing::new(scores.to_vec()),
    })
}

#[cfg(test)]
#[path = "score_contract_tests.rs"]
mod tests;
