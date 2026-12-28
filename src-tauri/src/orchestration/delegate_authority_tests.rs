use super::*;
use crate::orchestration::{
    contract::{
        CreateRunParams, CreateTaskParams, ORCHESTRATION_PROTOCOL_V1, OrchestrationResponse,
    },
    ipc::{ProxyLeaseRegistry, cli_pairing, handle_ipc_envelope},
    service::OrchestrationService,
    supervisor::SupervisorConfig,
    worker_authority,
};
use std::sync::Arc;

const SCOPE: &str = r#"["worktree:read","delegate.task"]"#;

#[test]
fn r125_delegate_leases_cannot_extend_lifetime_or_change_principal_and_revoke_together() {
    let leases = ProxyLeaseRegistry::default();
    let issue = |role| {
        leases
            .issue(
                "coordinator:p",
                role,
                "g",
                "i",
                Some("r".into()),
                Some("d".into()),
                1,
                "cli",
                100,
            )
            .unwrap()
    };
    let primary = issue(PrincipalRole::Coordinator);
    let delegate = leases
        .issue_delegate(&primary, primary.expires_at_ms - 1)
        .unwrap();
    assert_ne!(delegate.token, primary.token);
    assert_eq!(delegate.expires_at_ms, primary.expires_at_ms);
    assert_eq!(delegate.audience, AUDIENCE);
    assert!(
        leases
            .issue_delegate(&primary, primary.expires_at_ms)
            .is_err()
    );
    assert!(leases.issue_delegate(&delegate, 110).is_err());
    assert!(
        leases
            .issue_delegate(&issue(PrincipalRole::Worker), 110)
            .is_err()
    );
    let mut altered = primary.clone();
    altered.run_id = Some("other".into());
    assert!(leases.issue_delegate(&altered, 110).is_err());
    for (token, audience) in [(&primary.token, "cli"), (&delegate.token, AUDIENCE)] {
        let other = if audience == "cli" { AUDIENCE } else { "cli" };
        assert!(
            leases
                .verify(token, "g", "i", audience, Some(1), 120)
                .is_ok()
        );
        assert!(leases.verify(token, "g", "i", other, Some(1), 120).is_err());
        assert!(
            leases
                .verify(token, "g", "i", audience, Some(2), 120)
                .is_err()
        );
    }
    leases.revoke_for_dispatch_epoch("d", "r", 1);
    assert!(leases.issue_delegate(&primary, 130).is_err());
    assert!(
        leases
            .verify(&delegate.token, "g", "i", AUDIENCE, Some(1), 130)
            .is_err()
    );
}

struct Fixture {
    _temp: tempfile::TempDir,
    service: Arc<OrchestrationService>,
    source: ProxyLease,
    delegate: String,
    envelope: Value,
    scope: String,
}

impl Fixture {
    fn new(agent: &str) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let service = Arc::new(OrchestrationService::open_persistent(temp.path(), "g").unwrap());
        let now = now_ms();
        let claim = service
            .commit(|s| {
                let (run, _) = s.create_run(
                    "desktop-human",
                    &CreateRunParams {
                        project_id: "repo".into(),
                        base_ref: "main".into(),
                        objective: "review".into(),
                        lead_agent: agent.into(),
                        policy_ref: None,
                    },
                    now,
                )?;
                s.set_budget_policy(&format!("run:{run}"), 200, None, now)?;
                s.create_task(
                    &CreateTaskParams {
                        run_id: run,
                        title: "read".into(),
                        agent_id: agent.into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        spec: json!({"role":"coordinator","strictBudget":true,
                    "turnMode":"reserve","estimatedTurnNano":"80"}),
                        requested_scope: serde_json::from_str(SCOPE).unwrap(),
                        branch: None,
                    },
                    now,
                )?;
                let claim = s.claim_next(now)?.unwrap();
                s.mark_dispatch_active(&claim.dispatch_id, now)?;
                Ok(claim)
            })
            .unwrap();
        let source = service
            .leases
            .issue(
                format!("coordinator:{}", claim.task_id),
                PrincipalRole::Coordinator,
                "g",
                service.instance_id(),
                Some(claim.run_id.clone()),
                Some(claim.dispatch_id.clone()),
                claim.epoch as u64,
                "cli",
                now,
            )
            .unwrap();
        let runtime = OrchestrationSupervisor::new(
            service.clone(),
            SupervisorConfig {
                claude_binary: String::new(),
                cli_binary: Some(std::env::current_exe().unwrap().canonicalize().unwrap()),
                proxy_url: None,
                default_repo_root: None,
                worktree_base_dir: temp.path().join("worktrees"),
            },
        );
        let file = publish(&runtime, &source, agent, SCOPE).unwrap();
        let primary = worker_authority::lease_token(&file).unwrap();
        let delegate = worker_authority::lease_token(&file.with_extension("delegate.lease"))
            .unwrap()
            .trim()
            .to_string();
        assert_eq!(primary.trim(), source.token);
        assert_ne!(primary.trim(), delegate);
        let envelope = json!({
            "handshake":{"protocol":ORCHESTRATION_PROTOCOL_V1,"generation":"g","instanceId":service.instance_id(),
                "leaseToken":delegate,"capabilities":[AUDIENCE,cli_pairing()]},
            "request":{"requestId":"a".repeat(64),"command":"domain.execute","protocol":ORCHESTRATION_PROTOCOL_V1,
                "params":{"action":"delegate.task","runId":claim.run_id,"parentTaskId":claim.task_id,"agentId":agent,
                    "title":"inspect","spec":{"objective":"inspect"},"requestedScope":["worktree:read"],"strictBudget":true}}
        });
        Self {
            _temp: temp,
            service,
            source,
            delegate,
            envelope,
            scope: format!("run:{}", claim.run_id),
        }
    }

    fn invoke(&self, data: &Value) -> OrchestrationResponse {
        handle_ipc_envelope(&self.service, &self.service.leases, data, "cli")
    }
    fn count_and_budget(&self) -> (i64, String) {
        let s = self.service.store_guard().unwrap();
        let count = s
            .conn
            .query_row(
                "SELECT COUNT(*) FROM tasks WHERE parent_task_id IS NOT NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        (
            count,
            s.query_budget_status(&self.scope).unwrap().reserved_nano,
        )
    }
}

