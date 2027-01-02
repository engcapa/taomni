//! The browser never receives the fixed key. The vault contains only the
//! wrapping key. Usernames, session selectors and passwords remain inside
//! identity-bound local records excluded from the portable browser profile.
use super::{Vault, crypto, plugin_access};
use taomni_plugin_services::{FixedKeyOwner, OperationKind};
use uuid::Uuid;
use zeroize::Zeroizing;

pub(super) const KEY_ID: &str = "core.browser-proxy-key-v1";
const KEY: FixedKeyOwner = FixedKeyOwner {
    slug: "core",
    id: KEY_ID,
    kind: "browser_proxy_key",
    label: "Tao Browser proxy protection",
};

fn context(identity: Uuid, binding: Uuid) -> Result<Vec<u8>, String> {
    if identity.is_nil() || binding.get_version_num() != 4 {
        return Err("browser-proxy-owner".into());
    }
    Ok([KEY_ID.as_bytes(), identity.as_bytes(), binding.as_bytes()].concat())
}

impl Vault {
    pub(crate) fn seal_browser_proxy(
        &self,
        identity: Uuid,
        binding: Uuid,
        record: &[u8],
    ) -> Result<Vec<u8>, String> {
        let aad = context(identity, binding)?;
        self.with_sensitive_data(OperationKind::WriteData, |inner| {
            let key =
                match plugin_access::load_data_key(inner, KEY_ID).map_err(|e| e.to_string())? {
                    Some(key) => key,
                    None => match plugin_access::create_data_key(inner, KEY, false) {
                        Ok(key) => key,
                        Err(error) => plugin_access::load_data_key(inner, KEY_ID)
                            .map_err(|e| e.to_string())?
                            .ok_or_else(|| error.to_string())?,
                    },
                };
            let nonce = crypto::random_nonce();
            let ciphertext =
                crypto::aead_encrypt_with_context(key.as_bytes(), &nonce, record, &aad)
                    .map_err(|_| "browser-proxy-encryption")?;
            Ok([nonce.as_slice(), &ciphertext].concat())
        })
    }

    pub(crate) fn open_browser_proxy(
        &self,
        identity: Uuid,
        binding: Uuid,
        record: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, String> {
        let aad = context(identity, binding)?;
        let (nonce, ciphertext) = record
            .split_first_chunk::<{ crypto::NONCE_LEN }>()
            .ok_or("browser-proxy-envelope")?;
        self.with_sensitive_data(OperationKind::ReadData, |inner| {
            let key = plugin_access::load_data_key(inner, KEY_ID)
                .map_err(|e| e.to_string())?
                .ok_or("browser-proxy-key-unavailable")?;
            crypto::aead_decrypt_with_context(key.as_bytes(), nonce, ciphertext, &aad)
                .map_err(|_| "browser-proxy-authentication".into())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_and_commit_are_authenticated_and_the_key_is_not_a_credential() {
        let temp = tempfile::tempdir().unwrap();
        let vault = Vault::open(&temp.path().join("vault.db")).unwrap();
        vault.init("test-fixture-secret").unwrap();
        let id = Uuid::new_v4();
        let binding = Uuid::new_v4();
        let record = b"fake local credential";
        let mut sealed = vault.seal_browser_proxy(id, binding, record).unwrap();
        assert!(!sealed.windows(record.len()).any(|part| part == record));
        assert_eq!(
            &**vault.open_browser_proxy(id, binding, &sealed).unwrap(),
            record
        );
        assert!(vault.resolve(&format!("vault:{KEY_ID}")).is_err());
        assert!(vault.proxy_revision(&format!("vault:{KEY_ID}")).is_err());
        assert!(vault.get_fixed(KEY_ID).is_err());
        assert!(
            vault
                .put_fixed(KEY_ID, "system", "test", "discard")
                .is_err()
        );
        assert!(vault.update(KEY_ID, "discard").is_err());
        assert!(vault.delete(KEY_ID).is_err());
        assert!(
            vault
                .open_browser_proxy(Uuid::new_v4(), binding, &sealed)
                .is_err()
        );
        assert!(
            vault
                .open_browser_proxy(id, Uuid::new_v4(), &sealed)
                .is_err()
        );
        let original = sealed[0];
        sealed[0] ^= 1;
        assert!(vault.open_browser_proxy(id, binding, &sealed).is_err());
        sealed[0] = original;
        vault.lock().unwrap();
        assert!(vault.open_browser_proxy(id, binding, &sealed).is_err());
        assert!(vault.seal_browser_proxy(id, binding, record).is_err());
    }
}
