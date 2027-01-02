//! Build-pinned reference price feeds. The operator route, the response and
//! the database cannot supply their own trust roots. No provider secrets.
use super::{
    contract::{ErrorCode, OrchestrationError},
    pricing_fetch::validated_endpoint,
    pricing_table::{MAX_PRICING_BYTES, PRICING_TTL_MS, normalize, parse_response},
    scheduler::store_err,
    store::OrchestrationStore,
    usage::ModelPriceRate,
};
use ed25519_dalek::{Signature, VerifyingKey};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;

#[path = "pricing_handover.rs"]
mod policy;
#[path = "pricing_receipt_recovery.rs"]
mod recovery;
use policy::Policy;

const PREFIX: &str = "signed:";
const DOMAIN: &[u8] = b"taomni.pricing.v1\0";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Authority {
    issuer: String,
    endpoint: String,
    key_id: String,
    public_key_hex: String,
    minimum_sequence: i64,
    revoked: bool,
}

fn invalid() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidPricing")
}

fn authority() -> Result<Option<Policy>, OrchestrationError> {
    #[cfg(test)]
    if let Some(config) = TEST_PIN.with(|slot| slot.borrow().clone()) {
        return Policy::parse(&config).map(Some);
    }
    option_env!("TAOMNI_PRICING_AUTHORITY_JSON")
        .map(Policy::parse)
        .transpose()
}

pub(super) fn handover_matches(left: (&str, i64), right: (&str, i64)) -> bool {
    authority()
        .ok()
        .flatten()
        .is_some_and(|policy| policy.joins(left, right))
}

pub(super) fn authority_version() -> [u8; 32] {
    use sha2::{Digest, Sha256};
    #[cfg(test)]
    if let Some(config) = TEST_PIN.with(|slot| slot.borrow().clone()) {
        return Sha256::digest(config).into();
    }
    Sha256::digest(option_env!("TAOMNI_PRICING_AUTHORITY_JSON").unwrap_or_default()).into()
}

