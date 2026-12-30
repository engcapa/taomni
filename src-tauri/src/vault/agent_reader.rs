//! Service tokens belong to a single registered target. They cannot be
//! resolved as session passwords, shared across products or overwritten.
use super::*;

#[derive(Clone, Copy)]
struct Reader {
    prefix: &'static str,
    kind: &'static str,
    label: &'static str,
}
const HBASE: Reader = Reader {
    prefix: "agent.hbase.flag.",
    kind: "hbase-status-token",
    label: "HBase",
};
const HBASE_FLAGS: Reader = Reader {
    prefix: "agent.hbase.flags.",
    kind: "hbase-public-flags-token",
    label: "HBase public flags",
};
const ORACLE: Reader = Reader {
    prefix: "agent.oracle.metadata.",
    kind: "oracle-catalog-token",
    label: "Oracle",
};

pub(super) fn reserved(id: &str) -> bool {
    [HBASE, HBASE_FLAGS, ORACLE]
        .iter()
        .any(|r| id.starts_with(r.prefix))
}

pub(super) fn accepts(id: &str, kind: Option<&str>) -> bool {
    [HBASE, HBASE_FLAGS, ORACLE]
        .iter()
        .all(|r| !id.starts_with(r.prefix) || kind == Some(r.kind))
}
impl Reader {
    fn entry(self, digest: &str) -> Result<String, String> {
        if digest.len() != 64
            || !digest
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(ERR_VAULT_NOT_FOUND.into());
        }
        Ok(format!("{}{digest}", self.prefix))
    }
    fn exists(self, vault: &Vault, digest: &str) -> Result<bool, String> {
        let id = self.entry(digest)?;
        vault.with_sensitive_data(OperationKind::ReadData, |inner| {
            if inner.root_key.is_none() {
                return Err(ERR_VAULT_LOCKED.into());
            }
            inner
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM vault_entries WHERE id=?1 AND kind=?2)",
                    rusqlite::params![id, self.kind],
                    |r| r.get(0),
                )
                .map_err(|_| ERR_VAULT_NOT_FOUND.into())
        })
    }
    fn resolve(self, vault: &Vault, digest: &str) -> Result<Zeroizing<String>, String> {
        let name = self.entry(digest)?;
        let mut value = vault
            .resolve_reference(&format!("{VAULT_REF_PREFIX}{name}"), Some(self.kind))?
            .ok_or_else(|| ERR_VAULT_NOT_FOUND.to_string())?;
        if !value.starts_with(&format!("{digest}.")) {
            return Err(ERR_VAULT_NOT_FOUND.into());
        }
        Ok(Zeroizing::new(value.split_off(digest.len() + 1)))
    }
    #[cfg(target_os = "linux")]
    fn bind(
        self,
        vault: &Vault,
        digest: &str,
        token: &str,
        authorize: impl FnOnce(&mut dyn FnMut() -> Result<(), String>) -> Result<(), String>,
    ) -> Result<(), String> {
        let id = self.entry(digest)?;
        let payload = Zeroizing::new(format!("{digest}.{token}"));
        vault.with_sensitive_data(OperationKind::WriteData, |inner| {
            let key = inner
                .root_key
                .as_ref()
                .ok_or_else(|| ERR_VAULT_LOCKED.to_string())?;
            let nonce = crypto::random_nonce();
            let ciphertext =
                crypto::aead_encrypt(key, &nonce, payload.as_bytes()).map_err(|e| e.to_string())?;
            // The owner, original session, task and lease stay held until
            // the non-replacing insert has committed.
            authorize(&mut || {
                db::insert_entry(
                    &inner.conn,
                    &id,
                    &format!("{} · {}", self.label, &digest[..16]),
                    self.kind,
                    &ciphertext,
                    &nonce,
                    Vault::now(),
                )
                .map_err(|_| ERR_VAULT_ENTRY_PROTECTED.to_string())
            })
        })
    }
}
impl Vault {
    pub(crate) fn has_hbase_reader(&self, digest: &str) -> Result<bool, String> {
        HBASE.exists(self, digest)
    }
    pub(crate) fn hbase_reader(&self, digest: &str) -> Result<Zeroizing<String>, String> {
        HBASE.resolve(self, digest)
    }
    #[cfg(target_os = "linux")]
    pub(crate) fn bind_hbase_reader<G>(
        &self,
        digest: &str,
        token: &str,
        authorize: impl FnOnce() -> Option<G>,
    ) -> Result<(), String> {
        if !(43..=128).contains(&token.len())
            || !token
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            return Err(ERR_VAULT_ENTRY_PROTECTED.into());
        }
        HBASE.bind(self, digest, token, |insert| {
            let _guard = authorize().ok_or_else(|| ERR_VAULT_LOCKED.to_string())?;
            insert()
        })
    }

    pub(crate) fn has_oracle_reader(&self, digest: &str) -> Result<bool, String> {
        ORACLE.exists(self, digest)
    }
    pub(crate) fn oracle_reader(&self, digest: &str) -> Result<Zeroizing<String>, String> {
        ORACLE.resolve(self, digest)
    }
    #[cfg(target_os = "linux")]
    pub(crate) fn bind_oracle_reader(
        &self,
        digest: &str,
        token: &str,
        authorize: impl FnOnce(&mut dyn FnMut() -> Result<(), String>) -> Result<(), String>,
    ) -> Result<(), String> {
        if token.len() != 64
            || token.bytes().all(|b| b == b'0')
            || !token
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(ERR_VAULT_ENTRY_PROTECTED.into());
        }
        ORACLE.bind(self, digest, token, authorize)
    }
    pub(crate) fn has_hbase_flags_reader(&self, digest: &str) -> Result<bool, String> {
        HBASE_FLAGS.exists(self, digest)
    }
    pub(crate) fn hbase_flags_reader(&self, digest: &str) -> Result<Zeroizing<String>, String> {
        HBASE_FLAGS.resolve(self, digest)
    }
    #[cfg(target_os = "linux")]
    pub(crate) fn bind_hbase_flags_reader(
        &self,
        digest: &str,
        token: &str,
        authorize: impl FnOnce(&mut dyn FnMut() -> Result<(), String>) -> Result<(), String>,
    ) -> Result<(), String> {
        if token.len() != 64
            || token.bytes().all(|b| b == b'0')
            || !token
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(ERR_VAULT_ENTRY_PROTECTED.into());
        }
        HBASE_FLAGS.bind(self, digest, token, authorize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r1146_reserved_service_tokens_do_not_share_a_resolver_or_kind() {
        let digest = "b".repeat(64);
        for source in [HBASE, HBASE_FLAGS, ORACLE] {
            let entry = source.entry(&digest).unwrap();
            assert!(reserved(&entry));
            assert!(!accepts(&entry, None));
            for reader in [HBASE, HBASE_FLAGS, ORACLE] {
                assert_eq!(
                    accepts(&entry, Some(reader.kind)),
                    source.prefix == reader.prefix
                );
            }
            assert!(!accepts(&entry, Some("db-password")));
        }
    }
    #[test]
    fn r1136_oracle_service_and_legacy_hbase_cell_demands_are_disjoint() {
        let digest = "b".repeat(64);
        let cell = HBASE.entry(&digest).unwrap();
        let oracle = ORACLE.entry(&digest).unwrap();
        assert_eq!(cell, format!("agent.hbase.flag.{digest}"));
        assert_eq!(oracle, format!("agent.oracle.metadata.{digest}"));
        assert!(reserved(&cell) && reserved(&oracle));
        for unknown in [
            None,
            Some("db-password"),
            Some("ssh-password"),
            Some("token"),
        ] {
            assert!(!accepts(&cell, unknown) && !accepts(&oracle, unknown))
        }
        assert!(accepts(&cell, Some("hbase-status-token")));
        assert!(!accepts(&cell, Some("oracle-catalog-token")));
        assert!(!accepts(&oracle, Some("hbase-status-token")));
        assert!(accepts(&oracle, Some("oracle-catalog-token")));
        assert!(accepts("ordinary", None));
        for bad in ["", &"Y".repeat(64), &"9".repeat(65)] {
            assert!(ORACLE.entry(bad).is_err() && HBASE.entry(bad).is_err());
        }
    }
}
