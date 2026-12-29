//! Opposite one-sided observations share neither an approval nor an audit
//! identity. Any surviving half also blocks the older completion paths.
use super::{OrchestrationStore, Result, changed, digest, params};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Side {
    Registration,
    Unregistered,
}

impl Side {
    pub(super) fn policy(self) -> &'static str {
        match self {
            Self::Registration => "worktree.registration.v1",
            Self::Unregistered => "worktree.unregistered.v1",
        }
    }

    pub(super) fn id(self, s: &OrchestrationStore, id: &str) -> Result<String> {
        digest(&(self.policy(), s.generation(), id))
    }

    pub(super) fn key(self, id: &str) -> String {
        match self {
            Self::Registration => format!("artifact.retire.v1.registration.{id}"),
            Self::Unregistered => format!("artifact.retire.v1.unregistered.{id}"),
        }
    }

    #[cfg(unix)]
    pub(super) fn opposite(self) -> Self {
        match self {
            Self::Registration => Self::Unregistered,
            Self::Unregistered => Self::Registration,
        }
    }

    pub(super) fn occupied(self, s: &OrchestrationStore, id: &str) -> Result<bool> {
        s.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1)
                OR EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?2)",
                params![self.key(id), self.id(s, id)?],
                |r| r.get(0),
            )
            .map_err(|_| changed())
    }
}

pub(super) fn registered(s: &OrchestrationStore, id: &str) -> Result<bool> {
    Ok(Side::Registration.occupied(s, id)? || Side::Unregistered.occupied(s, id)?)
}
