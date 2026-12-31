//! A task's accountScope, a log filename and an actor's own events are not
//! billing credentials. A provisioner signs the exact managed seed separately
//! from the connector's final-turn statement. Only opaque identities survive.
use super::{
    contract::{ErrorCode, OrchestrationError},
    scheduler::store_err,
    store::OrchestrationStore,
};
use ed25519_dalek::{Signature, VerifyingKey};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub(super) const MAX_ENVELOPE: usize = 16 * 1024;
pub(super) const SUBSCRIPTION_DOMAIN: &[u8] = b"taomni.billing.subscription.v1\0";
pub(super) const PAGE_DOMAIN: &[u8] = b"taomni.billing.page.v1\0";
pub(super) const INVOICE_DOMAIN: &[u8] = b"taomni.billing.final.v1\0";
pub(super) const IDENTITY_DOMAIN: &[u8] = b"taomni.billing.credential.v1\0";

pub(super) fn invalid() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.billingEvidenceInvalid",
    )
}

pub(super) fn token(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Issuer {
    provider: String,
    issuer: String,
    key_id: String,
    public_key_hex: String,
    minimum_generation: i64,
    revoked: bool,
    revoked_instances: Vec<String>,
    #[serde(default)]
    can_guarantee_request_charge: bool,
    #[serde(default)]
    can_request_delivery: bool,
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_ISSUERS: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Identity {
    pub issuer: String,
    pub key_id: String,
    pub provider: String,
    pub account: String,
    pub instance: String,
    pub generation: i64,
    pub proof_id: String,
}

fn authorities() -> Option<String> {
    let config = option_env!("TAOMNI_BILLING_AUTHORITIES_JSON").map(str::to_owned);
    #[cfg(test)]
    let config = TEST_ISSUERS.with(|slot| slot.borrow().clone()).or(config);
    config
}

// A paged authorization must not span a change to the active issuer set.
pub(super) fn authority_version() -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(authorities().unwrap_or_default()).into()
}

impl Identity {
    pub(super) fn account_alias(&self, generation: &str) -> String {
        use sha2::{Digest, Sha256};
        let account = serde_json::json!([generation, self.issuer, self.provider, self.account]);
        hex::encode(Sha256::digest(account.to_string().as_bytes()))[..16].to_owned()
    }

    pub(super) fn can_guarantee_charge(&self) -> Result<bool, OrchestrationError> {
        Ok(matches!(
            self.provider.as_str(),
            "claude-code" | "codex" | "google-gemini" | "deepseek"
        ) && self.authority()?.can_guarantee_request_charge)
    }

    pub(super) fn can_request_delivery(&self) -> Result<bool, OrchestrationError> {
        Ok(self.authority()?.can_request_delivery)
    }

    pub(super) fn trusted(&self) -> bool {
        self.authority().is_ok()
    }

    fn authority(&self) -> Result<Issuer, OrchestrationError> {
        if !matches!(
            self.provider.as_str(),
            "codex" | "claude-code" | "google-gemini" | "deepseek"
        ) || ![
            &self.issuer,
            &self.key_id,
            &self.account,
            &self.instance,
            &self.proof_id,
        ]
        .into_iter()
        .all(|id| token(id))
        {
            return Err(invalid());
        }
        let config = authorities();
        let pins: Vec<Issuer> =
            serde_json::from_str(&config.ok_or_else(invalid)?).map_err(|_| invalid())?;
        let mut matching = pins.into_iter().filter(|p| {
            p.provider == self.provider && p.issuer == self.issuer && p.key_id == self.key_id
        });
        let pin = matching.next().ok_or_else(invalid)?;
        if matching.next().is_some()
            || pin.revoked
            || pin.minimum_generation < 1
            || self.generation < pin.minimum_generation
            || pin.revoked_instances.contains(&self.instance)
        {
            return Err(invalid());
        }
        Ok(pin)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Envelope {
    payload: String,
    signature_hex: String,
}

pub(super) trait Signed {
    fn identity(&self) -> &Identity;
    const DOMAIN: &'static [u8];
}

pub(super) fn authenticate<T: serde::de::DeserializeOwned + Signed>(
    raw: &str,
) -> Result<T, OrchestrationError> {
    if raw.len() > MAX_ENVELOPE {
        return Err(invalid());
    }
    let envelope: Envelope = serde_json::from_str(raw).map_err(|_| invalid())?;
    let fact: T = serde_json::from_str(&envelope.payload).map_err(|_| invalid())?;
    let pin = fact.identity().authority()?;
    let mut public = [0u8; 32];
    let mut signature = [0u8; 64];
    hex::decode_to_slice(&pin.public_key_hex, &mut public).map_err(|_| invalid())?;
    hex::decode_to_slice(&envelope.signature_hex, &mut signature).map_err(|_| invalid())?;
    let key = VerifyingKey::from_bytes(&public).map_err(|_| invalid())?;
    key.verify_strict(
        &[T::DOMAIN, envelope.payload.as_bytes()].concat(),
        &Signature::from_bytes(&signature),
    )
    .map_err(|_| invalid())?;
    Ok(fact)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Credential {
    identity: Identity,
    credential_sha256: String,
    valid_from_ms: i64,
    valid_until_ms: i64,
}

impl Signed for Credential {
    fn identity(&self) -> &Identity {
        &self.identity
    }
    const DOMAIN: &'static [u8] = IDENTITY_DOMAIN;
}

#[cfg(target_os = "linux")]
pub(super) fn verify_seed(
    path: &Path,
    provider: &str,
    seed: &[u8],
    now: i64,
) -> Result<Option<Identity>, OrchestrationError> {
    Ok(verify_seed_proof(path, provider, seed, now)?.map(|(identity, _)| identity))
}

/// A repeated proof ID must not silently authorize different credential
/// bytes. Retain only the digest of the signed envelope in local settings.
#[cfg(target_os = "linux")]
pub(super) fn verify_seed_proof(
    path: &Path,
    provider: &str,
    seed: &[u8],
    now: i64,
) -> Result<Option<(Identity, String)>, OrchestrationError> {
    Ok(verify_seed_window(path, provider, seed, now)?.map(|(id, witness, _)| (id, witness)))
}

#[cfg(target_os = "linux")]
pub(super) fn verify_seed_window(
    path: &Path,
    provider: &str,
    seed: &[u8],
    now: i64,
) -> Result<Option<(Identity, String, i64)>, OrchestrationError> {
    let Some((credential, witness)) = bound_document(path, provider, seed)? else {
        return Ok(None);
    };
    if !(credential.valid_from_ms..credential.valid_until_ms).contains(&now) {
        return Err(invalid());
    }
    Ok(Some((
        credential.identity,
        witness,
        credential.valid_until_ms,
    )))
}

// Only succession review may inspect a future proof. Return its authenticated
// start to the caller, which must join adjacent windows exactly. Never shift
// the clock used for live login, manifest, billing or dispatch checks.
#[cfg(target_os = "linux")]
pub(super) fn future_seed_window(
    path: &Path,
    provider: &str,
    seed: &[u8],
    now: i64,
    deadline: i64,
) -> Result<(Identity, String, i64, i64), OrchestrationError> {
    let (credential, witness) = bound_document(path, provider, seed)?.ok_or_else(invalid)?;
    if now < 0
        || now >= deadline
        || credential.valid_from_ms < deadline
        || credential.valid_until_ms > 8_640_000_000_000_000
    {
        return Err(invalid());
    }
    Ok((
        credential.identity,
        witness,
        credential.valid_from_ms,
        credential.valid_until_ms,
    ))
}

#[cfg(target_os = "linux")]
fn bound_document(
    path: &Path,
    provider: &str,
    seed: &[u8],
) -> Result<Option<(Credential, String)>, OrchestrationError> {
    use sha2::{Digest, Sha256};
    let Some((credential, witness)) = credential_document(path)? else {
        return Ok(None);
    };
    if credential.identity.provider != provider
        || credential.valid_from_ms < 0
        || credential.valid_from_ms >= credential.valid_until_ms
        || credential.credential_sha256 != hex::encode(Sha256::digest(seed))
    {
        return Err(invalid());
    }
    Ok(Some((credential, witness)))
}

#[cfg(target_os = "linux")]
fn credential_document(path: &Path) -> Result<Option<(Credential, String)>, OrchestrationError> {
    use sha2::{Digest, Sha256};
    use std::{
        io::Read,
        os::unix::fs::{MetadataExt, OpenOptionsExt},
    };
    let proof = path.with_file_name("credential.proof.json");
    match proof.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(_) => super::provider_private::private_file(&proof)?,
        Err(_) => return Err(invalid()),
    }
    let mut raw = String::new();
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&proof)
        .map_err(|_| invalid())?;
    let opened = file.metadata().map_err(|_| invalid())?;
    let current = proof.symlink_metadata().map_err(|_| invalid())?;
    if !opened.is_file()
        || opened.nlink() != 1
        || opened.mode() & 0o077 != 0
        || opened.uid() != unsafe { libc::geteuid() }
        || opened.dev() != current.dev()
        || opened.ino() != current.ino()
    {
        return Err(invalid());
    }
    file.take(MAX_ENVELOPE as u64 + 1)
        .read_to_string(&mut raw)
        .map_err(|_| invalid())?;
    let credential: Credential = authenticate(&raw)?;
    Ok(Some((
        credential,
        hex::encode(Sha256::digest(raw.as_bytes())),
    )))
}

// A series locator permits reading only the retained public attestation.
// This path never opens credential.json or authorizes a new sign-in.
#[cfg(target_os = "linux")]
pub(super) fn retired_series_proof(
    path: &Path,
    start: i64,
    end: i64,
    now: i64,
) -> Result<(Identity, String), OrchestrationError> {
    if start < 0 || end <= start || end > now {
        return Err(invalid());
    }
    let (document, digest) = credential_document(path)?.ok_or_else(invalid)?;
    if document.valid_from_ms != start
        || document.valid_until_ms != end
        || document.credential_sha256.len() != 64
        || !document
            .credential_sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    {
        return Err(invalid());
    }
    Ok((document.identity, digest))
}

// A retired credential is not a login. Verify only the retained signed
// document and its original digest without opening the previous seed.
// Its observation window never grants permission to start another worker.
#[cfg(target_os = "linux")]
pub(super) fn retired_window(
    path: &Path,
    identity: &Identity,
    expected: &str,
) -> Result<(i64, i64), OrchestrationError> {
    let (credential, proof) = credential_document(path)?.ok_or_else(invalid)?;
    if &credential.identity != identity
        || proof != expected
        || credential.valid_from_ms < 0
        || credential.valid_from_ms >= credential.valid_until_ms
        || credential.credential_sha256.len() != 64
        || !credential
            .credential_sha256
            .bytes()
            .all(|v| v.is_ascii_digit() || matches!(v, b'a'..=b'f'))
    {
        return Err(invalid());
    }
    Ok((credential.valid_from_ms, credential.valid_until_ms))
}

impl OrchestrationStore {
    pub(super) fn bind_billing_identity(
        &self,
        dispatch: &str,
        provider: &str,
        session: &str,
        identity: Option<&Identity>,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        self.check_billing_pin(dispatch, identity)?;
        let existing: Option<(String,String,String)> = self.conn.query_row(
            "SELECT profile_generation,native_session_ref,identity_json FROM billing_identities WHERE dispatch_id=?1",
            [dispatch], |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))
        ).optional().map_err(|e|store_err("lookup billing identity",e))?;
        let Some(identity) = identity else {
            return if existing.is_some() {
                Err(invalid())
            } else {
                Ok(())
            };
        };
        identity.authority()?;
        self.check_login_generation(identity)?;
        if provider != identity.provider || session.trim().is_empty() {
            return Err(invalid());
        }
        let encoded = serde_json::to_string(identity).map_err(|_| invalid())?;
        if let Some((generation, previous, prior)) = existing {
            return if self.generation == generation && previous == session && prior == encoded {
                Ok(())
            } else {
                Err(invalid())
            };
        }
        // Never upgrade an earlier unproven session by attaching a new seed.
        let changed = self.conn.execute(
            "INSERT INTO billing_identities(dispatch_id,profile_generation,native_session_ref,identity_json,verified_at_ms)
             SELECT ?1,?2,?3,?4,?5 WHERE NOT EXISTS(SELECT 1 FROM sessions WHERE dispatch_id=?1)",
            params![dispatch,self.generation,session,encoded,now]
        ).map_err(|e|store_err("bind provider billing identity",e))?;
        if changed != 1 {
            return Err(invalid());
        }
        Ok(())
    }
}

