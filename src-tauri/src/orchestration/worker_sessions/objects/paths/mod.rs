//! A separate public projection from one immutable version. The deployment
//! lists every allowed leaf. Workers cannot nominate a path or an object.
use super::{Expected, Pin, Provider, Scope, Target, fields};
use crate::orchestration::{
    executor::EphemeralSecretFilter,
    search_projection::{restricted, sensitive_name},
    worker_sessions::{self as sessions, OrchestrationService, Projection, Review, denied},
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use zeroize::Zeroizing;

#[cfg(target_os = "linux")]
mod read;
#[cfg(all(test, target_os = "linux"))]
pub(in crate::orchestration::worker_sessions) use read::sample;
#[cfg(target_os = "linux")]
pub(super) use read::{consume, current, verify_query};
#[cfg(all(test, target_os = "linux"))]
mod tests;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Leaf {
    name: String,
    segments: Vec<String>,
    kind: fields::Kind,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Set {
    pub(super) version_id: String,
    pub(super) etag: String,
    select: Vec<Leaf>,
}

pub(super) fn explicit<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Set>, D::Error> {
    Set::deserialize(d).map(Some)
}

// Keep version IDs opaque. Restrict accepted wire spellings instead of
// normalizing a caller's value or treating an unversioned object as current.
fn version(provider: Provider, id: &str, etag: &str) -> bool {
    let Some(tag) = etag.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return false;
    };
    if provider == Provider::Azure {
        let Some(hex) = tag.strip_prefix("0x") else {
            return false;
        };
        return (15..=16).contains(&hex.len())
            && hex
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase())
            && id.len() == 28
            && id.as_bytes()[19] == b'.'
            && id.ends_with('Z')
            && id.as_bytes()[20..27].iter().all(u8::is_ascii_digit)
            && chrono::NaiveDateTime::parse_from_str(id, "%Y-%m-%dT%H:%M:%S%.fZ").is_ok_and(
                |at| {
                    at.format("%Y-%m-%dT%H:%M:%S.").to_string().as_bytes() == &id.as_bytes()[..20]
                        && &id.as_bytes()[17..19] < b"60".as_slice()
                },
            );
    }
    if tag.len() != 32
        || !tag
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return false;
    }
    if provider == Provider::Minio {
        return uuid::Uuid::parse_str(id).is_ok_and(|v| {
            v.to_string() == id
                && v.get_version_num() == 4
                && v.get_variant() == uuid::Variant::RFC4122
        });
    }
    (8..=256).contains(&id.len())
        && id.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'+' | b'/' | b'=')
        })
}

pub(super) fn valid(pin: &Pin) -> bool {
    let (Some(selection), Some(proof), Some(key)) = (&pin.paths, &pin.verify, &pin.key) else {
        return false;
    };
    let leaves = &selection.select;
    pin.list.is_none()
        && pin.fields.is_none()
        && (1..=fields::MAX_BYTES).contains(&proof.bytes)
        && super::digest(&proof.sha256)
        && proof.sha256.bytes().any(|x| x != b'0')
        && version(pin.provider, &selection.version_id, &selection.etag)
        && key.ends_with(".json")
        && !sensitive_name(key)
        && !restricted(key, &EphemeralSecretFilter::new(0, Vec::new()))
        && (1..=16).contains(&leaves.len())
        && leaves.windows(2).all(|w| w[0].name < w[1].name)
        && leaves.iter().enumerate().all(|(i, leaf)| {
            fields::allowed(&leaf.name)
                && (2..=4).contains(&leaf.segments.len())
                && leaf.segments.iter().all(|s| fields::allowed(s))
                && leaves[..i].iter().all(|previous| {
                    !leaf.segments.starts_with(&previous.segments)
                        && !previous.segments.starts_with(&leaf.segments)
                })
        })
}

