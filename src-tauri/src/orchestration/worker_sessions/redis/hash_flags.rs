//! One catalog-owned hash of non-sensitive, public feature flags. Redis ACLs
//! protect the key. The broker additionally fixes each allowed field and its
//! order. Only bounded boolean values leave the supervised connection.
use super::{Connection, Result, Review, Target, permissions::decision};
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

#[path = "hash_consent.rs"]
pub(in super::super) mod authorization;
#[path = "hash_wire.rs"]
mod protocol;
#[path = "hash_receipt.rs"]
mod receipt;
pub(super) use receipt::current;

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in super::super) struct HashSpec {
    all_fields_public: bool,
    fields: Vec<String>,
}

// Explicit null is not the absence of a new scope. Existing projections
// must not carry any part of this separate approval.
pub(in super::super) fn public_hash<'de, D: Deserializer<'de>>(
    input: D,
) -> std::result::Result<Option<HashSpec>, D::Error> {
    HashSpec::deserialize(input).map(Some)
}

fn label(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name.split('_').count() <= 4
        && name.split('_').all(|part| {
            !part.is_empty()
                && part.bytes().all(|b| b.is_ascii_lowercase())
                && !matches!(
                    part,
                    "id" | "key"
                        | "otp"
                        | "pin"
                        | "card"
                        | "user"
                        | "auth"
                        | "mfa"
                        | "mail"
                        | "pat"
                        | "ghp"
                )
        })
        && ![
            "password",
            "secret",
            "token",
            "credential",
            "account",
            "private",
            "address",
            "session",
            "payment",
            "customer",
            "email",
            "phone",
            "login",
            "bearer",
            "github",
        ]
        .iter()
        .any(|s| name.contains(*s))
}

fn selection(key: &str, fields: &[String]) -> bool {
    key.strip_prefix("public_flags:").is_some_and(label)
        && (1..=8).contains(&fields.len())
        && fields.iter().all(|name| label(name))
        && fields.iter().collect::<BTreeSet<_>>().len() == fields.len()
}

pub(in super::super) fn hash_scope(pin: &RedisPin) -> bool {
    if pin.projection != RedisProjection::HashFlags {
        return pin.public_hash.is_none();
    }
    let [key] = pin.keys.as_slice() else {
        return false;
    };
    pin.run_id.bytes().any(|b| b != b'0')
        && pin
            .root_sha256
            .as_ref()
            .is_some_and(|v| v.bytes().any(|b| b != b'0'))
        && pin
            .public_hash
            .as_ref()
            .is_some_and(|scope| scope.all_fields_public && selection(key, &scope.fields))
}

pub(in super::super) fn dedicated(target: &Target) -> bool {
    !matches!(
        target.principal.as_str(),
        "default" | "root" | "admin" | "administrator" | "superuser"
    ) && target
        .redis
        .as_ref()
        .and_then(|r| r.public_hash.as_ref())
        .is_some_and(|h| !h.fields.contains(&target.principal))
}

fn fields(target: &Target) -> Result<(&str, &[String])> {
    let pin = target.redis.as_ref().ok_or(Failed)?;
    if target.scope() != Scope::RedisHashFlags || !hash_scope(pin) || !dedicated(target) {
        return Err(Failed);
    }
    Ok((
        &pin.keys[0],
        &pin.public_hash.as_ref().ok_or(Failed)?.fields,
    ))
}

pub(in super::super) struct HashFlags {
    review: String,
    target: String,
    values: Zeroizing<Vec<u8>>,
}

impl HashFlags {
    pub(in super::super) fn belongs_to(&self, review: &Review) -> bool {
        !self.review.is_empty()
            && review.token == self.review
            && review.access.scope == Scope::RedisHashFlags
            && review.resource.digest() == self.target
    }

    pub(in super::super) fn response(
        &self,
        target: &Target,
        id: &str,
    ) -> worker_sessions::Result<Value> {
        let (key, approved) = fields(target).map_err(|_| denied())?;
        if self.review.is_empty()
            || self.target != target.digest()
            || self.values.len() != approved.len()
            || self.values.iter().any(|&v| v > 1)
        {
            return Err(denied());
        }
        let flags = approved
            .iter()
            .zip(self.values.iter())
            .map(|(field, &value)| json!({"field":field,"value":value==1}))
            .collect::<Vec<_>>();
        Ok(json!({"operationId":id,"action":target.scope().action(),"key":key,"flags":flags}))
    }
}

