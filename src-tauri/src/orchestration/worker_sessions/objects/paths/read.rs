use super::{
    Leaf, Projection, Provider, Review, Scope, Set, Target, Values, Zeroizing, fields,
    sessions::Failure::{self, Failed, Revoked},
};
use crate::orchestration::worker_sessions::objects::transport::{check_headers, one};
use axum::body::Body;
use hyper::{HeaderMap, StatusCode};
use serde::de::{DeserializeSeed, Error as _, MapAccess, Visitor};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fmt};

// Recheck the original live approval and its receipt at each network
// boundary. Ordinary size, list, digest and flat reads keep their contract.
pub(in crate::orchestration::worker_sessions::objects) fn current(
    review: &Review,
) -> Result<Option<String>, Failure> {
    review.check().map_err(|_| Revoked)?;
    if review.access.scope != Scope::ObjectPaths {
        return Ok(None);
    }
    let owner = review.owner.upgrade().ok_or(Revoked)?;
    let op = owner
        .worker_sessions
        .find(&review.access.dispatch)
        .map_err(|_| Revoked)?
        .ok_or(Revoked)?;
    if !std::ptr::eq(review, op.approval.as_ref()) || op.stop.is_cancelled() {
        return Err(Revoked);
    }
    let store = owner.store_guard().map_err(|_| Revoked)?;
    op.verify_bound_receipt(&store, false)
        .map_err(|_| Revoked)?;
    Ok(Some(op.id.clone()))
}

// The SDK signs the version and conditional read together. Never append
// a version after signing or hand a signed URL to a renderer or Worker.
pub(in crate::orchestration::worker_sessions::objects) fn verify_query(
    signed: &url::Url,
    set: &Set,
    expected_owner: bool,
) -> Result<(), Failure> {
    let headers = if expected_owner {
        "host;if-match;x-amz-expected-bucket-owner"
    } else {
        "host;if-match"
    };
    let mut names = BTreeSet::new();
    for (key, value) in signed.query_pairs() {
        let ok = match key.as_ref() {
            "versionId" => value == set.version_id,
            "X-Amz-SignedHeaders" => value == headers,
            "X-Amz-Algorithm" => value == "AWS4-HMAC-SHA256",
            "X-Amz-Expires" => value == "30",
            "X-Amz-Credential" | "X-Amz-Date" | "X-Amz-Signature" => !value.is_empty(),
            _ => false,
        };
        if !ok || !names.insert(key) {
            return Err(Revoked);
        }
    }
    if names.len() != 7 {
        return Err(Revoked);
    }
    Ok(())
}

fn version_headers(provider: Provider, set: &Set, headers: &HeaderMap) -> Result<(), Failure> {
    let (required, other) = if provider == Provider::Azure {
        ("x-ms-version-id", "x-amz-version-id")
    } else {
        ("x-amz-version-id", "x-ms-version-id")
    };
    if one(headers, required)? != set.version_id
        || one(headers, "etag")? != set.etag
        || [
            other,
            "x-amz-website-redirect-location",
            "x-amz-mp-parts-count",
            "x-ms-copy-status",
        ]
        .iter()
        .any(|key| headers.contains_key(*key))
    {
        return Err(Failed);
    }
    Ok(())
}

// Each bit represents one complete, previously acknowledged leaf. At a
// branch all children must partition that set exactly once. Unselected keys
// (even in a sibling), duplicate keys, escaped spellings and arrays fail.
struct Branch<'a> {
    leaves: &'a [Leaf],
    depth: usize,
    required: u16,
    output: &'a mut [i64],
}

