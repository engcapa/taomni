//! Couple the plan, destination, protocol and persisted receipt. Two
//! different projections on one engine still require separate approvals.
use super::{Failure, Projection, Review};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Engine {
    Postgresql,
    Mysql,
    Redis,
    Ssh,
    Sftp,
}

impl Engine {
    pub(super) fn remote(self) -> bool {
        matches!(self, Self::Ssh | Self::Sftp)
    }
    pub(super) fn session_type(self) -> &'static str {
        match self {
            Self::Postgresql => "PostgreSQL",
            Self::Mysql => "MySQL",
            Self::Redis => "Redis",
            Self::Ssh => "SSH",
            Self::Sftp => "SFTP",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    PostgresColumns,
    MysqlColumns,
    RedisKeys,
    RedisFlag,
    SshRevision,
    SftpVerify,
    Build,
    Test,
}

impl Scope {
    pub(super) fn workspace(self) -> bool {
        matches!(self, Self::Build | Self::Test)
    }
    pub(super) fn command(self) -> &'static str {
        if self.workspace() {
            super::workspace::COMMAND
        } else if matches!(self, Self::SshRevision | Self::SftpVerify) {
            super::REMOTE
        } else {
            super::COMMAND
        }
    }
    pub(super) fn from_action(action: &str) -> Option<Self> {
        match action {
            super::workspace::BUILD => Some(Self::Build),
            super::workspace::TEST => Some(Self::Test),
            super::ACTION => Some(Self::PostgresColumns),
            super::MYSQL => Some(Self::MysqlColumns),
            super::REVISION => Some(Self::SshRevision),
            super::SFTP_VERIFY => Some(Self::SftpVerify),
            super::REDIS_KEYS => Some(Self::RedisKeys),
            super::REDIS_GET => Some(Self::RedisFlag),
            _ => None,
        }
    }
    pub(super) fn action(self) -> &'static str {
        match self {
            Self::Build => super::workspace::BUILD,
            Self::Test => super::workspace::TEST,
            Self::PostgresColumns => super::ACTION,
            Self::MysqlColumns => super::MYSQL,
            Self::RedisKeys => super::REDIS_KEYS,
            Self::SshRevision => super::REVISION,
            Self::SftpVerify => super::SFTP_VERIFY,
            Self::RedisFlag => super::REDIS_GET,
        }
    }
    pub(super) fn destination(self) -> &'static str {
        match self {
            Self::Build | Self::Test => "local:execution",
            Self::PostgresColumns => "session:postgresql",
            Self::MysqlColumns => "session:mysql",
            Self::RedisKeys | Self::RedisFlag => "session:redis",
            Self::SshRevision => "session:ssh",
            Self::SftpVerify => "session:sftp",
        }
    }
    pub(super) fn policy(self) -> &'static str {
        match self {
            Self::Build => "worker.workspace.build.v1",
            Self::Test => "worker.workspace.test.v1",
            Self::PostgresColumns => "worker.session.postgres.v1",
            Self::MysqlColumns => "worker.session.mysql.v1",
            Self::RedisKeys => "worker.session.redis.keys.v1",
            Self::RedisFlag => "worker.session.redis.flag.v1",
            Self::SshRevision => "worker.session.ssh.revision.v1",
            Self::SftpVerify => "worker.session.sftp.verify.v1",
        }
    }
}

pub(super) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> std::result::Result<Projection, Failure> {
    if review.access.scope != review.resource.scope() {
        return Err(Failure::Revoked);
    }
    match review.access.scope {
        Scope::SshRevision | Scope::SftpVerify => super::ssh::read(review, stop).await,
        Scope::Build | Scope::Test => super::workspace::run(review, stop).await,
        Scope::PostgresColumns => super::postgres::read(review, stop).await,
        #[cfg(target_os = "linux")]
        Scope::MysqlColumns => super::mysql::read(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Scope::MysqlColumns => Err(Failure::Revoked),
        Scope::RedisKeys | Scope::RedisFlag => super::redis::read(review, stop).await,
    }
}
