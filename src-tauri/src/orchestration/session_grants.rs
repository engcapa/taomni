//! A desktop user can release a verified Redis server version once to an active Worker.
//! The worker never receives a connection handle, a reusable token, or general access.
use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, PrincipalRole};
use super::service::OrchestrationService;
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

#[derive(Clone)]
pub(super) struct VersionGrant {
    session: String,
    run: String,
    task: String,
    epoch: u64,
    vault: u64,
    expires: i64,
    version: String,
}
#[derive(Clone, Default)]
pub(super) struct Grants {
    pending: HashMap<String, VersionGrant>,
    consumed: HashMap<String, i64>,
}

impl OrchestrationService {
    /// Serialize the ephemeral permission state with its durable audit transaction.
    /// Neither issuing a grant nor returning its protected result may survive a
    /// failed SQLite commit. Revocation is intentionally asymmetric: losing its
    /// audit receipt must not restore a permission that the user has withdrawn.
    /// Keep this lock outside the store writer; never hold it during remote I/O.
    pub(super) fn commit_session_grant_state<T>(
        &self,
        vault: u64,
        revocation: bool,
        update: impl FnOnce(&mut OrchestrationStore, &mut Grants) -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        let mut current = self.session_grants.lock().map_err(|_| denied())?;
        let valid = || !self.is_vault_locked() && !self.is_frozen() && self.vault_epoch() == vault;
        if !valid() {
            return Err(denied());
        }
        let mut staged = current.clone();
        let result = self.commit(|store| {
            if !valid() {
                return Err(denied());
            }
            update(store, &mut staged)
        });
        if !valid() {
            current.clear();
            return Err(denied());
        }
        if result.is_ok() || revocation {
            *current = staged;
        }
        result
    }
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
        let (epoch, task): (i64, String) = store
            .conn
            .query_row(
                "SELECT d.epoch,t.id FROM dispatches d JOIN tasks t
            ON t.id=d.task_id AND t.active_dispatch_id=d.id JOIN runs r ON r.id=t.run_id
            WHERE d.id=?1 AND t.run_id=?2 AND t.role!='coordinator' AND d.state='active'
            AND r.state='active' AND d.fenced_at IS NULL",
                [dispatch, run],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| denied())?;
        let epoch = u64::try_from(epoch).map_err(|_| denied())?;
        let worker = AuthenticatedPrincipal {
            subject: format!("worker:{task}"),
            role: PrincipalRole::Worker,
            channel: "cli".into(),
            device_id: None,
            run_id: Some(run.into()),
            dispatch_id: Some(dispatch.into()),
            epoch: Some(epoch),
            audience: "cli".into(),
            authenticated_at_ms: now,
        };
        let expires = authorize_version(store, &worker, vault, now)?;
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
                run: run.into(),
                task,
                epoch,
                vault,
                expires: expires.min(now + 60_000),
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
            || person.run_id.as_deref() != Some(grant.run.as_str())
            || person.subject != format!("worker:{}", grant.task)
            || p["targetSessionId"] != grant.session
            || p["action"] != "redis.info_readonly"
            || p["engine"] != "redis"
            || p.as_object().is_none_or(|p| {
                p.keys()
                    .any(|k| !matches!(k.as_str(), "action" | "targetSessionId" | "engine"))
            })
            || grant.vault != vault
            || now >= grant.expires
        {
            return Err(denied());
        }
        let grant = self.pending.remove(dispatch).ok_or_else(denied)?;
        Ok(json!({"engine":"redis","version":grant.version,"source":"desktop-approved-snapshot"}))
    }
    /// Only authenticated main-window calls reach this method. Revocation is
    /// scoped to one run, dispatch and target; a different tab doesn't revoke
    /// or reveal the identity of an unrelated grant.
    pub(super) fn status_or_revoke(
        &mut self,
        store: &OrchestrationStore,
        params: &Value,
        vault: u64,
        now: i64,
        revoke: bool,
    ) -> Result<Value, OrchestrationError> {
        let did = params["grantDispatchId"].as_str().ok_or_else(denied)?;
        let run = params["grantRunId"].as_str().ok_or_else(denied)?;
        let session = params["targetSessionId"].as_str().ok_or_else(denied)?;
        let exists = self
            .pending
            .get(did)
            .is_some_and(|g| g.run == run && g.session == session);
        if revoke {
            if exists {
                self.pending.remove(did);
            }
            return Ok(json!({"revoked":exists,"pending":false}));
        }
        let pending = self.pending.get(did).filter(|g| {
            let worker = AuthenticatedPrincipal {
                subject: format!("worker:{}", g.task),
                role: PrincipalRole::Worker,
                channel: "cli".into(),
                device_id: None,
                run_id: Some(g.run.clone()),
                dispatch_id: Some(did.into()),
                epoch: Some(g.epoch),
                audience: "cli".into(),
                authenticated_at_ms: now,
            };
            exists
                && g.vault == vault
                && g.expires > now
                && authorize_version(store, &worker, vault, now).is_ok()
        });
        Ok(json!({"pending":pending.is_some(),"expiresAtMs":pending.map(|g|g.expires)}))
    }

    pub(super) fn clear(&mut self) {
        self.pending.clear();
    }
}

