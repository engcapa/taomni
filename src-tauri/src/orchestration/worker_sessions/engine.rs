//! Keep the requested action, destination and persisted receipt coupled.
//! Never infer the protocol from a renderer-supplied target or a port.
use super::{Failure, Projection, Review};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Engine {
    Postgresql,
    Mysql,
}

impl Engine {
    pub(super) fn from_action(action: &str) -> Option<Self> {
        match action {
            super::ACTION => Some(Self::Postgresql),
            super::MYSQL => Some(Self::Mysql),
            _ => None,
        }
    }
    pub(super) fn action(self) -> &'static str {
        match self {
            Self::Postgresql => super::ACTION,
            Self::Mysql => super::MYSQL,
        }
    }
    pub(super) fn destination(self) -> &'static str {
        match self {
            Self::Postgresql => "session:postgresql",
            Self::Mysql => "session:mysql",
        }
    }
    pub(super) fn policy(self) -> &'static str {
        match self {
            Self::Postgresql => "worker.session.postgres.v1",
            Self::Mysql => "worker.session.mysql.v1",
        }
    }
    pub(super) fn session_type(self) -> &'static str {
        match self {
            Self::Postgresql => "PostgreSQL",
            Self::Mysql => "MySQL",
        }
    }
}

pub(super) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> std::result::Result<Projection, Failure> {
    if review.access.engine != review.source.target.engine {
        return Err(Failure::Revoked);
    }
    match review.access.engine {
        Engine::Postgresql => super::postgres::read(review, stop).await,
        #[cfg(target_os = "linux")]
        Engine::Mysql => super::mysql::read(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Engine::Mysql => Err(Failure::Revoked),
    }
}
