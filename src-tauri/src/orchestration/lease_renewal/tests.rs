use super::*;
use crate::orchestration::contract::{CreateRunParams, CreateTaskParams};
use serde_json::json;
use std::{cell::Cell, fs};

struct Fixture {
    host: OrchestrationService,
    file: PublishedLease,
    cli: ProxyLease,
    child: Option<ProxyLease>,
    owner: Owner,
    _root: tempfile::TempDir,
}

impl Fixture {
    fn new(delegate: bool, limit: Option<i64>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let profile = root.path().canonicalize().unwrap();
        let host = OrchestrationService::open_persistent(&profile, "g").unwrap();
        let now = now_ms();
        let mut actions = vec!["worktree:read".to_owned()];
        let (role, principal) = if delegate {
            actions.push("delegate.task".to_owned());
            ("coordinator", PrincipalRole::Coordinator)
        } else {
            ("worker", PrincipalRole::Worker)
        };
        let scope = serde_json::to_string(&actions).unwrap();
        let claim = host
            .commit(|store| {
                let (run, _) = store.create_run(
                    "desktop-human",
                    &CreateRunParams {
                        project_id: "repo".into(),
                        base_ref: "main".into(),
                        lead_agent: "Codex".into(),
                        objective: "long task".into(),
                        policy_ref: None,
                    },
                    now,
                )?;
                store.create_task(
                    &CreateTaskParams {
                        run_id: run,
                        title: "work".into(),
                        agent_id: "Codex".into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        branch: None,
                        spec: json!({"role":role}),
                        requested_scope: actions,
                    },
                    now,
                )?;
                let claim = store.claim_next(now)?.unwrap();
                store.mark_dispatch_active(&claim.dispatch_id, now)?;
                if let Some(max) = limit {
                    assert_eq!(
                        store
                            .conn
                            .execute(
                                "UPDATE grants SET expires_at=?1 WHERE dispatch_id=?2",
                                params![now + DEFAULT_LEASE_TTL_MS + max, claim.dispatch_id],
                            )
                            .unwrap(),
                        1
                    );
                }
                Ok(claim)
            })
            .unwrap();
        let cli = host
            .leases
            .issue(
                format!("{role}:{}", claim.task_id),
                principal,
                host.generation(),
                host.instance_id(),
                Some(claim.run_id.clone()),
                Some(claim.dispatch_id.clone()),
                claim.epoch as u64,
                "cli",
                now,
            )
            .unwrap();
        let child = delegate.then(|| host.leases.issue_delegate(&cli, now).unwrap());
        let owner = Owner::capture(&host, &claim, &cli, "Codex", &scope, None, now).unwrap();
        let file = PublishedLease::publish_pair(
            &profile.join("workers"),
            &claim.dispatch_id,
            &cli.token,
            child.as_ref().map(|lease| lease.token.as_str()),
        )
        .unwrap();
        Self {
            host,
            file,
            cli,
            child,
            owner,
            _root: root,
        }
    }

    fn due(&self) -> i64 {
        self.cli.expires_at_ms - LEAD
    }

    fn authorized(&self, lease: &ProxyLease, now: i64) -> bool {
        self.host
            .leases
            .verify(
                &lease.token,
                self.host.generation(),
                self.host.instance_id(),
                &lease.audience,
                Some(lease.epoch),
                now,
            )
            .is_ok()
    }

    fn extend(&self) -> Result<Option<i64>> {
        self.owner
            .extend(&self.host, &self.file, self.due(), || true)
    }

    fn sql(&self, sql: &str) {
        self.host
            .store_guard()
            .unwrap()
            .conn
            .execute_batch(sql)
            .unwrap();
    }

