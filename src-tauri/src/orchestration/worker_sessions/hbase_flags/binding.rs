//! The deployment holds the Kerberos identity. This one-time decision stores only
//! the random HTTPS service grant. It cannot start a connection or a read.
use super::super::{COMMAND, Result, now_ms};
use super::{OrchestrationService, Pin, Review, Scope, approved, denied};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

fn secret<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Zeroizing<String>, D::Error> {
    String::deserialize(d).map(Zeroizing::new)
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::worker_sessions) struct Binding {
    pub review: String,
    flags_owner: String,
    target_ref: String,
    service_id: String,
    token_sha256: String,
    scope_sha256: String,
    #[serde(deserialize_with = "secret")]
    token: Zeroizing<String>,
    confirmed: bool,
    service_only: bool,
}

pub(super) fn matches(pin: &Pin, token: &str) -> bool {
    if token.len() != 64
        || !token
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        || token.bytes().all(|b| b == b'0')
    {
        return false;
    }
    let digest = hex::encode(Sha256::digest(token.as_bytes()));
    bool::from(digest.as_bytes().ct_eq(pin.token_sha256.as_bytes()))
}
pub(in crate::orchestration::worker_sessions) fn bind(
    owner: &OrchestrationService,
    review: &Review,
    input: Binding,
) -> Result<Value> {
    let _reader = review.gate.lock().map_err(|_| denied())?;
    let remote = review.remote().map_err(|_| denied())?;
    let source = &remote.source;
    let pin = approved(&source.target).map_err(|_| denied())?;
    let digest = source.target.digest();
    let subscriber = remote
        .selection_grant
        .as_ref()
        .ok_or_else(denied)?
        .subscriber();
    if !source.needs_reader
        || review.access.scope != Scope::HbaseFlags
        || !input.confirmed
        || !input.service_only
        || input.review != review.token
        || input.flags_owner != subscriber
        || input.target_ref != digest
        || input.service_id != pin.service_id
        || input.token_sha256 != pin.token_sha256
        || input.scope_sha256 != pin.digest(&source.target)
        || !matches(pin, input.token.as_str())
    {
        return Err(denied());
    }
    source.check()?;
    let vault = source.vault.upgrade().ok_or_else(denied)?;
    vault
        .bind_hbase_flags_reader(&digest, &input.token, |insert| {
            let mut held = || -> Result<()> {
                source.secret.check_current().map_err(|_| denied())?;
                let _saved = source.session.lock_current().map_err(|_| denied())?;
                let store = owner.store_guard()?;
                review.verify(owner, &store)?;
                let _gate = owner.authority_guard(COMMAND, review.access.vault)?;
                owner.with_owner_subscription(subscriber, || {
                    if now_ms() >= review.expires {
                        return Err(denied());
                    }
                    insert().map_err(|_| denied())
                })
            };
            held().map_err(|_| "refused".to_owned())
        })
        .map_err(|_| denied())?;
    Ok(
        json!({"status":"readerBound","review":review.token,"targetRef":digest,"flagsOwner":subscriber}),
    )
}
