//! Existing MySQL 8 pins. MariaDB has a separate registration contract.
use super::{host, uuid};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in super::super) struct MysqlPin {
    pub account_host: String,
    pub server_uuid: String,
    pub server_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_sha256: Option<String>,
}
impl MysqlPin {
    pub(super) fn valid(&self) -> bool {
        host(&self.account_host)
            && uuid(&self.server_uuid)
            && (self.server_version.starts_with("8.0.") || self.server_version.starts_with("8.4."))
            && self
                .server_version
                .as_bytes()
                .get(4)
                .is_some_and(u8::is_ascii_digit)
            && self.server_version.len() <= 96
            && self
                .server_version
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+' | b'_'))
            && !self.server_version.to_ascii_lowercase().contains("mariadb")
            && self.root_sha256.as_deref().is_none_or(|v| {
                v.len() == 64
                    && v.bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            })
    }
}