    fn events(&self, kind: &str) -> Vec<String> {
        let store = self.host.store_guard().unwrap();
        let mut rows = store
            .conn
            .prepare("SELECT projection_json FROM events WHERE event_type=?1")
            .unwrap();
        rows.query_map([kind], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }
}

const EXTENDED: &str = "dispatch.lease_extension_authorized";

#[test]
fn r190_extends_only_the_same_live_worker_within_the_last_minute() {
    let f = Fixture::new(false, None);
    let expires = f.cli.expires_at_ms;
    let first = f.due() + DEFAULT_LEASE_TTL_MS;
    assert_eq!(
        f.owner
            .extend(&f.host, &f.file, f.due() - 1, || true)
            .unwrap(),
        None
    );
    assert_eq!(
        f.owner.extend(&f.host, &f.file, f.due(), || false).unwrap(),
        None
    );
    assert!(f.events(EXTENDED).is_empty());
    assert!(!f.authorized(&f.cli, expires));
    assert_eq!(f.extend().unwrap(), Some(first));
    assert!(f.authorized(&f.cli, expires));
    assert!(!f.authorized(&f.cli, first));
    assert!(f.extend().is_err(), "stale owner cannot advance this slot");
    let events = f.events(EXTENDED);
    assert_eq!(events.len(), 1);
    assert!(!events[0].contains(&f.cli.token));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&events[0]).unwrap(),
        json!({"epoch":f.cli.epoch,"previousExpiresAtMs":expires,
            "authorizedUntilMs":first,"delegate":false})
    );
    let mut current = f.owner.clone();
    current.update_deadline(first);
    assert!(current.time(f.cli.expires_at_ms - DEFAULT_LEASE_TTL_MS) >= f.due());
    let next = current
        .extend(&f.host, &f.file, first - 1, || true)
        .unwrap()
        .unwrap();
    assert_eq!(next, first - 1 + DEFAULT_LEASE_TTL_MS);
    assert!(f.authorized(&f.cli, first));
    assert!(!f.authorized(&f.cli, next));
    assert!(f.file.retire());
}

