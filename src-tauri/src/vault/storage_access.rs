//! Vault-protected local enrollment. The fixed data key survives a master
//! password change but cannot be fetched through the general credential API.
//! Neither the OS-keychain envelope nor the Vault on its own is sufficient.
use super::{Vault, crypto, db, password_key, plugin_access};
use taomni_plugin_services::{FixedKeyOwner, OperationKind};
use uuid::Uuid;
use zeroize::Zeroizing;

pub(super) const KEY_ID: &str = "taomni.storage.wrapping-key-v2";
const OWNER: FixedKeyOwner = FixedKeyOwner {
    slug: "storage",
    id: KEY_ID,
    kind: "storage_device_protection",
    label: "Feishu shared storage",
};

impl Vault {
    /// A check here cannot unlock, initialize or refresh an existing session.
    /// No reusable grant is returned to the renderer.
    pub(crate) fn verify_storage_password(&self, password: &str) -> Result<Uuid, String> {
        if password.trim().is_empty() {
            return Err(super::ERR_VAULT_PASSWORD_REQUIRED.into());
        }
        self.with_sensitive_data(OperationKind::ReadData, |inner| {
            let meta = db::get_meta(&inner.conn)
                .map_err(|_| "LOCAL_IO")?
                .ok_or(super::ERR_VAULT_EMPTY)?;
            drop(password_key::verify(&meta, password)?);
            Ok(inner.storage_session)
        })
    }

    pub(crate) fn storage_session(&self) -> Result<Uuid, String> {
        self.with_sensitive_data(OperationKind::ReadData, |inner| Ok(inner.storage_session))
    }

    pub(crate) fn protect_storage(
        &self,
        context: &[u8],
        secrets: &[u8],
    ) -> Result<Vec<u8>, String> {
        self.with_sensitive_data(OperationKind::WriteData, |inner| {
            let key = match plugin_access::load_data_key(inner, KEY_ID) {
                Ok(Some(key)) => key,
                Ok(None) => plugin_access::create_data_key(inner, OWNER, false)
                    .or_else(|error| plugin_access::load_data_key(inner, KEY_ID)?.ok_or(error))
                    .map_err(|_| "KEY_REQUIRED")?,
                Err(_) => return Err("KEY_REQUIRED".into()),
            };
            let nonce = crypto::random_nonce();
            let ct = crypto::aead_encrypt_with_context(key.as_bytes(), &nonce, secrets, context)
                .map_err(|_| "LOCAL_IO")?;
            Ok([nonce.as_slice(), ct.as_slice()].concat())
        })
    }

    pub(crate) fn unprotect_storage(
        &self,
        context: &[u8],
        envelope: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, String> {
        let (nonce, ct) = envelope
            .split_first_chunk::<{ crypto::NONCE_LEN }>()
            .ok_or("KEY_REQUIRED")?;
        self.with_sensitive_data(OperationKind::ReadData, |inner| {
            let key = plugin_access::load_data_key(inner, KEY_ID)
                .map_err(|_| "KEY_REQUIRED")?
                .ok_or("KEY_REQUIRED")?;
            crypto::aead_decrypt_with_context(key.as_bytes(), nonce, ct, context)
                .map_err(|_| "KEY_REQUIRED".into())
        })
    }
}

#[test]
fn storage_identity_remains_private_across_rekey_lock_and_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("vault.db");
    let a = Vault::open(&db).unwrap();
    let old = "test-only-password-A";
    let new = "test-only-different-password";
    assert!(a.verify_storage_password(old).is_err());
    a.init(old).unwrap();
    let session = a.verify_storage_password(old).unwrap();
    assert!(a.verify_storage_password(new).is_err());
    let sealed = a.protect_storage(b"A", b"synthetic code").unwrap();
    assert!(!sealed.windows(14).any(|s| s == b"synthetic code"));
    assert!(a.unprotect_storage(b"B", &sealed).is_err());
    assert!(a.resolve(&format!("vault:{KEY_ID}")).is_err());
    assert!(a.get_fixed(KEY_ID).is_err());
    assert!(a.put_fixed(KEY_ID, "system", "test", "broken").is_err());
    assert!(a.update(KEY_ID, "broken").is_err());
    assert!(a.delete(KEY_ID).is_err());
    a.lock().unwrap();
    assert!(a.verify_storage_password(old).is_err());
    assert!(a.unprotect_storage(b"A", &sealed).is_err());
    a.unlock(old).unwrap();
    assert_ne!(a.storage_session().unwrap(), session);
    a.change_master(old, new).unwrap();
    assert!(a.verify_storage_password(old).is_err());
    drop(a);
    let reopened = Vault::open(&db).unwrap();
    reopened.unlock(new).unwrap();
    assert!(
        reopened
            .unprotect_storage(b"A", &sealed)
            .unwrap()
            .as_slice()
            == b"synthetic code"
    );
}
