//! Store only the credential kind understood by the captured test source.
use super::*;
pub(super) fn install(vault: &Vault, source: &catalog::Target, password: &str) {
    if source.engine == Engine::Oracle {
        if !password.is_empty() {
            vault
                .bind_oracle_reader(&source.digest(), password, |insert| insert())
                .unwrap();
        }
    } else if source.hbase_flags.is_some() {
        if !password.is_empty() {
            vault
                .bind_hbase_flags_reader(&source.digest(), password, |insert| insert())
                .unwrap();
        }
    } else if source.engine == Engine::Hbase {
        if !password.is_empty() {
            vault
                .bind_hbase_reader(&source.digest(), password, || Some(()))
                .unwrap();
        }
    } else {
        vault
            .put_fixed(
                CREDENTIAL,
                match source.engine {
                    Engine::Ssh | Engine::Sftp => "ssh-password",
                    Engine::S3 => "s3-secret-key",
                    Engine::Azure => "azure-bearer",
                    _ => "db-password",
                },
                "session",
                password,
            )
            .unwrap();
    }
}