#[test]
fn r190_grant_caps_every_extension_and_expired_attempts_cannot_revive() {
    let f = Fixture::new(false, Some(10_000));
    let limit = f.cli.expires_at_ms + 10_000;
    assert_eq!(f.extend().unwrap(), Some(limit));
    let mut owner = f.owner.clone();
    owner.expires = limit;
    assert_eq!(
        owner.extend(&f.host, &f.file, limit - 10, || true).unwrap(),
        None
    );
    assert!(owner.extend(&f.host, &f.file, limit, || true).is_err());
    assert!(!f.authorized(&f.cli, limit));
    assert_eq!(f.events(EXTENDED).len(), 1);
    let f = Fixture::new(false, None);
    assert!(
        f.owner
            .extend(&f.host, &f.file, f.cli.expires_at_ms, || true)
            .is_err()
    );
    assert!(f.events(EXTENDED).is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn r190_cli_and_delegate_renew_together_or_neither() {
    let f = Fixture::new(true, None);
    let child = f.child.as_ref().unwrap();
    let bytes = fs::read(f.file.with_extension("delegate.lease")).unwrap();
    let next = f.extend().unwrap().unwrap();
    for lease in [&f.cli, child] {
        assert!(f.authorized(lease, f.cli.expires_at_ms));
        assert!(!f.authorized(lease, next));
    }
    assert!(fs::read(f.file.with_extension("delegate.lease")).unwrap() == bytes);
    assert!(
        f.host
            .leases
            .verify(
                &child.token,
                "g",
                f.host.instance_id(),
                "cli",
                None,
                next - 1
            )
            .is_err()
    );
    for swapped in [true, false] {
        let f = Fixture::new(true, None);
        if swapped {
            fs::write(f.file.with_extension("delegate.lease"), "replacement").unwrap();
        } else {
            f.host.leases.issue_delegate(&f.cli, now_ms()).unwrap();
        }
        assert!(f.extend().is_err());
        assert!(f.events(EXTENDED).is_empty());
        for lease in [&f.cli, f.child.as_ref().unwrap()] {
            assert!(!f.authorized(lease, f.cli.expires_at_ms));
        }
    }
}

#[test]
fn r190_commit_or_ownership_loss_never_publishes_a_lease() {
    let f = Fixture::new(false, None);
    f.sql(
        "CREATE TRIGGER fail_lease BEFORE INSERT ON events
           WHEN NEW.event_type='dispatch.lease_extension_authorized'
           BEGIN SELECT RAISE(ABORT,'audit failed'); END;",
    );
    assert!(f.extend().is_err());
    assert!(f.events(EXTENDED).is_empty());
    assert!(!f.authorized(&f.cli, f.cli.expires_at_ms));
    f.sql("DROP TRIGGER fail_lease");
    let owned = Cell::new(true);
    assert!(
        f.owner
            .extend(&f.host, &f.file, f.due(), || owned.replace(false))
            .is_err()
    );
    assert!(!f.authorized(&f.cli, f.cli.expires_at_ms));
    // Durable authorization is intentionally distinct from successful use.
    assert_eq!(f.events(EXTENDED).len(), 1);
}

#[test]
fn r190_rechecks_grant_scope_issuance_and_vault() {
    for sql in [
        "UPDATE grants SET resource_version='v2'",
        "UPDATE grants SET revoked_at=1",
        "UPDATE tasks SET requested_scope_json='[]'",
        "UPDATE tasks SET role='coordinator'",
    ] {
        let f = Fixture::new(false, None);
        f.sql(sql);
        assert!(f.extend().is_err(), "{sql}");
        assert!(!f.authorized(&f.cli, f.cli.expires_at_ms));
    }
    let f = Fixture::new(false, None);
    f.host.leases.revoke_all();
    assert!(f.extend().is_err());
    let f = Fixture::new(false, None);
    f.host.on_vault_locked(now_ms()).unwrap();
    f.host.on_vault_unlocked();
    assert!(!matches!(f.extend(), Ok(Some(_))));
    assert!(f.events(EXTENDED).is_empty());
    assert!(!f.authorized(&f.cli, f.cli.expires_at_ms));
}

#[test]
fn r190_changed_files_fence_only_the_current_attempt_and_revoke_its_cli() {
    let f = Fixture::new(false, None);
    fs::write(&f.file, "replacement").unwrap();
    assert!(f.extend().is_err());
    f.owner.fence(&f.host).unwrap();
    f.owner.fence(&f.host).unwrap();
    assert_eq!(f.events("dispatch.lease_lost").len(), 1);
    assert!(!f.authorized(&f.cli, f.due()));
    assert!(!f.file.retire());
    assert_eq!(fs::read_to_string(&f.file).unwrap(), "replacement");
    assert!(!f.owner.active(&f.host.store_guard().unwrap()).unwrap());
}

#[test]
fn r190_idle_and_replaced_owners_are_left_untouched() {
    for sql in [
        "UPDATE dispatches SET slot_held=0",
        "UPDATE dispatches SET epoch=epoch+1",
        "UPDATE dispatches SET state='stopping'",
        "UPDATE runs SET state='cancelled'",
    ] {
        let f = Fixture::new(false, None);
        f.sql(sql);
        assert_eq!(f.extend().unwrap(), None);
        f.owner.fence(&f.host).unwrap();
        assert!(f.events("dispatch.lease_lost").is_empty());
        assert!(f.events(EXTENDED).is_empty());
        assert!(f.authorized(&f.cli, f.due()));
        assert!(!f.authorized(&f.cli, f.cli.expires_at_ms));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn r501_resident_answer_requires_the_original_current_issuance_without_extension() {
    for delegate in [true, false] {
        let f = Fixture::new(delegate, None);
        let verify = || {
            f.owner.resident_permission(
                &f.host,
                &*f.host.store_guard().unwrap(),
                &f.owner.claim,
                "Codex",
                &f.file,
            )
        };
        let (_, _, audience) = verify().unwrap();
        assert_eq!(audience.is_some(), delegate);
        assert_eq!(f.owner.expires, f.cli.expires_at_ms);
        let mut changed = f.owner.claim.clone();
        changed.epoch += 1;
        assert!(
            f.owner
                .resident_permission(
                    &f.host,
                    &*f.host.store_guard().unwrap(),
                    &changed,
                    "Codex",
                    &f.file
                )
                .is_err()
        );
        assert!(
            f.owner
                .resident_permission(
                    &f.host,
                    &*f.host.store_guard().unwrap(),
                    &f.owner.claim,
                    "acp",
                    &f.file
                )
                .is_err()
        );
        f.host
            .leases
            .revoke_for_dispatch(&f.owner.claim.dispatch_id);
        assert!(verify().is_err());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn r501_resident_answers_cannot_use_a_replaced_delegate_audience_or_new_vault_epoch() {
    for failure in [
        "cli", "delegate", "vault", "grant", "expired", "stopping", "slot",
    ] {
        let mut f = Fixture::new(true, None);
        match failure {
            "cli" => fs::write(f.file.as_ref(), b"wrong\n").unwrap(),
            "delegate" => fs::write(f.file.with_extension("delegate.lease"), b"wrong\n").unwrap(),
            "vault" => {
                f.host.on_vault_locked(now_ms()).unwrap();
                f.host.on_vault_unlocked();
            }
            "grant" => f
                .host
                .store_guard()
                .unwrap()
                .conn
                .execute_batch("UPDATE grants SET expires_at=1")
                .unwrap(),
            "expired" => f.owner.expires = 1,
            "slot" => {
                f.host.store_guard().unwrap().conn.execute(
                    "INSERT INTO settings(key,value_json,updated_at)VALUES('provider.slot.v1.'||?1,'null',1)",
                    [&f.owner.claim.dispatch_id]
                ).unwrap();
            }
            "stopping" => f
                .host
                .store_guard()
                .unwrap()
                .conn
                .execute_batch("UPDATE dispatches SET state='stopping'")
                .unwrap(),
            _ => unreachable!(),
        }
        let s = f.host.store_guard().unwrap();
        assert!(
            f.owner
                .resident_permission(&f.host, &s, &f.owner.claim, "Codex", &f.file)
                .is_err(),
            "{failure}"
        );
    }
}
