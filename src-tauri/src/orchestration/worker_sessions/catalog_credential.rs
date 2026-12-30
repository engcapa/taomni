//! Resolve only the credential kind bound to this captured source.
use super::{Engine, Result, Source, Zeroizing, denied};
impl Source {
    pub(in crate::orchestration::worker_sessions) fn credential(
        &self,
    ) -> Result<Zeroizing<String>> {
        self.check()?;
        let vault = self.vault.upgrade().ok_or_else(denied)?;
        if matches!(self.target.engine, Engine::Hbase | Engine::Oracle) {
            if self.needs_reader {
                return Err(denied());
            }
            let token = match self.target.engine {
                Engine::Oracle => vault.oracle_reader(&self.target.digest()),
                Engine::Hbase if self.target.hbase_flags.is_some() => {
                    vault.hbase_flags_reader(&self.target.digest())
                }
                Engine::Hbase => vault.hbase_reader(&self.target.digest()),
                _ => return Err(denied()),
            }
            .map_err(|_| denied())?;
            self.check()?;
            return Ok(token);
        }
        let value = vault
            .resolve_for_kind(
                &self.target.reference(),
                match self.target.engine {
                    Engine::Ssh | Engine::Sftp => "ssh-password",
                    Engine::S3 => "s3-secret-key",
                    Engine::Azure => "azure-bearer",
                    Engine::Hbase | Engine::Oracle => return Err(denied()),
                    _ => "db-password",
                },
            )
            .map_err(|_| denied())?
            .filter(|v| !v.is_empty() && v.len() <= 4096 && !v.contains('\0'))
            .ok_or_else(denied)?;
        self.check()?;
        Ok(value)
    }
}
