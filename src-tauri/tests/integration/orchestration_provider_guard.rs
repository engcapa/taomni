//! Hosted Linux only. Enforce the actual filesystem boundary even for a provider
//! that does not implement native tool restrictions.
use super::*;
use std::os::unix::fs::PermissionsExt;

#[tokio::test]
async fn orchestration_provider_isolation_and_budget_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    init_disposable_git_repo(&root);
    let profile = dir.path().join("profile");
    let provider = dir.path().join("probe.py");
    std::fs::write(
        &provider,
        r#"#!/usr/bin/env python3
import errno, os, pathlib, sys, time
home = pathlib.Path(os.environ["HOME"])
assert str(home) == "/home/worker"
assert os.environ["TAOMNI_WORKTREE_READ_ONLY"] == "1"
assert pathlib.Path("app.txt").read_text() == "v0-initial\n"
assert pathlib.Path(os.environ["TAOMNI_LEASE_FILE"]).is_file()
assert not pathlib.Path(os.environ["TAOMNI_PROFILE_DIR"], "private.marker").exists()
try:
    pathlib.Path("app.txt").write_text("unexpected")
except OSError as exc:
    assert exc.errno in (errno.EROFS, errno.EACCES)
else:
    raise AssertionError("worktree writable despite read-only approval")
# Stop only after the test has recorded the evidence. A terminal HOME
# is removed immediately on a confirmed process exit.
marker = home / "verified"
pending = home / "verified.tmp"
pending.write_text(os.environ["TAOMNI_AGENT_ID"])
pending.replace(marker)
deadline = time.monotonic() + 4
while marker.exists() and time.monotonic() < deadline:
    time.sleep(0.02)
assert not marker.exists()
"#,
    )
    .unwrap();
    std::fs::set_permissions(&provider, std::fs::Permissions::from_mode(0o700)).unwrap();
    let svc = Arc::new(OrchestrationService::open_persistent(&profile, "guard").unwrap());
    std::fs::write(profile.join("private.marker"), "isolated").unwrap();
    let client = OrchestrationClient::new(svc.clone());
    let bin = provider.display().to_string();
    client.configure_supervisor(
        SupervisorConfig {
            claude_binary: bin.clone(),
            cli_binary: Some(ensure_taomni_cli_binary()),
            worktree_base_dir: dir.path().join("worktrees"),
            default_repo_root: None,
            proxy_url: None,
        },
        Some(bin.clone()),
        Some(bin),
    );
    assert!(client.start_listener().unwrap());
    let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let mut scopes = Vec::new();
    for agent in ["Claude Code", "Codex", "ACP · Gemini"] {
        let create=client.execute(&human,req(&format!("plan-{agent}"),"run.plan",json!({
            "projectId":root,"baseRef":"main","objective":"Inspect checkout","leadAgent":agent,
            "requestedScope":["worktree:read"]
        })));
        assert!(create.ok, "{create:?}");
        let run = create.result.unwrap()["runId"].clone();
        let scope = format!("run:{}", run.as_str().unwrap());
        assert!(
            client
                .execute(
                    &human,
                    req(
                        &format!("set-{agent}"),
                        "budget.set",
                        json!({"scopeKey":scope,"limitNano":"500000000"})
                    )
                )
                .ok
        );
        assert!(client.execute(&human,req(&format!("approve-{agent}"),"run.approve",
            json!({"runId":run,"decision":"approve","expectedBaseRef":"main","expectedProjectId":root}))).ok);
        scopes.push(scope);
    }
    client.start_background_loops().unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    for scope in &scopes {
        loop {
            let status = client.execute(
                &human,
                req("ledger", "budget.status", json!({"scopeKey":scope})),
            );
            if status.result.unwrap()["blockReason"] == "orch.error.strictBudgetUnbounded" {
                break;
            }
            assert!(Instant::now() < deadline, "missing strict budget block");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    assert!(!profile.join("provider-homes").exists());
    for scope in &scopes {
        assert!(client.execute(&human,req(&format!("recover-{scope}"),"budget.set",
            json!({"scopeKey":scope,"limitNano":"500000000","turnMode":"reserve","turnNano":"25000000"}))).ok);
    }
    let mut observed = std::collections::HashSet::new();
    loop {
        let homes = profile.join("provider-homes");
        if homes.exists() {
            for entry in std::fs::read_dir(homes).unwrap() {
                let marker = entry.unwrap().path().join("verified");
                if let Ok(agent) = std::fs::read_to_string(&marker) {
                    observed.insert(agent);
                    std::fs::remove_file(marker).unwrap();
                }
            }
        }
        if ["Claude Code", "Codex", "ACP · Gemini"]
            .iter()
            .all(|name| observed.contains(*name))
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "not all provider boundaries verified: {observed:?}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(
        std::fs::read_to_string(root.join("app.txt")).unwrap(),
        "v0-initial\n"
    );
    client.shutdown();
}
