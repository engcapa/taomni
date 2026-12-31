//! A fixed, explicitly public set. No member enumeration, arbitrary
//! lookup, cardinality, raw strings, connection data or error text leaves
//! the original TLS connection. Redis ACLs restrict the key, not items.
use super::{Connection, Result, Review, Target, current, permissions::decision};
use crate::orchestration::worker_sessions::{
    self,
    Failure::*,
    Projection, Scope,
    catalog::{RedisPin, RedisProjection},
    denied,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use zeroize::Zeroizing;

#[path = "set_consent.rs"]
pub(in super::super) mod authorization;
#[path = "set_wire.rs"]
mod protocol;

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in super::super) struct SetSpec {
    all_members_public: bool,
    members: Vec<String>,
}

pub(in super::super) fn public_set<'de, D: Deserializer<'de>>(
    de: D,
) -> std::result::Result<Option<SetSpec>, D::Error> {
    SetSpec::deserialize(de).map(Some)
}

pub(super) fn label(name: &str) -> bool {
    super::hash_flags::label(name)
        && !name.split('_').any(|s| {
            matches!(
                s,
                "admin"
                    | "administrator"
                    | "role"
                    | "roles"
                    | "personal"
                    | "tenant"
                    | "member"
                    | "people"
                    | "customer"
                    | "group"
                    | "prod"
                    | "production"
                    | "profile"
            )
        })
}

fn selection(key: &str, members: &[String]) -> bool {
    key.strip_prefix("public_set:").is_some_and(label)
        && (1..=8).contains(&members.len())
        && members.iter().all(|name| label(name))
        && members.iter().collect::<BTreeSet<_>>().len() == members.len()
}

pub(in super::super) fn set_scope(pin: &RedisPin) -> bool {
    if pin.projection != RedisProjection::SetMembers {
        return pin.public_set.is_none();
    }
    let [key] = pin.keys.as_slice() else {
        return false;
    };
    pin.public_hash.is_none()
        && pin.run_id.bytes().any(|v| v != b'0')
        && pin
            .root_sha256
            .as_ref()
            .is_some_and(|v| v.bytes().any(|b| b != b'0'))
        && pin
            .public_set
            .as_ref()
            .is_some_and(|spec| spec.all_members_public && selection(key, &spec.members))
}

pub(in super::super) fn dedicated_set(target: &Target) -> bool {
    !matches!(
        target.principal.as_str(),
        "default" | "root" | "admin" | "administrator" | "superuser"
    ) && target
        .redis
        .as_ref()
        .and_then(|r| r.public_set.as_ref())
        .is_some_and(|spec| !spec.members.contains(&target.principal))
}

fn members(target: &Target) -> Result<(&str, &[String])> {
    let pin = target.redis.as_ref().ok_or(Failed)?;
    if target.scope() != Scope::RedisSetMembers || !set_scope(pin) || !dedicated_set(target) {
        return Err(Failed);
    }
    Ok((
        &pin.keys[0],
        &pin.public_set.as_ref().ok_or(Failed)?.members,
    ))
}

pub(in super::super) struct SetMembers {
    review: String,
    target: String,
    values: Zeroizing<Vec<u8>>,
}

impl SetMembers {
    pub(in super::super) fn belongs_to(&self, review: &Review) -> bool {
        !self.review.is_empty()
            && self.review == review.token
            && review.access.scope == Scope::RedisSetMembers
            && self.target == review.resource.digest()
    }

    pub(in super::super) fn response(
        &self,
        target: &Target,
        id: &str,
    ) -> worker_sessions::Result<Value> {
        let (key, approved) = members(target).map_err(|_| denied())?;
        if self.review.is_empty()
            || self.target != target.digest()
            || self.values.len() != approved.len()
            || self.values.iter().any(|v| *v > 1)
        {
            return Err(denied());
        }
        let checks = approved
            .iter()
            .zip(self.values.iter())
            .map(|(name, &value)| {
                json!({
                    "member":name,"present":value==1
                })
            })
            .collect::<Vec<_>>();
        Ok(json!({"operationId":id,"action":target.scope().action(),"key":key,"members":checks}))
    }
}

