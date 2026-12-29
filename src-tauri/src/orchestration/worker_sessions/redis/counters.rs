//! A complete set of reviewed, signed 64-bit decimal values. Reading the
//! extra byte makes a valid prefix of a longer value unrepresentable.
use super::{Connection, Result, Review, Scalar, Target, exchange};
use crate::orchestration::worker_sessions::{self, Failure::*, Projection, Scope, denied};
use serde_json::{Value, json};
use zeroize::Zeroizing;

pub(super) fn command(key: &str) -> [&str; 4] {
    ["GETRANGE", key, "0", "20"]
}

fn decimal(bytes: &[u8]) -> Result<i64> {
    if !(1..=20).contains(&bytes.len()) {
        return Err(Failed);
    }
    let signed = std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| text.parse::<i64>().ok())
        .ok_or(Failed)?;
    if signed.to_string().as_bytes() != bytes {
        return Err(Failed);
    }
    Ok(signed)
}

// Pair every value only with the original ordered key at that position.
// Keep the identity and review separate from the redacted audit receipt.
pub(in super::super) struct Counters {
    review: String,
    target: String,
    values: Zeroizing<Vec<i64>>,
}

impl Counters {
    fn start(review: &str, target: &Target) -> Result<Self> {
        if review.is_empty() || target.scope() != Scope::RedisCounters {
            return Err(Failed);
        }
        let count = target.redis.as_ref().ok_or(Failed)?.keys.len();
        if !(1..=16).contains(&count) {
            return Err(Failed);
        }
        Ok(Self {
            review: review.to_owned(),
            target: target.digest(),
            values: Zeroizing::new(Vec::with_capacity(count)),
        })
    }

    pub(in super::super) fn belongs_to(&self, review: &Review) -> bool {
        self.review == review.token && review.access.scope == Scope::RedisCounters
    }

    pub(in super::super) fn response(
        &self,
        t: &Target,
        id: &str,
    ) -> worker_sessions::Result<Value> {
        let pin = t.redis.as_ref().ok_or_else(denied)?;
        if t.scope() != Scope::RedisCounters
            || self.target != t.digest()
            || self.values.len() != pin.keys.len()
        {
            return Err(denied());
        }
        let rows = pin
            .keys
            .iter()
            .zip(self.values.iter())
            .map(|(key, value)| json!({"key":key,"value":value.to_string()}))
            .collect::<Vec<_>>();
        Ok(json!({"operationId":id, "action":t.scope().action(),"counters":rows}))
    }
}

pub(super) async fn read(socket: &mut Connection, review: &Review) -> Result<Projection> {
    let target = &review.remote()?.source.target;
    let mut group = Counters::start(&review.token, target)?;
    for key in &target.redis.as_ref().ok_or(Failed)?.keys {
        review.check().map_err(|_| Revoked)?;
        let Scalar::Bulk(raw) = exchange(socket, &command(key), 21).await? else {
            return Err(Failed);
        };
        group.values.push(decimal(&raw)?);
    }
    review.check().map_err(|_| Revoked)?;
    Ok(Projection::Counters(group))
}

#[cfg(all(test, target_os = "linux"))]
pub(in super::super) fn sample(token: &str, target: &Target, values: &[i64]) -> Projection {
    let mut group = Counters::start(token, target).unwrap();
    group.values.extend_from_slice(values);
    Projection::Counters(group)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r506_counter_reads_one_guard_byte_and_never_coerces_invalid_or_truncated_data() {
        assert_eq!(command("q:daily"), ["GETRANGE", "q:daily", "0", "20"]);
        for n in [i64::MIN, -1, 0, 1, 9007199254740993, i64::MAX] {
            assert_eq!(decimal(n.to_string().as_bytes()).unwrap(), n);
        }
        for bad in [
            b"".as_slice(),
            b"false",
            b" 1",
            b"-0",
            b"+1",
            b"1.0",
            b"01",
            b"10\n",
            b"1\0",
            b"1e2",
            b"\xff",
            b"9223372036854775808",
            b"-9223372036854775809",
            b"-9223372036854775808x",
            b"92233720368547758070",
        ] {
            assert!(decimal(bad).is_err());
        }
    }
}