// In addition to the common session and credential exclusivity check, do
// not offer the same AWS access key on a second registered bucket host, or
// another storage operation on the same account at an alternate port.
pub(in crate::orchestration::worker_sessions) fn overlaps(one: &Target, other: &Target) -> bool {
    one.scope() == Scope::ObjectPaths
        && other.engine.storage()
        && one.principal.eq_ignore_ascii_case(&other.principal)
        && (one.host.eq_ignore_ascii_case(&other.host)
            || one
                .object
                .as_ref()
                .is_some_and(|p| p.provider == Provider::Aws)
            || other
                .object
                .as_ref()
                .is_some_and(|p| p.provider == Provider::Aws))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::worker_sessions) struct Consent {
    confirmed: bool,
    public_scalars_only: bool,
    fixed_version: bool,
    paths_owner: String,
    target_ref: String,
    verify: Expected,
    paths: Set,
    approved_names: Vec<String>,
}

pub(in crate::orchestration::worker_sessions) fn consent<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Consent>, D::Error> {
    Consent::deserialize(d).map(Some)
}

pub(in crate::orchestration::worker_sessions) fn confirm(
    owner: &OrchestrationService,
    review: &Review,
    consent: Option<&Consent>,
) -> sessions::Result<Option<String>> {
    if review.access.scope != Scope::ObjectPaths {
        return if consent.is_none() {
            Ok(None)
        } else {
            Err(denied())
        };
    }
    let c = consent.ok_or_else(denied)?;
    let remote = review.remote().map_err(|_| denied())?;
    let t = &remote.source.target;
    let pin = t
        .object
        .as_ref()
        .filter(|p| p.valid(t))
        .ok_or_else(denied)?;
    let reference = t.digest();
    if !c.confirmed
        || !c.public_scalars_only
        || !c.fixed_version
        || t.scope() != Scope::ObjectPaths
        || c.target_ref != reference
        || pin.verify.as_ref() != Some(&c.verify)
        || pin.paths.as_ref() != Some(&c.paths)
        || !c
            .paths
            .select
            .iter()
            .map(|p| &p.name)
            .eq(c.approved_names.iter())
    {
        return Err(denied());
    }
    remote.selection_grant.as_ref().ok_or_else(denied)?.accept(
        owner,
        Scope::ObjectPaths,
        &c.paths_owner,
    )?;
    Ok(Some(reference))
}

// Only opaque binding information and bounded scalars survive a successful
// parse. Reconstruct the exact approved public aliases at delivery.
pub(in crate::orchestration::worker_sessions) struct Values {
    ticket: Zeroizing<String>,
    operation: String,
    target: String,
    data: Zeroizing<Vec<i64>>,
}
impl Values {
    pub(in crate::orchestration::worker_sessions) fn response(
        &self,
        target: &Target,
        operation: &str,
    ) -> sessions::Result<Value> {
        let set = target
            .object
            .as_ref()
            .filter(|p| p.valid(target))
            .and_then(|p| p.paths.as_ref())
            .ok_or_else(denied)?;
        if self.target != target.digest()
            || self.operation != operation
            || self.ticket.is_empty()
            || self.data.len() != set.select.len()
        {
            return Err(denied());
        }
        let mut fields = Vec::with_capacity(set.select.len());
        for (spec, &value) in set.select.iter().zip(self.data.iter()) {
            let scalar = match spec.kind {
                fields::Kind::Boolean if matches!(value, 0 | 1) => Value::Bool(value == 1),
                fields::Kind::Integer if value.unsigned_abs() <= fields::MAX_SAFE as u64 => {
                    json!(value)
                }
                _ => return Err(denied()),
            };
            fields.push(json!({"name":spec.name,"value":scalar}));
        }
        Ok(json!({"operationId":operation,"action":sessions::OBJECT_PATHS,"fields":fields}))
    }
}

pub(in crate::orchestration::worker_sessions) fn bound(
    review: &Review,
    result: &Projection,
) -> bool {
    match result {
        Projection::ObjectPaths(v) => {
            review.access.scope == Scope::ObjectPaths
                && review.token == v.ticket.as_str()
                && review.remote().is_ok_and(|remote| {
                    remote.source.target.digest() == v.target
                        && remote
                            .selection_grant
                            .as_ref()
                            .is_some_and(|grant| grant.belongs_to(Scope::ObjectPaths, &v.operation))
                })
        }
        _ => review.access.scope != Scope::ObjectPaths,
    }
}