// This list is sent only to ACL DRYRUN. It never runs a command from the
// negative list, nor does it fetch user or server ACL material. Check one
// membership argument per probe even for the largest approved batch.
fn rules<'a>(
    key: &'a str,
    approved: &'a [String],
    outside: &'a str,
    child: &'a str,
) -> Vec<(bool, Vec<&'a str>)> {
    let mut rules = vec![
        (true, vec!["WATCH", key]),
        (true, vec!["TYPE", key]),
        (true, vec!["MULTI"]),
        (true, vec!["EXEC"]),
    ];
    for name in approved {
        rules.push((true, vec!["SMISMEMBER", key, name]));
    }
    let sample = approved[0].as_str();
    for other in [outside, child] {
        for cmd in [
            vec!["WATCH", other],
            vec!["TYPE", other],
            vec!["SMISMEMBER", other, sample],
            vec!["GETRANGE", other, "0", "5"],
            vec!["EXISTS", other],
        ] {
            rules.push((false, cmd));
        }
    }
    for cmd in [
        vec!["SMEMBERS", key],
        vec!["SSCAN", key, "0"],
        vec!["SISMEMBER", key, sample],
        vec!["SRANDMEMBER", key],
        vec!["SCARD", key],
        vec!["SUNION", key],
        vec!["SDIFF", key],
        vec!["SINTER", key],
        vec!["SADD", key, sample],
        vec!["SREM", key, sample],
        vec!["SPOP", key],
        vec!["SMOVE", key, child, sample],
        vec!["ZADD", key, "1", sample],
        vec!["SORT", key],
        vec!["SORT_RO", key],
        vec!["DUMP", key],
        vec!["SET", key, "denied"],
        vec!["GET", key],
        vec!["GETRANGE", key, "0", "5"],
        vec!["EXISTS", key],
        vec!["DEL", key],
        vec!["UNLINK", key],
        vec!["MGET", key],
        vec!["HGET", key, sample],
        vec!["HGETALL", key],
        vec!["RENAME", key, child],
        vec!["EXPIRE", key, "1"],
        vec!["SELECT", "1"],
        vec!["KEYS", "*"],
        vec!["SCAN", "0"],
        vec!["FLUSHDB"],
        vec!["FLUSHALL"],
        vec!["EVAL", "return 0", "0"],
        vec!["FCALL", "taomni-denied", "0"],
        vec!["EVALSHA", "0000000000000000000000000000000000000000", "0"],
        vec!["ACL", "SETUSER", "taomni-denied", "off"],
    ] {
        rules.push((false, cmd));
    }
    rules
}

pub(super) async fn check(channel: &mut Connection, review: &Review) -> Result<()> {
    let target = &review.remote()?.source.target;
    let (key, approved) = members(target)?;
    let outside = format!("taomni-deny-{}", uuid::Uuid::new_v4().simple());
    let child = format!("{key}:taomni-deny-{}", uuid::Uuid::new_v4().simple());
    for (allow, command) in rules(key, approved, &outside, &child) {
        current(review)?;
        decision(channel, target, &command, allow).await?;
    }
    current(review)?;
    decision(
        channel,
        target,
        &["ACL", "GETUSER", &target.principal],
        false,
    )
    .await?;
    current(review)
}

pub(super) async fn read(channel: &mut Connection, review: &Review) -> Result<Projection> {
    if !cfg!(target_os = "linux")
        || review.access.scope != Scope::RedisSetMembers
        || review.token.is_empty()
    {
        return Err(Revoked);
    }
    let target = &review.remote()?.source.target;
    let (key, approved) = members(target)?;
    let values = protocol::read(channel, key, approved, || current(review)).await?;
    Ok(Projection::SetMembers(SetMembers {
        review: review.token.clone(),
        target: target.digest(),
        values,
    }))
}

#[cfg(all(test, target_os = "linux"))]
pub(in super::super) fn sample_set(review: &str, target: &Target, values: &[u8]) -> Projection {
    Projection::SetMembers(SetMembers {
        review: review.into(),
        target: target.digest(),
        values: Zeroizing::new(values.to_vec()),
    })
}

#[cfg(all(test, target_os = "linux"))]
pub(in super::super) async fn set_conflict(review: &Review, change: impl Fn()) -> Result<()> {
    let mut channel = super::connect(review).await?;
    super::permissions::check(&mut channel, review).await?;
    let target = &review.remote()?.source.target;
    let (key, approved) = members(target)?;
    let count = std::cell::Cell::new(0usize);
    let value = protocol::read(&mut channel, key, approved, || {
        current(review)?;
        count.set(count.get() + 1);
        if count.get() == 3 {
            change();
        }
        current(review)
    })
    .await;
    // After WATCH and TYPE the fixture changed this disposable key.
    // MULTI, one SMISMEMBER and EXEC must lead to an aborted transaction.
    assert_eq!(count.get(), 5);
    value.map(|_| ())
}

#[cfg(test)]
#[path = "set_contract_tests.rs"]
mod tests;