// A historical charge belongs to its exact dispatch pin. Active login
// selection or a new proof for the account must never replace this evidence.
pub(super) fn reservation_witness(
    s: &OrchestrationStore,
    dispatch: &str,
    identity: &Identity,
    issued: i64,
    key: &str,
) -> Result<Option<serde_json::Value>, OrchestrationError> {
    let digest = |v: &str| {
        v.len() == 64
            && v.bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    };
    let encoded = serde_json::to_string(identity).map_err(|_| invalid())?;
    let pins:Option<(i64,i64,i64,i64)>=s.conn.query_row(
        "SELECT COUNT(*),MIN(epoch),MAX(epoch),MIN(verified_at_ms)
         FROM dispatch_billing_pins WHERE dispatch_id=?1
         HAVING COUNT(*)>0 AND MIN(verified_at_ms) BETWEEN 0 AND ?2
           AND COUNT(*)=SUM(CASE WHEN profile_generation=?3 AND identity_json=?4 THEN 1 ELSE 0 END)",
        params![dispatch,issued,s.generation(),encoded],
        |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
    ).optional().map_err(|_|invalid())?;
    let Some(pins) = pins else { return Ok(None) };
    let witness: Option<String> = s
        .conn
        .query_row(
            "SELECT value_json FROM settings WHERE key=?1",
            [format!("provider.witness.v1.{key}")],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| invalid())?;
    let Some(witness) = witness
        .and_then(|raw| serde_json::from_str::<String>(&raw).ok())
        .filter(|v| digest(v))
    else {
        return Ok(None);
    };
    Ok(Some(serde_json::json!([key, pins, witness])))
}
