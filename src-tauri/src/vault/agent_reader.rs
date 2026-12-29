//! Each service token belongs to the complete approved target, including
//! its session, operator-issued credential slot, TLS pins and exact cell.
//! It cannot be resolved through a session password or overwritten in place.
use super::*;

const PREFIX: &str = "agent.hbase.flag.";
const KIND: &str = "hbase-status-token";

pub(super) fn reserved(id: &str) -> bool {
    id.starts_with(PREFIX)
}

pub(super) fn accepts(id: &str, kind: Option<&str>) -> bool {
    !reserved(id) || kind == Some(KIND)
}

fn entry(digest: &str) -> Result<String, String> {
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(ERR_VAULT_NOT_FOUND.into());
    }
    Ok(format!("{PREFIX}{digest}"))
}

impl Vault {
    pub(crate) fn has_hbase_reader(&self, digest: &str) -> Result<bool, String> {
        let id = entry(digest)?;
        self.with_sensitive_data(OperationKind::ReadData, |inner| {
            if inner.root_key.is_none() {
                return Err(ERR_VAULT_LOCKED.into());
            }
            inner
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM vault_entries WHERE id=?1 AND kind=?2)",
                    rusqlite::params![id, KIND],
                    |r| r.get(0),
                )
                .map_err(|_| ERR_VAULT_NOT_FOUND.into())
        })
    }

    pub(crate) fn hbase_reader(&self, digest: &str) -> Result<Zeroizing<String>, String> {
        let name = entry(digest)?;
        let mut value = self
            .resolve_reference(&format!("{VAULT_REF_PREFIX}{name}"), Some(KIND))?
            .ok_or_else(|| ERR_VAULT_NOT_FOUND.to_string())?;
        if !value.starts_with(&format!("{digest}.")) {
            return Err(ERR_VAULT_NOT_FOUND.into());
        }
        let token = Zeroizing::new(value.split_off(digest.len() + 1));
        Ok(token)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn bind_hbase_reader<G>(
        &self,
        digest: &str,
        token: &str,
        authorize: impl FnOnce() -> Option<G>,
    ) -> Result<(), String> {
        let id = entry(digest)?;
        if !(43..=128).contains(&token.len())
            || !token
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            return Err(ERR_VAULT_ENTRY_PROTECTED.into());
        }
        let payload = Zeroizing::new(format!("{digest}.{token}"));
        self.with_sensitive_data(OperationKind::WriteData, |inner| {
            let key = inner
                .root_key
                .as_ref()
                .ok_or_else(|| ERR_VAULT_LOCKED.to_string())?;
            let nonce = crypto::random_nonce();
            let ciphertext =
                crypto::aead_encrypt(key, &nonce, payload.as_bytes()).map_err(|e| e.to_string())?;
            // Preserve the admitting desktop's source, dispatch and epoch
            // through the only effect. Concurrent bindings never overwrite.
            let _guard = authorize().ok_or_else(|| ERR_VAULT_LOCKED.to_string())?;
            db::insert_entry(
                &inner.conn,
                &id,
                &format!("HBase · {}", &digest[..16]),
                KIND,
                &ciphertext,
                &nonce,
                Self::now(),
            )
            .map_err(|_| ERR_VAULT_ENTRY_PROTECTED.to_string())
        })
    }
}
