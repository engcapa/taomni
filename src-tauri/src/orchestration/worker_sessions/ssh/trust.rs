//! A presented host identity that does not match the pinned key revokes
//! all reviews of that host and port, even across different SSH operations.
//! Fresh explicit acknowledgement is required before another connection.
//! No observed key is learned or substituted automatically.
use super::super::{OrchestrationStore, Result, Review, catalog::Target, denied, now_ms};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Incident {
    id: Uuid,
    blocked: bool,
}

#[derive(Clone, Debug)]
pub(in crate::orchestration::worker_sessions) struct Trust {
    key: String,
    incident: Option<Incident>,
}

fn load(s: &OrchestrationStore, key: &str) -> Result<Option<Incident>> {
    let raw: Option<String> = s
        .conn
        .query_row("SELECT value_json FROM settings WHERE key=?1", [key], |r| {
            r.get(0)
        })
        .optional()
        .map_err(|_| denied())?;
    raw.map(|v| serde_json::from_str::<Incident>(&v).map_err(|_| denied()))
        .transpose()
}

impl Trust {
    pub(in crate::orchestration::worker_sessions) fn read(
        s: &OrchestrationStore,
        t: &Target,
    ) -> Result<Self> {
        if !t.engine.remote() || t.ssh.is_none() {
            return Err(denied());
        }
        let host = hex::encode(Sha256::digest(format!(
            "{}:{}",
            t.host.to_ascii_lowercase(),
            t.port
        )));
        let key = format!("worker.ssh.identity.v1.{host}");
        Ok(Self {
            incident: load(s, &key)?,
            key,
        })
    }
    pub(in crate::orchestration::worker_sessions) fn blocked(&self) -> bool {
        self.incident.as_ref().is_some_and(|v| v.blocked)
    }
    pub(in crate::orchestration::worker_sessions) fn verify(
        &self,
        s: &OrchestrationStore,
    ) -> Result<()> {
        let current = load(s, &self.key)?;
        // A successful operation clears its own incident, retaining the
        // revision so approvals predating that incident stay invalid.
        if current.as_ref().map(|v| v.id) != self.incident.as_ref().map(|v| v.id)
            || (current.as_ref().is_some_and(|v| v.blocked) && !self.blocked())
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(in crate::orchestration::worker_sessions) fn success(
        &self,
        s: &OrchestrationStore,
    ) -> Result<()> {
        self.verify(s)?;
        if let Some(old) = &self.incident
            && old.blocked
        {
            self.save(
                s,
                &Incident {
                    id: old.id,
                    blocked: false,
                },
            )?;
        }
        Ok(())
    }

    fn save(&self, s: &OrchestrationStore, value: &Incident) -> Result<()> {
        s.conn.execute("INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)
            ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
            params![self.key,serde_json::to_string(value).map_err(|_|denied())?,now_ms()])
            .map_err(|_|denied())?;
        Ok(())
    }

    pub(super) fn mismatch(&self, review: &Review) {
        let Some(owner) = review.owner.upgrade() else {
            return;
        };
        let result = owner.commit(|s| {
            if s.generation() != review.access.generation {
                return Err(denied());
            }
            let next = Incident {
                id: Uuid::new_v4(),
                blocked: true,
            };
            self.save(s, &next)?;
            s.append_event(
                Some(&review.access.run),
                &review.access.dispatch,
                review.access.epoch,
                "domain.session.host_changed",
                &serde_json::json!({"action":review.access.scope.action()}),
                now_ms(),
            )
            .map_err(|_| denied())?;
            Ok(())
        });
        if result.is_err() {
            owner.worker_sessions.revoke();
        }
    }
}
