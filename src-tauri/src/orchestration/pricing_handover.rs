//! A release may pin up to three changes of price authority. The local clock
//! selects a feed at publication. Historical reads use the immutable
//! window start and the current release's floors and revocations.
use super::{Authority, Manifest, OrchestrationError, invalid, validated_endpoint, verify};
use serde::Deserialize;

const MAX_SAFE: i64 = 9_007_199_254_740_991;

#[derive(Deserialize)]
#[serde(untagged)]
enum Release {
    Single(Authority),
    Transfer(Transfer),
    Chain(Chain),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Transfer {
    previous: Authority,
    next: Authority,
    switch_at_ms: i64,
    previous_last_sequence: i64,
    next_first_sequence: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Change {
    switch_at_ms: i64,
    previous_last_sequence: i64,
    next_first_sequence: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Chain {
    issuers: Vec<Authority>,
    changes: Vec<Change>,
}

// Normalize all release formats before checking any window. Only adjacent
// entries can be joined, even if a later issuer shares a feed endpoint.
pub(super) struct Policy {
    issuers: Vec<Authority>,
    changes: Vec<Change>,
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
        let release: Release = serde_json::from_str(config).map_err(|_| invalid())?;
        let policy = match release {
            Release::Single(pin) => Self {
                issuers: vec![pin],
                changes: vec![],
            },
            Release::Transfer(t) => Self {
                issuers: vec![t.previous, t.next],
                changes: vec![Change {
                    switch_at_ms: t.switch_at_ms,
                    previous_last_sequence: t.previous_last_sequence,
                    next_first_sequence: t.next_first_sequence,
                }],
            },
            Release::Chain(c) => {
                if !(3..=4).contains(&c.issuers.len()) || c.issuers.len() != c.changes.len() + 1 {
                    return Err(invalid());
                }
                Self {
                    issuers: c.issuers,
                    changes: c.changes,
                }
            }
        };
        for (index, pin) in policy.issuers.iter().enumerate() {
            if !valid_pin(pin)
                || policy.issuers[..index].iter().any(|earlier| {
                    earlier.issuer == pin.issuer
                        || earlier
                            .public_key_hex
                            .eq_ignore_ascii_case(&pin.public_key_hex)
                })
            {
                return Err(invalid());
            }
        }
        let (mut time, mut first) = (0_i64, 1_i64);
        for (pin, change) in policy.issuers.iter().zip(&policy.changes) {
            if change.switch_at_ms <= time
                || change.switch_at_ms > MAX_SAFE
                || !(first.max(pin.minimum_sequence)..=MAX_SAFE)
                    .contains(&change.previous_last_sequence)
                || !(1..=MAX_SAFE).contains(&change.next_first_sequence)
            {
                return Err(invalid());
            }
            time = change.switch_at_ms;
            first = change.next_first_sequence;
        }
        Ok(policy)
    }

    pub(super) fn owns(&self, endpoint: &str) -> bool {
        self.issuers.iter().any(|pin| pin.endpoint == endpoint)
    }

    fn active(&self, at: i64) -> usize {
        self.changes
            .partition_point(|change| change.switch_at_ms <= at)
    }

    pub(super) fn pin(&self, at: i64) -> &Authority {
        &self.issuers[self.active(at)]
    }

    pub(super) fn verify(
        &self,
        raw: &str,
        endpoint: &str,
        at: i64,
    ) -> Result<Manifest, OrchestrationError> {
        let index = self.active(at);
        let mut m = verify(&self.issuers[index], raw, endpoint, at)?;
        if index != 0 && m.sequence < self.changes[index - 1].next_first_sequence {
            return Err(invalid());
        }
        if let Some(end) = self.changes.get(index) {
            if m.sequence > end.previous_last_sequence {
                return Err(invalid());
            }
            // Old receipts may have been published before this transfer
            // was scheduled. No request may span either end of the window.
            m.valid_until_ms = m.valid_until_ms.min(end.switch_at_ms);
        }
        Ok(m)
    }

    pub(super) fn joins(&self, left: (&str, i64), right: (&str, i64)) -> bool {
        self.issuers
            .windows(2)
            .zip(&self.changes)
            .any(|(pair, change)| {
                let previous = &pair[0];
                let next = &pair[1];
                !previous.revoked
                    && !next.revoked
                    && left == (previous.issuer.as_str(), change.previous_last_sequence)
                    && right == (next.issuer.as_str(), change.next_first_sequence)
                    && right.1 >= next.minimum_sequence
            })
    }
}