pub(super) fn authorize_version(
    store: &OrchestrationStore,
    worker: &AuthenticatedPrincipal,
    vault: u64,
    now: i64,
) -> Result<i64, OrchestrationError> {
    let (scope, _) = super::domain_auth::resolve_caller_grant_and_root(
        store,
        worker,
        "redis.info_readonly",
        None,
        vault,
        false,
        now,
    )?;
    scope.authorize(
        "redis.info_readonly",
        &[super::policy::SensitivityLabel::Public],
        "local:workspace",
        vault,
        now,
        None,
    )?;
    Ok(scope.expires_at_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_audit_never_releases_a_grant_and_revocation_stays_fail_closed() {
        use super::super::contract::{ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest};
        use super::super::store::now_ms;
        let svc = OrchestrationService::open_in_memory("grant-audit").unwrap();
        let vault = svc.vault_epoch();
        let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let request = |id: &str, command: &str, params| {
            svc.execute(
                &human,
                OrchestrationRequest {
                    protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                    request_id: id.into(),
                    command: command.into(),
                    params,
                },
            )
        };
        let scope = json!(["worktree:read", "redis.info_readonly"]);
        let plan = request(
            "p",
            "run.plan",
            json!({
                "projectId":"fixture","baseRef":"main","objective":"audit","leadAgent":"Codex","requestedScope":scope
            }),
        );
        assert!(plan.ok, "{plan:?}");
        let run = plan.result.unwrap()["runId"].clone();
        assert!(!request("implicit", "run.approve", json!({"runId":run})).ok);
        assert!(svc.commit(|s| s.claim_next(now_ms())).unwrap().is_none());
        let approved = request(
            "explicit",
            "run.approve",
            json!({"runId":run,"approvedScope":scope}),
        );
        assert!(approved.ok, "{approved:?}");
        let now = now_ms();
        let claim = svc
            .commit(|s| {
                let claim = s.claim_next(now)?.expect("worker dispatch");
                s.mark_dispatch_active(&claim.dispatch_id, now)?;
                Ok(claim)
            })
            .unwrap();
        let params = json!({"action":"redis.info_readonly","engine":"redis","targetSessionId":"session",
            "grantDispatchId":claim.dispatch_id,"grantRunId":claim.run_id,"humanConfirmed":true});
        let publish = |request: &str| {
            svc.commit_session_grant_state(vault, false, |store, grants| {
                // A version projection supplied by the trusted read stage; no Redis
                // server or real credential is needed for the audit failure test.
                grants.grant(
                    store,
                    &params,
                    &json!({"engine":"redis","version":"7.1"}),
                    request,
                    vault,
                    now,
                )?;
                store
                    .append_event(
                        Some(&claim.run_id),
                        "human:main",
                        1,
                        "domain.session.read",
                        &json!({}),
                        now,
                    )
                    .map_err(|e| super::super::scheduler::store_msg_err(&e))
            })
        };
        let inject_failure = || {
            svc.with_store(|s| {
                s.conn
                    .execute_batch(
                        "CREATE TEMP TRIGGER reject_session_audit BEFORE INSERT ON events
             WHEN NEW.event_type LIKE 'domain.session.%'
             BEGIN SELECT RAISE(ABORT,'test audit failure'); END;",
                    )
                    .map_err(|e| e.to_string())
            })
            .unwrap()
        };
        let restore_audit = || {
            svc.with_store(|s| {
                s.conn
                    .execute_batch("DROP TRIGGER reject_session_audit")
                    .map_err(|e| e.to_string())
            })
            .unwrap()
        };

        inject_failure();
        assert!(publish("grant-1").is_err());
        assert!(svc.session_grants.lock().unwrap().pending.is_empty());
        restore_audit();
        // The failed transaction did not consume the request ID.
        publish("grant-1").unwrap();

        let worker = AuthenticatedPrincipal {
            subject: format!("worker:{}", claim.task_id),
            role: PrincipalRole::Worker,
            channel: "cli".into(),
            device_id: None,
            run_id: Some(claim.run_id.clone()),
            dispatch_id: Some(claim.dispatch_id.clone()),
            epoch: Some(claim.epoch as u64),
            audience: "cli".into(),
            authenticated_at_ms: now,
        };
        let req = |id: &str, params| OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: id.into(),
            command: "domain.execute".into(),
            params,
        };
        let read = req(
            "read",
            json!({"action":"redis.info_readonly","engine":"redis","targetSessionId":"session"}),
        );
        inject_failure();
        let failed = svc.execute(&worker, read.clone());
        assert!(!failed.ok && failed.result.is_none());
        assert!(
            svc.session_grants
                .lock()
                .unwrap()
                .pending
                .contains_key(&claim.dispatch_id)
        );
        restore_audit();
        assert_eq!(
            svc.execute(&worker, read.clone()).result.unwrap()["version"],
            "7.1"
        );
        assert!(!svc.execute(&worker, read.clone()).ok);

        publish("grant-2").unwrap();
        inject_failure();
        let human = AuthenticatedPrincipal::desktop_human("main", now);
        let mut revoke = params.clone();
        revoke["action"] = json!("session.grant.revoke");
        let reply = svc.execute(&human, req("revoke", revoke));
        assert!(!reply.ok, "audit failure must not return a success receipt");
        assert!(svc.session_grants.lock().unwrap().pending.is_empty());
        restore_audit();
        assert!(!svc.execute(&worker, read).ok);
        let events = svc
            .with_store(|s| {
                s.conn
                    .query_row(
                        "SELECT COUNT(*) FROM events WHERE event_type LIKE 'domain.session.%'",
                        [],
                        |r| r.get::<_, i64>(0),
                    )
                    .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(events, 3);
    }
    #[test]
    fn revoke_requires_same_run_and_target_and_clears_one_time_snapshot() {
        let store = OrchestrationStore::open_in_memory("g").unwrap();
        let mut grants = Grants::default();
        grants.pending.insert(
            "d".into(),
            VersionGrant {
                session: "s".into(),
                run: "r".into(),
                task: "t".into(),
                epoch: 2,
                vault: 4,
                expires: 20,
                version: "7.1".into(),
            },
        );
        let mut p = json!({"grantDispatchId":"d","grantRunId":"other","targetSessionId":"s"});
        assert_eq!(
            grants.status_or_revoke(&store, &p, 4, 1, true).unwrap()["revoked"],
            false
        );
        p["grantRunId"] = json!("r");
        p["targetSessionId"] = json!("other");
        assert_eq!(
            grants.status_or_revoke(&store, &p, 4, 1, true).unwrap()["revoked"],
            false
        );
        p["targetSessionId"] = json!("s");
        assert_eq!(
            grants.status_or_revoke(&store, &p, 4, 1, true).unwrap()["revoked"],
            true
        );
        assert!(grants.pending.is_empty());
        assert_eq!(
            grants.status_or_revoke(&store, &p, 4, 1, true).unwrap()["revoked"],
            false
        );
    }

    #[test]
    fn release_binds_epoch_vault_target_expiry_and_is_single_use() {
        let mut actor = AuthenticatedPrincipal::desktop_human("main", 0);
        actor.role = PrincipalRole::Worker;
        actor.epoch = Some(3);
        actor.run_id = Some("r".into());
        actor.subject = "worker:t".into();
        actor.dispatch_id = Some("d".into());
        let mut grants = Grants::default();
        grants.pending.insert(
            "d".into(),
            VersionGrant {
                session: "s".into(),
                run: "r".into(),
                task: "t".into(),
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
        actor.run_id = Some("other".into());
        assert!(grants.take(&actor, &params, 4, 1).is_err());
        actor.run_id = Some("r".into());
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
