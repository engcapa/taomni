//! A release may pin one transfer of price authority. The local clock
//! selects a feed at publication. Historical reads use the immutable
//! window start and the current release's floors and revocations.
use super::{Authority, Manifest, OrchestrationError, invalid, validated_endpoint, verify};
use serde::Deserialize;

const MAX_SAFE: i64 = 9_007_199_254_740_991;

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Policy {
    Single(Authority),
    Transfer(Transfer),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Transfer {
    previous: Authority,
    next: Authority,
    switch_at_ms: i64,
    previous_last_sequence: i64,
    next_first_sequence: i64,
}

fn valid_pin(pin: &Authority) -> bool {
    let token = |s: &str| {
        (1..=128).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
    };
    let mut key = [0; 32];
    token(&pin.issuer)
        && !pin.issuer.contains(['.', ':'])
        && token(&pin.key_id)
        && (1..=MAX_SAFE).contains(&pin.minimum_sequence)
        && hex::decode_to_slice(&pin.public_key_hex, &mut key).is_ok()
        && key != [0; 32]
        && validated_endpoint(&pin.endpoint).is_ok_and(|url| {
            url.scheme() == "https" && url.query().is_none() && url.as_str() == pin.endpoint
        })
}

impl Policy {
    pub(super) fn parse(config: &str) -> Result<Self, OrchestrationError> {
        if config.len() > 32_768 {
            return Err(invalid());
        }
        let policy: Self = serde_json::from_str(config).map_err(|_| invalid())?;
        let valid = match &policy {
            Self::Single(pin) => valid_pin(pin),
            Self::Transfer(t) => {
                valid_pin(&t.previous)
                    && valid_pin(&t.next)
                    && t.previous.issuer != t.next.issuer
                    && !t
                        .previous
                        .public_key_hex
                        .eq_ignore_ascii_case(&t.next.public_key_hex)
                    && (1..=MAX_SAFE).contains(&t.switch_at_ms)
                    && (t.previous.minimum_sequence..=MAX_SAFE).contains(&t.previous_last_sequence)
                    && (1..=MAX_SAFE).contains(&t.next_first_sequence)
            }
        };
        valid.then_some(policy).ok_or_else(invalid)
    }

    pub(super) fn owns(&self, endpoint: &str) -> bool {
        match self {
            Self::Single(pin) => pin.endpoint == endpoint,
            Self::Transfer(t) => t.previous.endpoint == endpoint || t.next.endpoint == endpoint,
        }
    }

    pub(super) fn pin(&self, at: i64) -> &Authority {
        match self {
            Self::Single(pin) => pin,
            Self::Transfer(t) if at < t.switch_at_ms => &t.previous,
            Self::Transfer(t) => &t.next,
        }
    }

    pub(super) fn verify(
        &self,
        raw: &str,
        endpoint: &str,
        at: i64,
    ) -> Result<Manifest, OrchestrationError> {
        let mut m = verify(self.pin(at), raw, endpoint, at)?;
        if let Self::Transfer(t) = self {
            if at < t.switch_at_ms {
                if m.sequence > t.previous_last_sequence {
                    return Err(invalid());
                }
                // Cap even an old, longer-lived receipt written before an
                // upgrade. A request may never straddle the transfer.
                m.valid_until_ms = m.valid_until_ms.min(t.switch_at_ms);
            } else if m.sequence < t.next_first_sequence {
                return Err(invalid());
            }
        }
        Ok(m)
    }

    // Both snapshots must also pass independent receipt checks. A change
    // of issuer cannot be inferred from two generally trusted prices.
    pub(super) fn joins(&self, left: (&str, i64), right: (&str, i64)) -> bool {
        let Self::Transfer(t) = self else {
            return false;
        };
        !t.previous.revoked
            && !t.next.revoked
            && left == (t.previous.issuer.as_str(), t.previous_last_sequence)
            && right == (t.next.issuer.as_str(), t.next_first_sequence)
            && right.1 >= t.next.minimum_sequence
    }
}
