//! Explicit native test. TAOMNI_QA_CLI must point to the sibling test build.
use super::contract::{CreateRunParams, PrincipalRole};
use super::service::{OrchestrationClient, OrchestrationService};
use super::store::now_ms;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Arc;

#[test]
#[ignore = "requires a matching taomni-cli binary and Linux UDS"]
fn scoped_cli_pipe_status_question_and_revocation() {
    let cli = std::env::var_os("TAOMNI_QA_CLI").expect("set TAOMNI_QA_CLI");
    let profile = tempfile::tempdir().unwrap();
    let service = Arc::new(OrchestrationService::open_persistent(profile.path(), "qa").unwrap());
    let client = OrchestrationClient::new(service.clone());
    assert!(!profile.path().join("orchestration.discovery.json").exists());
    assert_eq!(client.start_listener().unwrap(), true);
    assert!(profile.path().join("orchestration.discovery.json").exists());
    let attempt = service
        .commit(|store| {
            store.create_plan(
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
            Some(attempt.run_id),
            Some(attempt.dispatch_id.clone()),
            attempt.epoch as u64,
            "cli",
            now_ms(),
        )
        .unwrap();
    let call = |args: &[&str], token: &str, expected: i32| {
        let mut child = Command::new(&cli)
            .arg("orchestration")
            .args(args)
            .arg("--profile-dir")
            .arg(profile.path())
            .args(["--lease-stdin", "--json"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(child.stdin.take().unwrap(), "{token}").unwrap();
        let output = child.wait_with_output().unwrap();
        let line = String::from_utf8(output.stdout).unwrap();
        assert!(!line.contains(token) && !String::from_utf8_lossy(&output.stderr).contains(token));
        assert_eq!(line.lines().count(), 1);
        let response: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(output.status.code(), Some(expected), "{response}");
        assert_eq!(response["ok"], expected == 0);
    };
    call(&["status"], "lease-invalid", 3);
    call(&["status"], &lease.token, 0);
    call(
        &["ask", "--dispatch-id", "unrelated", "--body", "Which base?"],
        &lease.token,
        3,
    );
    call(
        &[
            "ask",
            "--dispatch-id",
            &attempt.dispatch_id,
            "--body",
            "Which base?",
        ],
        &lease.token,
        0,
    );
    assert_eq!(
        client.subscribe("main").unwrap().questions[0]["body"],
        "Which base?"
    );
    assert_eq!(service.leases.revoke_for_dispatch(&attempt.dispatch_id), 1);
    call(&["status"], &lease.token, 3);
    client.shutdown();
    assert!(!profile.path().join("orchestration.discovery.json").exists());
}
