//! TASK-03 / D6: Real `taomni-cli` subprocess positive & negative tests over Linux UDS.
//! Requires `TAOMNI_QA_CLI` pointing to a matching `taomni-cli` build.

use super::contract::{CreateRunParams, PrincipalRole};
use super::ipc::DiscoveryRecord;
use super::service::{OrchestrationClient, OrchestrationService};
use super::store::now_ms;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

pub(super) fn invoke_cli(
    cli: &std::ffi::OsStr,
    profile: Option<&Path>,
    args: &[&str],
    stdin_token: Option<&str>,
) -> (i32, serde_json::Value, String) {
    let mut cmd = Command::new(cli);
    cmd.arg("orchestration").args(args);
    if let Some(dir) = profile {
        cmd.arg("--profile-dir")
            .arg(dir)
            .env("XDG_RUNTIME_DIR", dir);
    }
    if stdin_token.is_some() {
        cmd.arg("--lease-stdin");
    }
    cmd.arg("--json")
        .env_remove("TAOMNI_PROFILE_DIR")
        .env_remove("TAOMNI_QA_SSH_PASSWORD")
        .env_remove("TAOMNI_QA_REDIS_PASSWORD")
        .env_remove("TAOMNI_QA_REDIS_PORT")
        .env_remove("TAOMNI_QA_HASH_CASE")
        .env_remove("TAOMNI_QA_HASH_CHANGE")
        .env_remove("TAOMNI_ORCH_REDIS_CA_PEM")
        .env_remove("TAOMNI_ORCH_DATABASE_CATALOG")
        .env_remove("TAOMNI_ORCH_SSH_CATALOG")
        .env_remove("TAOMNI_QA_TEXT_GATE")
        .env_remove("TAOMNI_QA_TEXT_MODE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    if let Some(tok) = stdin_token {
        writeln!(child.stdin.take().unwrap(), "{tok}").unwrap();
    } else {
        drop(child.stdin.take());
    }
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    if let Some(tok) = stdin_token {
        assert!(!stdout.contains(tok), "secret leaked to stdout");
        assert!(!stderr.contains(tok), "secret leaked to stderr");
    }
    assert_eq!(
        stdout.lines().count(),
        1,
        "redirected --json stdout must emit exactly one JSON line: {stdout:?}"
    );
    let parsed: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    (output.status.code().unwrap_or(-1), parsed, stderr)
}

