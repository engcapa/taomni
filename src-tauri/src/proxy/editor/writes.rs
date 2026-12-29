//! Native-owned, reversible materialization of previously staged proxy secrets.
use super::Secret;
use crate::vault::Vault;

/// Reserve a fresh native-generated identity during review. Only a successful
/// owner commit keeps the Vault row. A cancelled/failed preflight never
/// leaves a newly written credential behind or exposes its identifier.
pub(crate) struct Writes<'a> {
    vault: &'a Vault,
    inserted: Vec<Secret>,
    keep: bool,
}
impl<'a> Writes<'a> {
    pub(crate) fn prepare(
        vault: &'a Vault,
        secrets: impl IntoIterator<Item = Secret>,
    ) -> Result<Self, String> {
        Self::prepare_kind(vault, secrets, "browser_proxy_password")
    }

    pub(crate) fn application(vault: &'a Vault, secret: Option<Secret>) -> Result<Self, String> {
        Self::prepare_kind(vault, secret, "app_proxy_password")
    }

    fn prepare_kind(
        vault: &'a Vault,
        secrets: impl IntoIterator<Item = Secret>,
        kind: &str,
    ) -> Result<Self, String> {
        let mut x = Self {
            vault,
            inserted: vec![],
            keep: false,
        };
        for s in secrets {
            if !s.kept.load(std::sync::atomic::Ordering::Acquire)
                && !x.inserted.iter().any(|v| v.id == s.id)
            {
                vault
                    .put_with_id(s.id, kind, "Proxy credentials", &s.value)
                    .map_err(|_| "proxy-vault-write")?;
                x.inserted.push(s)
            }
        }
        Ok(x)
    }
    pub(crate) fn keep(&mut self) {
        for s in &self.inserted {
            s.kept.store(true, std::sync::atomic::Ordering::Release)
        }
        self.keep = true
    }
}
impl Drop for Writes<'_> {
    fn drop(&mut self) {
        if !self.keep {
            for id in &self.inserted {
                let _ = self.vault.delete(&id.id.to_string());
            }
        }
    }
}
