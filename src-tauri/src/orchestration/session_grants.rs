//! A desktop user can release a verified Redis server version once to an active Worker.
//! The worker never receives a connection handle, a reusable token, or general access.
use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, PrincipalRole};
use super::store::OrchestrationStore;
use serde_json::{Value, json};
use std::collections::HashMap;

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.sessionBindingRequired",
    )
}

pub(super) struct VersionGrant {
    session: String,
    epoch: u64,
    vault: u64,
    expires: i64,
    version: String,
}
#[derive(Default)]
pub(super) struct Grants {
    pending: HashMap<String, VersionGrant>,
    consumed: HashMap<String, i64>,
}
impl Grants {
    pub(super) fn grant(
        &mut self,
        store: &OrchestrationStore,
        p: &Value,
        result: &Value,
        request: &str,
        vault: u64,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let dispatch = p["grantDispatchId"].as_str().ok_or_else(denied)?;
        let session = p["targetSessionId"].as_str().ok_or_else(denied)?;
        let run = p["grantRunId"].as_str().ok_or_else(denied)?;
        let version = result["version"].as_str().ok_or_else(denied)?;
        if p["action"] != "redis.info_readonly"
            || result["engine"] != "redis"
            || version.is_empty()
            || version.len() > 32
            || !version.bytes().all(|c| c.is_ascii_digit() || c == b'.')
        {
            return Err(denied());
        }
        let epoch: i64 = store
            .conn
            .query_row(
                "SELECT d.epoch FROM dispatches d JOIN tasks t
            ON t.id=d.task_id AND t.active_dispatch_id=d.id JOIN runs r ON r.id=t.run_id
            WHERE d.id=?1 AND t.run_id=?2 AND t.role!='coordinator' AND d.state='active'
            AND r.state='active' AND d.fenced_at IS NULL",
                [dispatch, run],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        self.pending
            .retain(|_, g| g.expires > now && g.vault == vault);
        self.consumed.retain(|_, expiry| *expiry > now);
        if self.consumed.contains_key(request) || self.consumed.len() >= 1024 {
            return Err(denied());
        }
        self.consumed.insert(request.into(), now + 300_000);
        self.pending.insert(
            dispatch.into(),
            VersionGrant {
                session: session.into(),
                epoch: u64::try_from(epoch).map_err(|_| denied())?,
                vault,
                expires: now + 60_000,
                version: version.into(),
            },
        );
        Ok(())
    }
    pub(super) fn take(
        &mut self,
        person: &AuthenticatedPrincipal,
        p: &Value,
        vault: u64,
        now: i64,
    ) -> Result<Value, OrchestrationError> {
        let dispatch = person.dispatch_id.as_deref().ok_or_else(denied)?;
        let grant = self.pending.get(dispatch).ok_or_else(denied)?;
        if person.role != PrincipalRole::Worker
            || person.epoch != Some(grant.epoch)
            || p["targetSessionId"] != grant.session
            || p["action"] != "redis.info_readonly"
            || p["engine"] != "redis"
            || p.get("sql").is_some()
            || grant.vault != vault
            || now >= grant.expires
        {
            return Err(denied());
        }
        let grant = self.pending.remove(dispatch).ok_or_else(denied)?;
        Ok(json!({"engine":"redis","version":grant.version,"source":"desktop-approved-snapshot"}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_binds_epoch_vault_target_expiry_and_is_single_use() {
        let mut actor = AuthenticatedPrincipal::desktop_human("main", 0);
        actor.role = PrincipalRole::Worker;
        actor.epoch = Some(3);
        actor.dispatch_id = Some("d".into());
        let mut grants = Grants::default();
        grants.pending.insert(
            "d".into(),
            VersionGrant {
                session: "s".into(),
                epoch: 2,
                vault: 4,
                expires: 20,
                version: "7.1".into(),
            },
        );
        let mut params =
            json!({"action":"redis.info_readonly","targetSessionId":"s","engine":"redis"});
        assert!(grants.take(&actor, &params, 4, 1).is_err());
        actor.epoch = Some(2);
        assert!(grants.take(&actor, &params, 5, 1).is_err());
        assert!(grants.take(&actor, &params, 4, 20).is_err());
        params["targetSessionId"] = json!("other");
        assert!(grants.take(&actor, &params, 4, 1).is_err());
        params["targetSessionId"] = json!("s");
        assert_eq!(
            grants.take(&actor, &params, 4, 1).unwrap()["version"],
            "7.1"
        );
        assert!(grants.take(&actor, &params, 4, 1).is_err());
    }
}