#[test]
#[ignore = "requires a matching taomni-cli binary and Linux UDS"]
fn scoped_cli_pipe_status_question_and_revocation() {
    let cli = std::env::var_os("TAOMNI_QA_CLI").expect("set TAOMNI_QA_CLI");
    let profile = tempfile::tempdir().unwrap();
    let service = Arc::new(OrchestrationService::open_persistent(profile.path(), "qa").unwrap());
    let client = OrchestrationClient::new(service.clone());
    assert!(!profile.path().join("orchestration.discovery.json").exists());
    assert_eq!(client.start_listener().unwrap(), true);

    // Verify Unix ACLs: parent tempdir 0700, socket file 0600 (D6).
    let disc_raw =
        std::fs::read_to_string(profile.path().join("orchestration.discovery.json")).unwrap();
    let disc: DiscoveryRecord = serde_json::from_str(&disc_raw).unwrap();
    let sock_path = Path::new(&disc.endpoint);
    assert_eq!(
        std::fs::metadata(sock_path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::metadata(sock_path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );

    let attempt = service
        .commit(|store| {
            let (rid, _) = store.create_run(
                "qa",
                &CreateRunParams {
                    project_id: "p".into(),
                    objective: "Check files".into(),
                    base_ref: "main".into(),
                    lead_agent: "Codex".into(),
                    policy_ref: None,
                },
                now_ms(),
            )?;
            store.create_task(
                &super::contract::CreateTaskParams {
                    run_id: rid,
                    title: "Check files".into(),
                    agent_id: "Codex".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: serde_json::json!({}),
                    requested_scope: vec!["worktree:read".into()],
                    branch: None,
                },
                now_ms(),
            )?;
            let claim = store.claim_next(now_ms())?.unwrap();
            store.mark_dispatch_active(&claim.dispatch_id, now_ms())?;
            Ok(claim)
        })
        .unwrap();
    let lease = service
        .leases
        .issue(
            "worker",
            PrincipalRole::Worker,
            service.generation(),
            service.instance_id(),
            Some(attempt.run_id.clone()),
            Some(attempt.dispatch_id.clone()),
            attempt.epoch as u64,
            "cli",
            now_ms(),
        )
        .unwrap();

    // Positive + basic revocation checks.
    let (code, resp, _) = invoke_cli(
        &cli,
        Some(profile.path()),
        &["status"],
        Some("lease-invalid"),
    );
    assert_eq!(code, 3, "{resp}");
    let (code, resp, _) = invoke_cli(&cli, Some(profile.path()), &["status"], Some(&lease.token));
    assert_eq!(code, 0, "{resp}");
    assert_eq!(resp["ok"], true);

    // Targeting unrelated dispatch is rejected (worker boundary).
    let (code, resp, _) = invoke_cli(
        &cli,
        Some(profile.path()),
        &["ask", "--dispatch-id", "unrelated", "--body", "Which base?"],
        Some(&lease.token),
    );
    assert_eq!(code, 3, "{resp}");

    // Valid scoped ask succeeds.
    let (code, resp, _) = invoke_cli(
        &cli,
        Some(profile.path()),
        &[
            "ask",
            "--dispatch-id",
            &attempt.dispatch_id,
            "--body",
            "Which base?",
        ],
        Some(&lease.token),
    );
    assert_eq!(code, 0, "{resp}");
    assert_eq!(
        client.subscribe("main").unwrap().questions[0]["body"],
        "Which base?"
    );

    let original = resp["requestId"].as_str().unwrap().to_owned();
    // Revoking dispatch lease immediately blocks further CLI calls.
    assert_eq!(service.leases.revoke_for_dispatch(&attempt.dispatch_id), 1);
    let (code, resp, _) = invoke_cli(&cli, Some(profile.path()), &["status"], Some(&lease.token));
    assert_eq!(code, 3, "{resp}");
    let receipt = |body: &str| {
        invoke_cli(
            &cli,
            Some(profile.path()),
            &[
                "ask",
                "--dispatch-id",
                &attempt.dispatch_id,
                "--body",
                body,
                "--retry-request",
                &original,
            ],
            None,
        )
    };
    let (code, result, _) = receipt("Which base?");
    assert_eq!(code, 0, "{result}");
    assert_eq!(
        result["result"],
        serde_json::json!({"receiptOnly":true,"accepted":true})
    );
    assert_eq!(receipt("Changed").0, 4);
    assert_eq!(
        client
            .subscribe("main")
            .unwrap()
            .questions
            .as_array()
            .unwrap()
            .len(),
        1
    );
    client.shutdown();
    assert!(!profile.path().join("orchestration.discovery.json").exists());
}

#[test]
#[ignore = "requires a matching taomni-cli binary and Linux UDS"]
fn d6_cli_negative_matrix_rejects_wrong_profile_generation_epoch_audience_and_argv_token() {
    let cli = std::env::var_os("TAOMNI_QA_CLI").expect("set TAOMNI_QA_CLI");
    let profile_a = tempfile::tempdir().unwrap();
    let profile_b = tempfile::tempdir().unwrap();

    let svc_a = Arc::new(OrchestrationService::open_persistent(profile_a.path(), "gen-a").unwrap());
    let client_a = OrchestrationClient::new(svc_a.clone());
    assert!(client_a.start_listener().unwrap());

    let svc_b = Arc::new(OrchestrationService::open_persistent(profile_b.path(), "gen-b").unwrap());
    let client_b = OrchestrationClient::new(svc_b.clone());
    assert!(client_b.start_listener().unwrap());

    let claim_a = svc_a
        .commit(|store| {
            let (rid, _) = store.create_run(
                "qa",
                &CreateRunParams {
                    project_id: "proj-a".into(),
                    objective: "D6 negative matrix".into(),
                    base_ref: "main".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                now_ms(),
            )?;
            store.create_task(
                &super::contract::CreateTaskParams {
                    run_id: rid,
                    title: "D6 negative matrix".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: serde_json::json!({}),
                    requested_scope: vec!["worktree:read".into()],
                    branch: None,
                },
                now_ms(),
            )?;
            let c = store.claim_next(now_ms())?.unwrap();
            store.mark_dispatch_active(&c.dispatch_id, now_ms())?;
            Ok(c)
        })
        .unwrap();

    // 1) Passing --lease-token on argv is strictly forbidden (exit 2, never echoed).
    let (code, resp, stderr) = invoke_cli(
        &cli,
        Some(profile_a.path()),
        &["status", "--lease-token", "secret-never-argv"],
        None,
    );
    assert_eq!(code, 2, "{resp}");
    assert_eq!(resp["error"]["messageKey"], "cli.useLeaseStdin");
    assert!(!resp.to_string().contains("secret-never-argv"));
    assert!(!stderr.contains("secret-never-argv"));

    // 2) Missing --profile-dir fails with exit 5 and does not auto-start Core.
    let (code, resp, _) = invoke_cli(&cli, None, &["status"], Some("lease-unused"));
    assert_eq!(code, 5, "{resp}");

    // 3) Valid lease for profile A sent against profile B's socket -> unauthorized (exit 3).
    let lease_a = svc_a
        .leases
        .issue(
            "worker-a",
            PrincipalRole::Worker,
            svc_a.generation(),
            svc_a.instance_id(),
            Some(claim_a.run_id.clone()),
            Some(claim_a.dispatch_id.clone()),
            claim_a.epoch as u64,
            "cli",
            now_ms(),
        )
        .unwrap();
    let (code, resp, _) = invoke_cli(
        &cli,
        Some(profile_b.path()),
        &["status"],
        Some(&lease_a.token),
    );
    assert_eq!(code, 3, "{resp}");

    // 4) Wrong audience ("mcp" instead of "cli") on profile A -> exit 3 (wrongAudience).
    let wrong_aud = svc_a
        .leases
        .issue(
            "worker-a",
            PrincipalRole::Worker,
            svc_a.generation(),
            svc_a.instance_id(),
            Some(claim_a.run_id.clone()),
            Some(claim_a.dispatch_id.clone()),
            claim_a.epoch as u64,
            "mcp",
            now_ms(),
        )
        .unwrap();
    let (code, resp, _) = invoke_cli(
        &cli,
        Some(profile_a.path()),
        &["status"],
        Some(&wrong_aud.token),
    );
    assert_eq!(code, 3, "{resp}");
    assert_eq!(resp["error"]["messageKey"], "orch.error.wrongAudience");

    // 5) Stale discovery generation (profile restored / rotated) -> exit 5 (PROFILE_CHANGED).
    let stale_profile = tempfile::tempdir().unwrap();
    let mut disc: DiscoveryRecord = serde_json::from_str(
        &std::fs::read_to_string(profile_a.path().join("orchestration.discovery.json")).unwrap(),
    )
    .unwrap();
    disc.generation = "gen-stale-old".into();
    std::fs::write(
        stale_profile.path().join("orchestration.discovery.json"),
        serde_json::to_string(&disc).unwrap(),
    )
    .unwrap();
    let (code, resp, _) = invoke_cli(
        &cli,
        Some(stale_profile.path()),
        &["status"],
        Some(&lease_a.token),
    );
    assert_eq!(code, 5, "{resp}");
    assert_eq!(resp["error"]["code"], "PROFILE_CHANGED");

    // 6) Stale dispatch epoch: bump dispatch epoch via idle + answer + resume; old epoch-1 lease rejected.
    svc_a
        .commit(|store| {
            let (qid, _) = store.ask_question(
                &super::contract::AskQuestionParams {
                    dispatch_id: claim_a.dispatch_id.clone(),
                    question_id: None,
                    body: "bump epoch?".into(),
                    allowed_responders: vec!["human".into()],
                    deadline_ms: None,
                },
                now_ms(),
            )?;
            store.answer_question(
                "human",
                &super::contract::AnswerQuestionParams {
                    question_id: qid,
                    dispatch_id: claim_a.dispatch_id.clone(),
                    revision: "1".into(),
                    body: "yes".into(),
                },
                now_ms(),
            )?;
            store.on_provider_idle(&claim_a.dispatch_id, now_ms())?;
            let resumed = store.claim_next(now_ms())?.expect("resumed epoch 2");
            assert_eq!(resumed.epoch, 2);
            Ok(())
        })
        .unwrap();
    let (code, resp, _) = invoke_cli(
        &cli,
        Some(profile_a.path()),
        &["status"],
        Some(&lease_a.token),
    );
    assert_eq!(code, 3, "{resp}");
    assert_eq!(resp["error"]["code"], "UNAUTHORIZED");

    // 7) Worker cannot self-claim Human authority at lease issuance.
    assert!(
        svc_a
            .leases
            .issue(
                "forged-human",
                PrincipalRole::Human,
                svc_a.generation(),
                svc_a.instance_id(),
                None,
                None,
                1,
                "cli",
                now_ms(),
            )
            .is_err()
    );

    client_a.shutdown();
    client_b.shutdown();
}