#[test]
fn r125_strict_delegate_allows_one_bound_read_only_child_and_rechecks_receipt() {
    for agent in ["Codex", "Claude Code", "ACP · Gemini"] {
        let f = Fixture::new(agent);
        assert_eq!(f.count_and_budget(), (0, "80".to_owned()));
        let response = f.invoke(&f.envelope);
        assert!(response.ok, "{agent} {:?}", response.error);
        let child = response.result.unwrap();
        assert_eq!(child["effectiveActions"], json!(["worktree:read"]));
        assert_eq!(f.invoke(&f.envelope).result.unwrap(), child);
        let mut other = f.envelope.clone();
        other["request"]["requestId"] = json!("b".repeat(64));
        assert!(!f.invoke(&other).ok);
        let mut full = f.envelope.clone();
        full["handshake"]["leaseToken"] = json!(f.source.token);
        full["handshake"]["capabilities"] = json!(["cli", cli_pairing()]);
        assert!(!f.invoke(&full).ok);
        assert_eq!(f.count_and_budget(), (1, "160".to_owned()));
        f.service
            .commit(|s| {
                s.conn
                    .execute("UPDATE grants SET revoked_at=1", [])
                    .unwrap();
                Ok(())
            })
            .unwrap();
        assert!(!f.invoke(&f.envelope).ok);
        f.service.on_vault_locked(now_ms()).unwrap();
        f.service.on_vault_unlocked();
        assert!(
            f.service
                .leases
                .verify(
                    &f.delegate,
                    "g",
                    f.service.instance_id(),
                    AUDIENCE,
                    Some(1),
                    now_ms()
                )
                .is_err()
        );
    }
}

#[test]
fn r125_mcp_only_audience_forbids_generic_ipc_extra_fields_and_wrong_boundaries() {
    let f = Fixture::new("Codex");
    for (path, change) in [
        ("/request/command", json!("task.create")),
        ("/request/command", json!("run.list")),
        ("/request/command", json!("usage.scan_cancel")),
        ("/request/params/action", json!("fs.stat")),
        ("/request/params/agentId", json!("Claude Code")),
        ("/request/params/runId", json!("unrelated")),
        ("/request/params/parentTaskId", json!("unrelated")),
        (
            "/request/params/spec",
            json!({"objective":"inspect","role":"coordinator"}),
        ),
        (
            "/request/params/requestedScope",
            json!(["worktree:read", "worktree:write"]),
        ),
        ("/request/params/strictBudget", json!(false)),
        ("/request/params/title", json!("different")),
        ("/request/requestId", json!("not-canonical")),
        ("/handshake/leaseToken", json!(f.source.token)),
        ("/handshake/capabilities", json!(["cli", cli_pairing()])),
        (
            "/handshake/capabilities",
            json!([AUDIENCE, "cli", cli_pairing()]),
        ),
        ("/handshake/capabilities", json!([AUDIENCE, "other"])),
    ] {
        let mut data = f.envelope.clone();
        *data.pointer_mut(path).unwrap() = change;
        assert!(!f.invoke(&data).ok, "{path}");
    }
    for extra in ["receiptVerifier", "receiptQuery"] {
        let mut data = f.envelope.clone();
        data[extra] = json!("unused");
        assert!(!f.invoke(&data).ok);
    }
    let mut data = f.envelope.clone();
    data["request"]["params"]["ignored"] = json!(1);
    assert!(!f.invoke(&data).ok);
    f.service.on_vault_locked(now_ms()).unwrap();
    assert!(!f.invoke(&f.envelope).ok);
    assert_eq!(f.count_and_budget(), (0, "80".to_owned()));
}

#[test]
fn r125_delegate_pair_rotation_cleanup_cannot_remove_a_newer_credential() {
    let dir = tempfile::tempdir().unwrap();
    let first = PublishedLease::publish_pair(dir.path(), "d", "t1", Some("m1")).unwrap();
    let latest = PublishedLease::publish_pair(dir.path(), "d", "t2", Some("m2")).unwrap();
    let second = latest.with_extension("delegate.lease");
    assert!(!first.retire());
    assert_eq!(std::fs::read_to_string(&latest).unwrap(), "t2\n");
    assert_eq!(std::fs::read_to_string(&second).unwrap(), "m2\n");
    assert!(latest.retire());
    assert!(!latest.exists() && !second.exists());
    assert!(PublishedLease::publish_pair(dir.path(), "d", "same", Some("same")).is_err());
    std::os::unix::fs::symlink("untrusted", &second).unwrap();
    assert!(PublishedLease::publish_pair(dir.path(), "d", "t3", Some("m3")).is_err());
    assert!(!latest.exists() && second.is_symlink());
}