#[cfg(test)]
thread_local! {
    static TEST_PIN: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Envelope {
    payload: String,
    signature_hex: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Manifest {
    issuer: String,
    key_id: String,
    endpoint: String,
    sequence: i64,
    valid_from_ms: i64,
    valid_until_ms: i64,
    // Older clients reject this extension before treating a missing flat
    // rate as permission to reuse the input rate.
    #[serde(default, deserialize_with = "lifetime_mode")]
    cache_write_pricing: Option<CacheWritePricing>,
    #[serde(default, deserialize_with = "service_mode")]
    messages_pricing: Option<ServicePricing>,
    #[serde(default, deserialize_with = "service_mode")]
    responses_pricing: Option<ServicePricing>,
    rates: Vec<ModelPriceRate>,
    #[serde(default, deserialize_with = "recovery::archive")]
    restore_receipt: Option<recovery::Archive>,
    #[serde(default)]
    restore_receipts: recovery::Batch,
}

struct CacheWritePricing;
struct ServicePricing;

fn service_mode<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Option<ServicePricing>, D::Error> {
    if String::deserialize(de)? == "perService" {
        Ok(Some(ServicePricing))
    } else {
        Err(serde::de::Error::custom("invalid service pricing"))
    }
}

fn lifetime_mode<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Option<CacheWritePricing>, D::Error> {
    if String::deserialize(de)? == "perLifetime" {
        Ok(Some(CacheWritePricing))
    } else {
        Err(serde::de::Error::custom("invalid cache write pricing"))
    }
}

impl Manifest {
    fn version(&self) -> String {
        format!("{PREFIX}{}:{}", self.issuer, self.sequence)
    }
}

// This checks identity and contents only. Publication and historical
// recovery also require the active release policy at an observed time.
fn authenticate(
    pin: &Authority,
    raw: &str,
    endpoint: &str,
) -> Result<Manifest, OrchestrationError> {
    if raw.len() > MAX_PRICING_BYTES
        || pin.revoked
        || pin.minimum_sequence < 1
        || pin.issuer.is_empty()
        || pin.key_id.is_empty()
        || !pin
            .issuer
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        || pin.endpoint != endpoint
    {
        return Err(invalid());
    }
    let url = validated_endpoint(endpoint)?;
    if url.scheme() != "https" || url.query().is_some() || url.as_str() != endpoint {
        return Err(invalid());
    }
    let envelope: Envelope = serde_json::from_str(raw).map_err(|_| invalid())?;
    let mut public = [0u8; 32];
    let mut signature = [0u8; 64];
    hex::decode_to_slice(&pin.public_key_hex, &mut public).map_err(|_| invalid())?;
    hex::decode_to_slice(&envelope.signature_hex, &mut signature).map_err(|_| invalid())?;
    let key = VerifyingKey::from_bytes(&public).map_err(|_| invalid())?;
    let signed = [DOMAIN, envelope.payload.as_bytes()].concat();
    key.verify_strict(&signed, &Signature::from_bytes(&signature))
        .map_err(|_| invalid())?;
    let mut m: Manifest = serde_json::from_str(&envelope.payload).map_err(|_| invalid())?;
    if m.issuer != pin.issuer
        || m.key_id != pin.key_id
        || m.endpoint != endpoint
        || m.sequence < pin.minimum_sequence
        || m.valid_from_ms < 0
        || m.valid_until_ms <= m.valid_from_ms
        || m.valid_until_ms - m.valid_from_ms > PRICING_TTL_MS
    {
        return Err(invalid());
    }
    if m.cache_write_pricing.is_some() != m.rates.iter().any(|r| r.uses_lifetimes())
        || m.messages_pricing.is_some() != m.rates.iter().any(|r| r.messages_by_service.is_some())
        || m.responses_pricing.is_some() != m.rates.iter().any(|r| r.responses_by_service.is_some())
    {
        return Err(invalid());
    }
    m.rates = normalize(&m.version(), &m.rates)?;
    Ok(m)
}

pub(super) fn signed(version: &str) -> bool {
    version.starts_with(PREFIX)
}

impl OrchestrationStore {
    /// Called inside the same writer transaction as the route and Vault
    /// rechecks. Keep the last verified reference even on a new route.
    pub(super) fn publish_price_response(
        &mut self,
        endpoint: &str,
        body: &[u8],
        now: i64,
    ) -> Result<(String, usize), OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| s.publish_price_response(endpoint, body, now));
        }
        let config = authority()?;
        // Even an inactive endpoint stays reserved. Do not parse its
        // reply as an unsigned operator table when its pin stops applying.
        if let Some(policy) = config.filter(|config| config.owns(endpoint)) {
            let raw = std::str::from_utf8(body).map_err(|_| invalid())?;
            let m = policy.verify(raw, endpoint, now)?;
            recovery::check_sequence(self, &m)?;
            let version = m.version();
            let last: Option<(i64, String)> = self
                .conn
                .query_row(
                    "SELECT sequence,envelope FROM signed_price_receipts WHERE issuer=?1
                 ORDER BY sequence DESC LIMIT 1",
                    [&m.issuer],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(|e| store_err("read price sequence", e))?;
            if let Some((seq, previous)) = &last {
                if m.sequence < *seq || (m.sequence == *seq && raw != previous) {
                    return Err(invalid());
                }
            }
            let exists: bool = self
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM usage_pricing_table WHERE pricing_version=?1)",
                    [&version],
                    |r| r.get(0),
                )
                .map_err(|e| store_err("check prior price version", e))?;
            // An unsigned historic row cannot acquire authority retroactively.
            if exists != last.is_some_and(|(seq, _)| seq == m.sequence) {
                return Err(invalid());
            }
            recovery::restore(self, &policy, &m, raw, now)?;
            self.save_verified_pricing(&version, &m.rates, now, m.valid_until_ms)?;
            if !exists {
                let inserted = self.conn.execute(
                    "INSERT INTO signed_price_receipts(pricing_version,issuer,sequence,envelope)
                     VALUES(?1,?2,?3,?4)",params![version,m.issuer,m.sequence,raw]
                ).map_err(|e|store_err("record signed price receipt",e))?;
                if inserted != 1 {
                    return Err(invalid());
                }
                recovery::witness(self, &version, raw, now)?;
            }
            return Ok((version, m.rates.len()));
        }
        let rates = parse_response(body)?;
        let version = &rates.first().ok_or_else(invalid)?.pricing_version;
        self.save_pricing_table(version, &rates, now)?;
        Ok((version.clone(), rates.len()))
    }

    /// A persisted flag alone proves nothing. Recheck the original envelope
    /// against the current release's key and revocation policy on every load.
    pub(super) fn signed_expiry(
        &self,
        version: &str,
        rates: &[ModelPriceRate],
        fetched: i64,
    ) -> Option<i64> {
        let policy = authority().ok()??;
        let pin = policy.pin(fetched);
        let (raw, sequence): (String, i64) = self
            .conn
            .query_row(
                "SELECT envelope,sequence FROM signed_price_receipts WHERE pricing_version=?1
             AND issuer=?2 AND length(CAST(envelope AS BLOB))<=?3",
                params![version, pin.issuer, MAX_PRICING_BYTES as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()??;
        let m = policy.verify(&raw, &pin.endpoint, fetched).ok()?;
        (m.sequence == sequence && m.version() == version && m.rates == rates)
            .then_some(m.valid_until_ms)
    }
}

#[cfg(test)]
#[path = "pricing_authority_tests.rs"]
pub(super) mod tests;