impl<'de> DeserializeSeed<'de> for Branch<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, reader: D) -> Result<(), D::Error> {
        reader.deserialize_map(self)
    }
}
impl<'de> Visitor<'de> for Branch<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an approved status object")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut seen = 0u16;
        while let Some(key) = map.next_key::<&'de str>()? {
            let mut group = 0u16;
            let mut leaf = None;
            for (index, field) in self.leaves.iter().enumerate() {
                let bit = 1u16 << index;
                if self.required & bit == 0
                    || field.segments.get(self.depth).map(String::as_str) != Some(key)
                {
                    continue;
                }
                group |= bit;
                if field.segments.len() == self.depth + 1 {
                    leaf = Some(index);
                }
            }
            if group == 0 || seen & group != 0 {
                return Err(M::Error::custom("unexpected member"));
            }
            seen |= group;
            if let Some(index) = leaf {
                if !group.is_power_of_two() {
                    return Err(M::Error::custom("ambiguous selection"));
                }
                let raw = map.next_value::<&'de RawValue>()?.get();
                self.output[index] = fields::parse(self.leaves[index].kind, raw)
                    .ok_or_else(|| M::Error::custom("invalid scalar"))?;
            } else {
                if self.depth >= 3 {
                    return Err(M::Error::custom("invalid nesting"));
                }
                map.next_value_seed(Branch {
                    leaves: self.leaves,
                    depth: self.depth + 1,
                    required: group,
                    output: &mut *self.output,
                })?;
            }
        }
        if seen != self.required {
            return Err(M::Error::custom("missing member"));
        }
        Ok(())
    }
}

fn extract(t: &Target, token: &str, operation: &str, raw: &[u8]) -> Result<Projection, Failure> {
    let pin = t.object.as_ref().filter(|p| p.valid(t)).ok_or(Revoked)?;
    let set = pin.paths.as_ref().ok_or(Revoked)?;
    let proof = pin.verify.as_ref().ok_or(Revoked)?;
    if token.is_empty() || operation.is_empty() || t.scope() != Scope::ObjectPaths {
        return Err(Revoked);
    }
    if raw.len() as u64 != proof.bytes || hex::encode(Sha256::digest(raw)) != proof.sha256 {
        return Err(Failed);
    }
    // The wire schema permits only unescaped ASCII names and fixed scalar
    // tokens. Bound even rejected nested values before invoking RawValue.
    let mut depth = 0usize;
    for byte in raw {
        match byte {
            b'[' | b']' | b'\\' => return Err(Failed),
            b'{' if depth < 4 => depth += 1,
            b'}' if depth > 0 => depth -= 1,
            b'{' | b'}' => return Err(Failed),
            _ => (),
        }
    }
    let count = set.select.len();
    let mut data = Zeroizing::new(vec![0i64; count]);
    let mut reader = serde_json::Deserializer::from_slice(raw);
    Branch {
        leaves: &set.select,
        required: u16::MAX >> (16 - count),
        depth: 0,
        output: &mut data,
    }
    .deserialize(&mut reader)
    .map_err(|_| Failed)?;
    reader.end().map_err(|_| Failed)?;
    Ok(Projection::ObjectPaths(Values {
        ticket: Zeroizing::new(token.to_owned()),
        operation: operation.to_owned(),
        target: t.digest(),
        data,
    }))
}

pub(in crate::orchestration::worker_sessions::objects) async fn consume(
    t: &Target,
    token: &str,
    operation: &str,
    status: StatusCode,
    headers: &HeaderMap,
    body: Body,
) -> Result<Projection, Failure> {
    let pin = t.object.as_ref().filter(|p| p.valid(t)).ok_or(Revoked)?;
    check_headers(pin, status, headers)?;
    version_headers(pin.provider, pin.paths.as_ref().ok_or(Revoked)?, headers)?;
    let bytes = fields::verified_bytes(pin, token, status, headers, body).await?;
    extract(t, token, operation, &bytes)
}

#[cfg(test)]
pub(in crate::orchestration::worker_sessions) fn sample(
    target: &Target,
    token: &str,
    operation: &str,
    bytes: &[u8],
) -> Result<Projection, Failure> {
    extract(target, token, operation, bytes)
}
