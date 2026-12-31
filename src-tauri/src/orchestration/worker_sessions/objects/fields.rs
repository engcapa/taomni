//! Only named integers and booleans from one reviewed JSON digest.
//! Keep the original bytes inside the reader. Never put object members
//! (even a rejected field) or the remote error text into historical data.
use super::{Pin, Target};
use crate::orchestration::{
    executor::EphemeralSecretFilter,
    search_projection::{restricted, sensitive_name},
    worker_sessions::{self, Review, Scope, denied},
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use zeroize::Zeroizing;

#[cfg(target_os = "linux")]
mod read;
#[cfg(all(test, target_os = "linux"))]
pub(in crate::orchestration::worker_sessions) use read::sample;
#[cfg(target_os = "linux")]
pub(super) use read::{consume, parse, verified_bytes};
#[cfg(all(test, target_os = "linux"))]
mod tests;

pub(super) const MAX_BYTES: u64 = 16 * 1024;
pub(super) const MAX_SAFE: i64 = 9_007_199_254_740_991;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Kind {
    Integer,
    Boolean,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Column {
    name: String,
    kind: Kind,
}

// A malformed projection must never degrade to a different operation.
pub(super) fn explicit<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<Column>>, D::Error> {
    Vec::<Column>::deserialize(d).map(Some)
}

pub(super) fn allowed(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name.as_bytes()[0].is_ascii_lowercase()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !name.ends_with('_')
        && !name.contains("__")
        && ![
            "secret",
            "token",
            "password",
            "passwd",
            "passcode",
            "credential",
            "cookie",
            "auth",
            "private",
            "otp",
            "session",
            "apikey",
            "api_key",
            "signature",
            "seed",
            "recovery",
            "constructor",
            "prototype",
        ]
        .iter()
        .any(|value| name.contains(value))
        && !name.split('_').any(|piece| {
            matches!(
                piece,
                "pin" | "key" | "code" | "pw" | "pwd" | "sms" | "mfa" | "jwt"
            )
        })
}

pub(super) fn valid(pin: &Pin) -> bool {
    let (Some(cols), Some(expected), Some(key)) = (&pin.fields, &pin.verify, &pin.key) else {
        return false;
    };
    pin.paths.is_none()
        && pin.list.is_none()
        && (1..=MAX_BYTES).contains(&expected.bytes)
        && super::digest(&expected.sha256)
        && key.ends_with(".json")
        && !sensitive_name(key)
        && !restricted(key, &EphemeralSecretFilter::new(0, Vec::new()))
        && (1..=16).contains(&cols.len())
        && cols.iter().all(|col| allowed(&col.name))
        && cols.windows(2).all(|pair| pair[0].name < pair[1].name)
}

// The only values retained until collection are fixed-width scalars in
// catalogue order. Reconstruct their labels only from the approved target.
pub(in crate::orchestration::worker_sessions) struct Fields {
    review: String,
    target: String,
    values: Zeroizing<Vec<i64>>,
}

impl Fields {
    pub(in crate::orchestration::worker_sessions) fn belongs_to(&self, review: &Review) -> bool {
        self.review == review.token && review.access.scope == Scope::ObjectFields
    }

    pub(in crate::orchestration::worker_sessions) fn response(
        &self,
        t: &Target,
        id: &str,
    ) -> worker_sessions::Result<Value> {
        let pin = t
            .object
            .as_ref()
            .filter(|pin| pin.valid(t))
            .ok_or_else(denied)?;
        let cols = pin.fields.as_ref().ok_or_else(denied)?;
        if t.scope() != Scope::ObjectFields
            || self.target != t.digest()
            || self.review.is_empty()
            || self.values.len() != cols.len()
        {
            return Err(denied());
        }
        let mut rows = Vec::with_capacity(cols.len());
        for (col, &val) in cols.iter().zip(self.values.iter()) {
            let v = match col.kind {
                Kind::Boolean if matches!(val, 0 | 1) => Value::Bool(val == 1),
                Kind::Integer if (-MAX_SAFE..=MAX_SAFE).contains(&val) => json!(val),
                _ => return Err(denied()),
            };
            rows.push(json!({"name":col.name,"value":v}));
        }
        Ok(json!({"operationId":id,"action":worker_sessions::OBJECT_FIELDS,"fields":rows}))
    }
}
