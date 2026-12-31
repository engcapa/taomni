//! Keep a newly staged application credential only after publishing the
//! matching configuration or session. Reusing a committed secret never
//! transfers rollback ownership of its existing Vault entry.
use super::Secret;
use crate::vault::Vault;
use std::sync::atomic::Ordering;

pub(crate) struct Writes<'a> {
    vault: &'a Vault,
    pending: Option<Secret>,
}

impl<'a> Writes<'a> {
    pub(crate) fn application(vault: &'a Vault, secret: Option<Secret>) -> Result<Self, String> {
        let pending = secret.filter(|s| !s.kept.load(Ordering::Acquire));
        if let Some(s) = &pending {
            vault
                .put_with_id(s.id, "app_proxy_password", "Proxy credentials", &s.value)
                .map_err(|_| "proxy-vault-write")?;
        }
        Ok(Self { vault, pending })
    }

    pub(crate) fn keep(&mut self) {
        if let Some(secret) = self.pending.take() {
            secret.kept.store(true, Ordering::Release);
        }
    }
}

impl Drop for Writes<'_> {
    fn drop(&mut self) {
        if let Some(secret) = &self.pending {
            let _ = self.vault.delete(&secret.id.to_string());
        }
    }
}