// ACL DRYRUN is the only transport for forbidden probes. An exact server
// role remains a deployment prerequisite. It cannot restrict HGET by field.
fn rules<'a>(
    key: &'a str,
    fields: &'a [String],
    outside: &'a str,
    child: &'a str,
) -> Vec<(bool, Vec<&'a str>)> {
    let mut checks = vec![(true, vec!["MULTI"]), (true, vec!["EXEC"])];
    for field in fields {
        checks.push((true, vec!["HSTRLEN", key, field]));
        checks.push((true, vec!["HGET", key, field]));
    }
    let first = fields[0].as_str();
    for other in [outside, child] {
        checks.push((false, vec!["HGET", other, first]));
        checks.push((false, vec!["HSTRLEN", other, first]));
        checks.push((false, vec!["WATCH", other]));
    }
    for rule in [
        vec!["HGETALL", key],
        vec!["HVALS", key],
        vec!["HKEYS", key],
        vec!["HSCAN", key, "0"],
        vec!["HMGET", key, first],
        vec!["HRANDFIELD", key],
        vec!["HLEN", key],
        vec!["HEXISTS", key, first],
        vec!["GETRANGE", key, "0", "5"],
        vec!["EXISTS", key],
        vec!["MGET", key],
        vec!["HSET", key, first, "false"],
        vec!["HDEL", key, first],
        vec!["HINCRBY", key, first, "1"],
        vec!["HSETNX", key, first, "true"],
        vec!["HINCRBYFLOAT", key, first, "1"],
        vec!["RENAME", key, child],
        vec!["EXPIRE", key, "1"],
        vec!["ACL", "SETUSER", "taomni-denied", "off"],
        vec!["FLUSHALL"],
        vec!["FCALL", "taomni-denied", "0"],
        vec!["EVALSHA", "0000000000000000000000000000000000000000", "0"],
    ] {
        checks.push((false, rule));
    }
    checks
}

pub(super) async fn check(channel: &mut Connection, review: &Review) -> Result<()> {
    let target = &review.remote()?.source.target;
    let (key, fields) = fields(target)?;
    let outside = format!("taomni-deny-{}", uuid::Uuid::new_v4().simple());
    let child = format!("{key}:taomni-deny-{}", uuid::Uuid::new_v4().simple());
    for (allowed, command) in rules(key, fields, &outside, &child) {
        current(review)?;
        decision(channel, target, &command, allowed).await?;
    }
    Ok(())
}

pub(super) async fn read(channel: &mut Connection, review: &Review) -> Result<Projection> {
    if !cfg!(target_os = "linux")
        || review.access.scope != Scope::RedisHashFlags
        || review.token.is_empty()
    {
        return Err(Revoked);
    }
    let target = &review.remote()?.source.target;
    let (key, fields) = fields(target)?;
    let values = protocol::read(channel, key, fields, || current(review)).await?;
    Ok(Projection::HashFlags(HashFlags {
        review: review.token.clone(),
        target: target.digest(),
        values,
    }))
}

#[cfg(all(test, target_os = "linux"))]
pub(in super::super) fn sample_hash(review: &str, target: &Target, values: &[u8]) -> Projection {
    Projection::HashFlags(HashFlags {
        review: review.to_string(),
        target: target.digest(),
        values: Zeroizing::new(values.to_vec()),
    })
}

#[cfg(test)]
#[path = "hash_contract_tests.rs"]
mod tests;

// Exercise the same production preflight and transaction under an external
// conflicting write. No test hook, socket or mutating API ships in read().
#[cfg(all(test, target_os = "linux"))]
pub(in super::super) async fn conflict(review: &Review, change: impl Fn()) -> Result<()> {
    let mut channel = super::connect(review).await?;
    super::permissions::check(&mut channel, review).await?;
    let target = &review.remote()?.source.target;
    let (key, fields) = fields(target)?;
    let count = std::cell::Cell::new(0usize);
    let answer = protocol::read(&mut channel, key, fields, || {
        current(review)?;
        count.set(count.get() + 1);
        if count.get() == 2 + fields.len() {
            change();
        }
        current(review)
    })
    .await;
    // WATCH, each length, MULTI, each HGET and EXEC all occurred. An
    // aborted transaction cannot proceed to any item in the response.
    assert_eq!(count.get(), 3 + 2 * fields.len());
    answer.map(|_| ())
}
