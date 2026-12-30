//! Private Linux Core ↔ signed MFA host request. Only the ciphertext is
//! serializable. Authentication of the host is supplied by the scoped RPC.
//! Each recipient is created by Core for exactly one pending SSH exchange.
use rustls::crypto::{
    aws_lc_rs::hpke::DH_KEM_P256_HKDF_SHA256_AES_128 as SUITE,
    hpke::{EncapsulatedSecret, Hpke, HpkePrivateKey, HpkePublicKey},
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

const INFO: &[u8] = b"taomni.mfa.ssh-totp.v1";
pub const WINDOW_MS: i64 = 30_000;
pub const REVIEW_MS: i64 = 30_000;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Binding {
    pub account_id: String,
    pub issuer: String,
    pub account_name: String,
    pub operation_id: String,
    pub round_id: String,
    // Core includes its original grant, profile and dispatched task context.
    pub context_digest: String,
    pub issued_at_ms: i64,
    pub expires_at_ms: i64,
    pub window: u64,
}

fn identifier(s: &str) -> bool {
    uuid::Uuid::parse_str(s).is_ok_and(|v| {
        v.get_version_num() == 4 && v.get_variant() == uuid::Variant::RFC4122 && v.to_string() == s
    })
}

impl Binding {
    pub fn valid_at(&self, now_ms: i64) -> bool {
        let second_factor = self.issuer.strip_prefix("Taomni SSH SHA256:");
        self.issued_at_ms > 0
            && self.issued_at_ms <= now_ms
            && now_ms < self.expires_at_ms
            && self.expires_at_ms - self.issued_at_ms <= REVIEW_MS
            && self.window == (now_ms / WINDOW_MS) as u64
            && now_ms % WINDOW_MS < WINDOW_MS - 2_000
            && identifier(&self.account_id)
            && identifier(&self.operation_id)
            && identifier(&self.round_id)
            && self.operation_id != self.round_id
            && second_factor.is_some_and(|s| {
                s.len() == 43
                    && s.bytes()
                        .all(|v| v.is_ascii_alphanumeric() || matches!(v, b'+' | b'/'))
            })
            && self.account_name.len() <= 256
            && self
                .account_name
                .split_once('@')
                .is_some_and(|(principal, server)| {
                    !principal.is_empty()
                        && principal.len() <= 32
                        && principal
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                        && server.rsplit_once(':').is_some_and(|(host, port)| {
                            !host.is_empty()
                                && host.bytes().all(|b| {
                                    b.is_ascii_alphanumeric()
                                        || matches!(b, b'-' | b'.' | b':' | b'[' | b']')
                                })
                                && port
                                    .parse::<u16>()
                                    .is_ok_and(|p| p > 0 && p.to_string() == port)
                        })
                })
            && self.context_digest.len() == 64
            && self
                .context_digest
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub binding: Binding,
    recipient: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Envelope {
    encapsulation: Vec<u8>,
    body: Vec<u8>,
}

pub struct Recipient {
    private: HpkePrivateKey,
    binding: Binding,
}

impl Request {
    pub fn valid_at(&self, now_ms: i64) -> bool {
        self.recipient.len() == 65 && self.recipient[0] == 4 && self.binding.valid_at(now_ms)
    }

    pub fn seal(self, value: Zeroizing<String>, now_ms: i64) -> Option<Envelope> {
        if !self.valid_at(now_ms) || !digits(value.as_bytes()) {
            return None;
        }
        let context = serde_json::to_vec(&self.binding).ok()?;
        let (enc, body) = SUITE
            .seal(
                INFO,
                &context,
                value.as_bytes(),
                &HpkePublicKey(self.recipient),
            )
            .ok()?;
        Some(Envelope {
            encapsulation: enc.0,
            body,
        })
    }
}

fn digits(v: &[u8]) -> bool {
    v.len() == 6 && v.iter().all(u8::is_ascii_digit)
}

impl Recipient {
    pub fn create(binding: Binding, now_ms: i64) -> Option<(Self, serde_json::Value)> {
        if !binding.valid_at(now_ms) {
            return None;
        }
        let (public, private) = SUITE.generate_key_pair().ok()?;
        let request = Request {
            recipient: public.0,
            binding,
        };
        let wire = serde_json::to_value(&request).ok()?;
        Some((
            Self {
                private,
                binding: request.binding,
            },
            wire,
        ))
    }

    pub fn open(self, value: Envelope, now_ms: i64) -> Option<Zeroizing<String>> {
        if !self.binding.valid_at(now_ms)
            || value.encapsulation.len() != 65
            || value.encapsulation[0] != 4
            || value.body.len() != 22
        {
            return None;
        }
        let context = serde_json::to_vec(&self.binding).ok()?;
        let mut bytes = Zeroizing::new(
            SUITE
                .open(
                    &EncapsulatedSecret(value.encapsulation),
                    INFO,
                    &context,
                    &value.body,
                    &self.private,
                )
                .ok()?,
        );
        if !digits(&bytes) {
            return None;
        }
        // The digit check above guarantees valid UTF-8. Move the allocation
        // directly into the scope-owned response without a second copy.
        String::from_utf8(std::mem::take(&mut *bytes))
            .ok()
            .map(Zeroizing::new)
    }
}

#[cfg(test)]
#[path = "ssh_authentication_tests.rs"]
mod tests;
