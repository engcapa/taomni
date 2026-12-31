use super::{Column, Fields, Kind, MAX_SAFE, Scope, Target, Zeroizing, worker_sessions};
use crate::orchestration::worker_sessions::{
    Failure::{self, Failed, Revoked},
    Projection,
    objects::transport::{check_headers, one},
};
use axum::body::Body;
use hyper::{HeaderMap, StatusCode, body::Body as _};
use serde::de::{Deserializer as _, Error as _, MapAccess, Visitor};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};
use std::fmt;

struct Selection<'a>(&'a [Column]);

pub(in crate::orchestration::worker_sessions::objects) fn parse(
    kind: Kind,
    raw: &str,
) -> Option<i64> {
    match (kind, raw) {
        (Kind::Boolean, "true") => Some(1),
        (Kind::Boolean, "false") => Some(0),
        (Kind::Integer, _) => {
            let n = raw.parse::<i64>().ok()?;
            ((-MAX_SAFE..=MAX_SAFE).contains(&n) && n.to_string() == raw).then_some(n)
        }
        _ => None,
    }
}

impl<'de> Visitor<'de> for Selection<'_> {
    type Value = Zeroizing<Vec<i64>>;
    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("one flat JSON object")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut keys = Vec::<Zeroizing<String>>::new();
        let mut values = Zeroizing::new(vec![0; self.0.len()]);
        let mut present = 0;
        while let Some(name) = map.next_key::<String>()? {
            let name = Zeroizing::new(name);
            if keys.len() >= 64
                || !(1..=64).contains(&name.len())
                || name.chars().any(char::is_control)
                || keys.iter().any(|old| **old == *name)
            {
                return Err(M::Error::custom("invalid member"));
            }
            // Borrow the wire token rather than converting numbers through
            // f64 or constructing a Value for a non-selected string.
            let raw = map.next_value::<&'de RawValue>()?.get();
            if raw.starts_with(['{', '[']) {
                return Err(M::Error::custom("nested member"));
            }
            if let Ok(i) = self
                .0
                .binary_search_by(|c| c.name.as_str().cmp(name.as_str()))
            {
                values[i] =
                    parse(self.0[i].kind, raw).ok_or_else(|| M::Error::custom("invalid value"))?;
                present += 1;
            }
            keys.push(name);
        }
        if present != self.0.len() {
            return Err(M::Error::custom("missing member"));
        }
        Ok(values)
    }
}

fn extract(target: &Target, token: &str, bytes: &[u8]) -> Result<Projection, Failure> {
    let pin = target
        .object
        .as_ref()
        .filter(|p| p.valid(target))
        .ok_or(Revoked)?;
    let fields = pin.fields.as_ref().ok_or(Revoked)?;
    let size = pin.verify.as_ref().ok_or(Revoked)?;
    if token.is_empty() || target.scope() != Scope::ObjectFields {
        return Err(Revoked);
    }
    if bytes.len() as u64 != size.bytes || hex::encode(Sha256::digest(bytes)) != size.sha256 {
        return Err(Failed);
    }
    let mut reader =
        serde_json::Deserializer::from_str(std::str::from_utf8(bytes).map_err(|_| Failed)?);
    let values = reader
        .deserialize_map(Selection(fields))
        .map_err(|_| Failed)?;
    reader.end().map_err(|_| Failed)?;
    Ok(Projection::ObjectFields(Fields {
        review: token.to_owned(),
        target: target.digest(),
        values,
    }))
}

pub(in crate::orchestration::worker_sessions::objects) async fn consume(
    target: &Target,
    token: &str,
    status: StatusCode,
    headers: &HeaderMap,
    body: Body,
) -> Result<Projection, Failure> {
    let pin = target
        .object
        .as_ref()
        .filter(|p| p.valid(target) && p.fields.is_some())
        .ok_or(Revoked)?;
    let bytes = verified_bytes(pin, token, status, headers, body).await?;
    extract(target, token, &bytes)
}

// Both projections use the same 16 KiB, unencoded and unfragmented object
// contract. No reader receives bytes until the declared length is exact.
pub(in crate::orchestration::worker_sessions::objects) async fn verified_bytes(
    pin: &super::Pin,
    token: &str,
    status: StatusCode,
    headers: &HeaderMap,
    body: Body,
) -> Result<Zeroizing<Vec<u8>>, Failure> {
    check_headers(pin, status, headers)?;
    let size = pin.verify.as_ref().ok_or(Revoked)?.bytes;
    if !(1..=super::MAX_BYTES).contains(&size) {
        return Err(Revoked);
    }
    let kind = one(headers, "content-type")?.to_ascii_lowercase();
    let mut media = kind.split(';').map(str::trim);
    if token.is_empty()
        || media.next() != Some("application/json")
        || !matches!(media.next(), None | Some("charset=utf-8"))
        || media.next().is_some()
        || headers.contains_key("transfer-encoding")
        || one(headers, "content-length")? != size.to_string()
    {
        return Err(Failed);
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(size as usize));
    tokio::pin!(body);
    while let Some(frame) = std::future::poll_fn(|cx| body.as_mut().poll_frame(cx)).await {
        let data = frame.map_err(|_| Failed)?.into_data().map_err(|_| Failed)?;
        if data.len() > size as usize - bytes.len() {
            return Err(Failed);
        }
        bytes.extend_from_slice(&data);
    }
    if bytes.len() != size as usize {
        return Err(Failed);
    }
    Ok(bytes)
}

#[cfg(test)]
pub(in crate::orchestration::worker_sessions) fn sample(
    target: &Target,
    token: &str,
    bytes: &[u8],
) -> worker_sessions::Projection {
    extract(target, token, bytes).unwrap()
}
