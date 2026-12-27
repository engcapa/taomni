//! Round 5 P1 regression tests (R5-07 & R5-08):
//! - R5-07: Usage reconciliation distinguishing real provider request ID, native turn ID, and local
//!   reservation turn ID across multi-request turns, multi-turn resumes, out-of-order arrival,
//!   late corrections, and process restart (ledger == budget, zero double-count/overwrite).
//! - R5-08: Production SSH transport assembly via `runtime::bootstrap::bootstrap` + `Vault` credential
//!   resolution (`vault:<id>`), rejecting raw PEM keys, respecting Vault lock/unlock, and verifying
//!   remote executor deployment contract (`taomni-remote-exec.v1`).

use super::contract::{
    AuthenticatedPrincipal, CreateRunParams, CreateTaskParams, ErrorCode,
    ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest, WorkerDoneParams, WorkerOutcome,
};
use super::service::OrchestrationService;
use super::store::now_ms;
use super::supervisor::{OrchestrationSupervisor, SupervisorConfig};
use super::usage_scanner::scan_authorized_directory;
use crate::runtime::bootstrap::bootstrap;
use crate::runtime::paths::ProfilePaths;
use crate::runtime::profile::StartupMode;
use russh::keys::ssh_key::{HashAlg, LineEnding};
use russh::keys::{Algorithm, PrivateKey};
use russh::{Channel, ChannelId, server};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

fn human() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", now_ms())
}

fn exec(
    svc: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    req_id: &str,
    command: &str,
    params: Value,
) -> super::contract::OrchestrationResponse {
    svc.execute(
        principal,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: req_id.into(),
            command: command.into(),
            params,
        },
    )
}

fn run_git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .current_dir(dir)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "user.name=QA",
            "-c",
            "user.email=qa@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?} failed");
}

fn write_exec_script(path: &Path, body: &str) -> PathBuf {
    std::fs::write(path, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path.to_path_buf()
}

/// R5-07: Distinguish real provider request ID, native turn ID, and local reservation turn ID across
/// multi-request turns, multi-turn resume, out-of-order scans, late correction, and restart!
#[tokio::test]
async fn r5_07_usage_distinguishes_request_native_turn_and_local_turn_across_multireq_out_of_order_and_restart()
 {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-q", "-b", "main", "--template="]);
    std::fs::write(repo.join("a.txt"), "init\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-qm", "init"]);

    let profile = dir.path().join("profile");
    let wt_base = dir.path().join("wt");
    let log_dir = dir.path().join("logs");
    std::fs::create_dir_all(&log_dir).unwrap();
    let cancel = AtomicBool::new(false);

    // Claude actor emitting TWO distinct assistant requests (`req_cc_1a`, `req_cc_1b`) in ONE turn
    // PLUS a `result` summary frame (must NOT double-count `result` or conflate requestId with turnId!).
    let fake_claude = write_exec_script(
        &dir.path().join("r507-claude.py"),
        r#"#!/usr/bin/env python3
import json, sys
for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    msg = json.loads(line)
    if msg.get("type") != "user":
        continue
    print(json.dumps({"type": "system", "subtype": "init", "session_id": "sess-cc-r507"}), flush=True)
    print(json.dumps({"type": "assistant", "session_id": "sess-cc-r507", "requestId": "req_cc_1a",
                      "message": {"id": "msg_cc_1a", "model": "claude-sonnet-4",
                                  "usage": {"input_tokens": 1000, "cache_read_input_tokens": 0, "output_tokens": 100}}}), flush=True)
    print(json.dumps({"type": "assistant", "session_id": "sess-cc-r507", "requestId": "req_cc_1b",
                      "message": {"id": "msg_cc_1b", "model": "claude-sonnet-4",
                                  "usage": {"input_tokens": 2000, "cache_read_input_tokens": 0, "output_tokens": 200}}}), flush=True)
    print(json.dumps({"type": "result", "subtype": "success", "session_id": "sess-cc-r507", "is_error": False,
                      "usage": {"input_tokens": 3000, "output_tokens": 300}}), flush=True)
    break
"#,
    );

    // Codex actor emitting Turn 1 (`turn-cx-nat-1`) with TWO distinct responseIds (`resp_cx_1a`, `resp_cx_1b`),
    // staying resident, then Turn 2 (`turn-cx-nat-2`) with `resp_cx_2a` on resume!
    let fake_codex = write_exec_script(
        &dir.path().join("r507-codex.py"),
        r#"#!/usr/bin/env python3
import json, sys
turn_n = 0
for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    msg = json.loads(line)
    m = msg.get("method")
    rid = msg.get("id")
    if m == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "codex-r507"}}), flush=True)
    elif m == "thread/start":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "sess-cx-r507"}}}), flush=True)
    elif m == "turn/start":
        turn_n += 1
        if turn_n == 1:
            print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": "turn-cx-nat-1"}}}), flush=True)
            print(json.dumps({"jsonrpc": "2.0", "method": "thread/tokenUsage/updated",
                              "params": {"threadId":"sess-cx-r507","turnId": "turn-cx-nat-1", "responseId": "resp_cx_1a", "model": "gpt-5-codex",
                                         "usage": {"inputTokens": 400, "cachedInputTokens": 0, "outputTokens": 100}}}), flush=True)
            print(json.dumps({"jsonrpc": "2.0", "method": "thread/tokenUsage/updated",
                              "params": {"threadId":"sess-cx-r507","turnId": "turn-cx-nat-1", "responseId": "resp_cx_1b", "model": "gpt-5-codex",
                                         "usage": {"inputTokens": 600, "cachedInputTokens": 0, "outputTokens": 100}}}), flush=True)
            print(json.dumps({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId":"sess-cx-r507","turn": {"id": "turn-cx-nat-1", "status": "completed"}}}), flush=True)
        else:
            print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": "turn-cx-nat-2"}}}), flush=True)
            print(json.dumps({"jsonrpc": "2.0", "method": "thread/tokenUsage/updated",
                              "params": {"threadId":"sess-cx-r507","turnId": "turn-cx-nat-2", "responseId": "resp_cx_2a", "model": "gpt-5-codex",
                                         "usage": {"inputTokens": 800, "cachedInputTokens": 0, "outputTokens": 200}}}), flush=True)
            print(json.dumps({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId":"sess-cx-r507","turn": {"id": "turn-cx-nat-2", "status": "completed"}}}), flush=True)
"#,
    );

    let run_id: String;
    let disp_cx: String;
    let codex_dir = log_dir.join("codex");
    let claude_dir = log_dir.join("claude");
    std::fs::create_dir_all(&codex_dir).unwrap();
    std::fs::create_dir_all(&claude_dir).unwrap();

    {
        let svc = Arc::new(OrchestrationService::open_persistent(&profile, "gen-r5-07").unwrap());
        svc.commit(|s| {
            s.save_pricing_table(
                super::pricing_table::TEST_REFERENCE_VERSION,
                &super::pricing_table::test_reference_rates(),
                now_ms(),
            )
        })
        .unwrap();
        let sup = OrchestrationSupervisor::fixture(
            svc.clone(),
            SupervisorConfig {
                claude_binary: fake_claude.to_string_lossy().into_owned(),
                cli_binary: None,
                worktree_base_dir: wt_base.clone(),
                default_repo_root: Some(repo.clone()),
                proxy_url: None,
            },
        )
        .with_provider_binaries(Some(fake_codex.to_string_lossy().into_owned()), None);

        // Out-of-order: scan Codex `resp_cx_1a` JSONL BEFORE Codex actor even launches!
        std::fs::write(
            codex_dir.join("cx-pre.jsonl"),
            json!({
                "session_id": "sess-cx-r507",
                "turn_id": "turn-cx-nat-1",
                "response_id": "resp_cx_1a",
                "model": "gpt-5-codex",
                "timestamp_ms": now_ms(),
                "usage": { "input_tokens": 400, "cached_input_tokens": 0, "output_tokens": 100 }
            })
            .to_string()
                + "\n",
        )
        .unwrap();
        svc.commit(|s| {
            scan_authorized_directory(s, &codex_dir, "acct-r507", "codex", &cancel, now_ms())
                .map(|_| ())
        })
        .unwrap();

        let (rid, t_cc, t_cx) = svc
            .commit(|s| {
                let (rid, _) = s.create_run(
                    "human",
                    &CreateRunParams {
                        project_id: repo.to_string_lossy().into_owned(),
                        base_ref: "main".into(),
                        objective: "R5-07 usage identity".into(),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    now_ms(),
                )?;
                s.set_budget_policy(&format!("run:{rid}"), 100_000_000_000, None, now_ms())?;
                s.set_budget_policy("account:acct-r507", 100_000_000_000, None, now_ms())?;
                let (t1, _, _) = s.create_task(
                    &CreateTaskParams {
                        run_id: rid.clone(),
                        title: "Claude 2-req turn".into(),
                        agent_id: "Claude Code".into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        spec: json!({ "modelId": "claude-sonnet-4", "accountScope": "acct-r507", "estimatedTurnNano": "500000000" }),
                        requested_scope: vec!["worktree:read".into()],
                        branch: Some("task/r507-cc".into()),
                    },
                    now_ms(),
                )?;
                let (t2, _, _) = s.create_task(
                    &CreateTaskParams {
                        run_id: rid.clone(),
                        title: "Codex multi-req multi-turn".into(),
                        agent_id: "Codex".into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        spec: json!({ "modelId": "gpt-5-codex", "accountScope": "acct-r507", "estimatedTurnNano": "500000000" }),
                        requested_scope: vec!["worktree:read".into()],
                        branch: Some("task/r507-cx".into()),
                    },
                    now_ms(),
                )?;
                Ok((rid, t1, t2))
            })
            .unwrap();
        run_id = rid;

        // 1. Run Claude task (2 assistant requests in 1 turn + result summary -> MUST NOT double-count!)
        let c_cc = sup.tick_claim_and_launch().await.unwrap().unwrap();
        assert_eq!(c_cc.task_id, t_cc);
        let _ = sup
            .finish_or_idle_dispatch(&c_cc.dispatch_id)
            .await
            .unwrap();
        // Scan confirmed Claude JSONL for both requests with distinct real requestIds!
        std::fs::write(
            claude_dir.join("cc.jsonl"),
            format!(
                "{}\n{}\n",
                json!({ "sessionId": "sess-cc-r507", "requestId": "req_cc_1a", "timestampMs": now_ms(),
                        "message": { "id": "msg_cc_1a", "model": "claude-sonnet-4", "usage": { "input_tokens": 1000, "output_tokens": 100 } } }),
                json!({ "sessionId": "sess-cc-r507", "requestId": "req_cc_1b", "timestampMs": now_ms(),
                        "message": { "id": "msg_cc_1b", "model": "claude-sonnet-4", "usage": { "input_tokens": 2000, "output_tokens": 200 } } }),
            ),
        )
        .unwrap();
        svc.commit(|s| {
            scan_authorized_directory(s, &claude_dir, "acct-r507", "claude", &cancel, now_ms())
                .map(|_| ())
        })
        .unwrap();
        svc.commit(|s| {
            let rev: i64 = s
                .conn
                .query_row("SELECT revision FROM tasks WHERE id = ?1", [&t_cc], |r| {
                    r.get(0)
                })
                .unwrap();
            s.worker_done(
                &WorkerDoneParams {
                    task_id: t_cc.clone(),
                    dispatch_id: c_cc.dispatch_id.clone(),
                    revision: rev.to_string(),
                    outcome: WorkerOutcome::Succeeded,
                    evidence_refs: vec!["cc-done".into()],
                },
                now_ms(),
            )
            .map(|_| ())
        })
        .unwrap();
        sup.stop_and_settle(&c_cc.dispatch_id).await.unwrap();

        // 2. Run Codex task Turn 1 (`resp_cx_1a` already pre-scanned + `resp_cx_1b` realtime)
        let c_cx = sup.tick_claim_and_launch().await.unwrap().unwrap();
        assert_eq!(c_cx.task_id, t_cx);
        disp_cx = c_cx.dispatch_id.clone();
        tokio::time::timeout(
            std::time::Duration::from_secs(20),
            sup.finish_or_idle_dispatch(&disp_cx),
        )
        .await
        .expect("Codex foreground event missing")
        .unwrap();

        // Enqueue Turn 2 resume (`resume-2`) via real question/answer lifecycle!
        let (qid, _) = svc
            .commit(|s| {
                s.conn
                    .execute(
                        "UPDATE dispatches SET slot_held = 1 WHERE id = ?1",
                        [&disp_cx],
                    )
                    .unwrap();
                s.ask_question(
                    &super::contract::AskQuestionParams {
                        dispatch_id: disp_cx.clone(),
                        question_id: Some("q-r507".into()),
                        body: "Continue to turn 2?".into(),
                        allowed_responders: vec!["human".into()],
                        deadline_ms: None,
                    },
                    now_ms(),
                )
            })
            .unwrap();
        svc.commit(|s| s.on_provider_idle(&disp_cx, now_ms()))
            .unwrap();
        svc.commit(|s| {
            s.answer_question(
                "human",
                &super::contract::AnswerQuestionParams {
                    question_id: qid,
                    dispatch_id: disp_cx.clone(),
                    revision: "1".into(),
                    body: "Yes, run turn 2".into(),
                },
                now_ms(),
            )
            .map(|_| ())
        })
        .unwrap();
        let c_cx2 = sup.tick_claim_and_launch().await.unwrap().unwrap();
        assert!(c_cx2.resumed);
        tokio::time::timeout(
            std::time::Duration::from_secs(20),
            sup.finish_or_idle_dispatch(&disp_cx),
        )
        .await
        .expect("Codex foreground event missing")
        .unwrap();

        // Scan confirmed JSONL for `resp_cx_1b` before settling Codex!
        std::fs::write(
            codex_dir.join("cx-post1.jsonl"),
            json!({
                "session_id": "sess-cx-r507",
                "turn_id": "turn-cx-nat-1",
                "response_id": "resp_cx_1b",
                "model": "gpt-5-codex",
                "timestamp_ms": now_ms(),
                "usage": { "input_tokens": 600, "cached_input_tokens": 0, "output_tokens": 100 }
            })
            .to_string()
                + "\n",
        )
        .unwrap();
        svc.commit(|s| {
            scan_authorized_directory(s, &codex_dir, "acct-r507", "codex", &cancel, now_ms())
                .map(|_| ())
        })
        .unwrap();

        svc.commit(|s| {
            let rev: i64 = s
                .conn
                .query_row("SELECT revision FROM tasks WHERE id = ?1", [&t_cx], |r| {
                    r.get(0)
                })
                .unwrap();
            s.worker_done(
                &WorkerDoneParams {
                    task_id: t_cx.clone(),
                    dispatch_id: disp_cx.clone(),
                    revision: rev.to_string(),
                    outcome: WorkerOutcome::Succeeded,
                    evidence_refs: vec!["cx-done".into()],
                },
                now_ms(),
            )
            .map(|_| ())
        })
        .unwrap();
        sup.stop_and_settle(&disp_cx).await.unwrap();
    }

    // 3. Reopen after process restart + ingest LATE higher-token confirmed correction for `resp_cx_2a`!
    let svc2 = OrchestrationService::open_persistent(&profile, "gen-r5-07-restart").unwrap();
    std::fs::write(
        codex_dir.join("cx-late-turn2.jsonl"),
        json!({
            "session_id": "sess-cx-r507",
            "turn_id": "turn-cx-nat-2",
            "response_id": "resp_cx_2a",
            "model": "gpt-5-codex",
            "timestamp_ms": now_ms(),
            "usage": { "input_tokens": 1000, "cached_input_tokens": 0, "output_tokens": 300 }
        })
        .to_string()
            + "\n",
    )
    .unwrap();
    svc2.commit(|s| {
        scan_authorized_directory(s, &codex_dir, "acct-r507", "codex", &cancel, now_ms())
            .map(|_| ())
    })
    .unwrap();

    // Verify exact canonical records (5 distinct requests, ZERO provisional remnants, ZERO double-counts!)
    // Claude sonnet-4 (in=3000, out=15000):
    //   req_cc_1a: 1000*3000 + 100*15000 = 4_500_000
    //   req_cc_1b: 2000*3000 + 200*15000 = 9_000_000
    //   Claude total = 13_500_000
    // Codex gpt-5-codex (in=1250, out=10000):
    //   resp_cx_1a: 400*1250 + 100*10000 = 1_500_000
    //   resp_cx_1b: 600*1250 + 100*10000 = 1_750_000
    //   resp_cx_2a (late corrected!): 1000*1250 + 300*10000 = 4_250_000
    //   Codex total = 7_500_000
    // Grand exact total = 21_000_000 nano USD!
    let expected_total_nano: u128 = 21_000_000;
    svc2.with_store(|s| {
        let total_rows: i64 = s
            .conn
            .query_row("SELECT COUNT(*) FROM usage_records", [], |r| r.get(0))
            .unwrap();
        let prov_rows: i64 = s
            .conn
            .query_row(
                "SELECT COUNT(*) FROM usage_records WHERE source_kind = 'realtime_provisional'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            total_rows, 5,
            "R5-07: Expected exactly 5 distinct request rows (no overwrite, no result double-count)!"
        );
        assert_eq!(
            prov_rows, 0,
            "R5-07: All 5 provisional rows must reconcile into confirmed records!"
        );
        // Check provider request IDs are distinct from native turn IDs!
        let cx_1a_pair: (Option<String>, Option<String>, Option<String>) = s
            .conn
            .query_row(
                "SELECT request_id, turn_id, dispatch_id FROM usage_records WHERE request_id = 'resp_cx_1a'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(cx_1a_pair.0.as_deref(), Some("resp_cx_1a"));
        assert_eq!(cx_1a_pair.1.as_deref(), Some("turn-cx-nat-1"));
        assert_eq!(cx_1a_pair.2.as_deref(), Some(disp_cx.as_str()));

        let summary = s.query_usage_summary(None, None, None, 0, now_ms()).unwrap();
        assert_eq!(
            summary.known_estimated_nano_usd,
            expected_total_nano.to_string(),
            "R5-07: Canonical usage ledger total mismatch!"
        );
        let run_budget = s.query_budget_status(&format!("run:{run_id}")).unwrap();
        let acct_budget = s.query_budget_status("account:acct-r507").unwrap();
        assert_eq!(
            run_budget.settled_nano,
            expected_total_nano.to_string(),
            "R5-07: Run budget settled total MUST match canonical usage ledger!"
        );
        assert_eq!(
            acct_budget.settled_nano,
            expected_total_nano.to_string(),
            "R5-07: Account budget settled total MUST match canonical usage ledger!"
        );
        Ok(())
    })
    .unwrap();
}

#[path = "r5_ssh_fixture.rs"]
mod ssh_fixture;
use ssh_fixture::{ProdContractSshHandler, ProdContractSshState};

/// R5-08: Production assembly via `runtime::bootstrap::bootstrap` wires Vault-backed
/// `RusshRemoteTransport` with ZERO test-only key injection!
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r5_08_ssh_production_bootstrap_wires_vault_credentials_and_executor_contract() {
    let dir = tempfile::tempdir().unwrap();
    let host_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let client_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let client_pem = client_key.to_openssh(LineEnding::LF).unwrap();
    let host_fp = host_key.fingerprint(HashAlg::Sha256).to_string();
    let client_pub = client_key.fingerprint(HashAlg::Sha256).to_string();

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let ssh_state = Arc::new(ProdContractSshState::default());
    let cfg = Arc::new(server::Config {
        keys: vec![host_key],
        ..Default::default()
    });
    let st_bg = ssh_state.clone();
    let srv = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let c = cfg.clone();
            let h = ProdContractSshHandler {
                expected_user: "taomni-prod".into(),
                expected_client_pub: client_pub.clone(),
                state: st_bg.clone(),
            };
            tokio::spawn(async move {
                let _ = server::run_stream(c, stream, h).await;
            });
        }
    });

    // Boot real production CoreState/AppState via `bootstrap(...)` — ZERO `attach_ssh_transport` calls!
    let boot = bootstrap(
        ProfilePaths::isolated(dir.path()),
        StartupMode::Headless,
        None,
        false,
    )
    .expect("bootstrap");
    let vault = boot.state.core.vault.clone();
    let plugins = boot.state.plugins.clone();
    let svc = boot.state.core.orchestration.service();
    let h = human();

    plugins
        .initialize_vault(&vault, "r5-08-master-pass")
        .unwrap();
    let put = vault
        .put("ssh_key", "prod-ssh-env-key", client_pem.as_str())
        .unwrap();
    let vault_ref = format!("vault:{}", put.id);

    assert!(
        exec(
            &svc,
            &h,
            "r508-en",
            "remote.settings_update",
            json!({ "sshEnvEnabled": true })
        )
        .ok
    );

    // 1. Raw PEM private key in `credentialVaultRef` MUST be rejected!
    let raw_key_rej = exec(
        &svc,
        &h,
        "r508-raw-pem",
        "ssh.env_register",
        json!({
            "envId": "ssh-bad-key",
            "host": "127.0.0.1",
            "port": port,
            "restrictedAccount": "taomni-prod",
            "hostFingerprint": host_fp,
            "worktreeRoot": "/srv/taomni/wt",
            "credentialVaultRef": client_pem.as_str()
        }),
    );
    assert!(
        !raw_key_rej.ok && raw_key_rej.error.unwrap().code == ErrorCode::InvalidInput,
        "R5-08: Raw PEM key in ssh.env_register MUST be rejected!"
    );

    // 2. Shell injection in `remoteExecutorPath` MUST be rejected!
    let bad_exec_path = exec(
        &svc,
        &h,
        "r508-bad-exec",
        "ssh.env_register",
        json!({
            "envId": "ssh-bad-exec",
            "host": "127.0.0.1",
            "port": port,
            "restrictedAccount": "taomni-prod",
            "hostFingerprint": host_fp,
            "worktreeRoot": "/srv/taomni/wt",
            "credentialVaultRef": vault_ref,
            "remoteExecutorPath": "/usr/bin/taomni-remote-exec; id"
        }),
    );
    assert!(!bad_exec_path.ok && bad_exec_path.error.unwrap().code == ErrorCode::InvalidInput);

    // 3. Valid Vault-referenced registration with explicit executor contract succeeds!
    let reg_ok = exec(
        &svc,
        &h,
        "r508-reg-ok",
        "ssh.env_register",
        json!({
            "envId": "ssh-prod-vault",
            "host": "127.0.0.1",
            "port": port,
            "restrictedAccount": "taomni-prod",
            "hostFingerprint": host_fp,
            "worktreeRoot": "/srv/taomni/wt",
            "credentialVaultRef": vault_ref,
            "remoteExecutorPath": "/opt/taomni/bin/taomni-remote-exec",
            "remoteExecutorContract": "taomni-remote-exec.v1"
        }),
    );
    assert!(reg_ok.ok, "{reg_ok:?}");

    // Ensure `ssh.env_list` returns Vault ref metadata and NEVER exposes plaintext PEM!
    let listed = exec(&svc, &h, "r508-list", "ssh.env_list", json!({}))
        .result
        .unwrap();
    assert!(!listed.to_string().contains("BEGIN OPENSSH PRIVATE KEY"));
    assert_eq!(listed["environments"][0]["credentialVaultRef"], vault_ref);
    assert_eq!(
        listed["environments"][0]["remoteExecutorPath"],
        "/opt/taomni/bin/taomni-remote-exec"
    );

    let run_id = exec(
        &svc,
        &h,
        "r508-run",
        "run.create",
        json!({ "projectId": "r", "baseRef": "main", "objective": "R5-08 prod SSH", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_id = exec(
        &svc,
        &h,
        "r508-task",
        "task.create",
        json!({ "runId": run_id, "title": "Prod SSH task", "agentId": "Claude Code" }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let claim = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| s.mark_dispatch_active(&claim.dispatch_id, now_ms()))
        .unwrap();

    // 4. Locking the Vault blocks Vault-backed SSH credential resolution with `VaultLocked`!
    plugins.lock_vault(&vault).unwrap();
    let locked_start = exec(
        &svc,
        &h,
        "r508-start-locked",
        "ssh.exec_start",
        json!({ "envId": "ssh-prod-vault", "runId": run_id, "taskId": task_id, "dispatchId": claim.dispatch_id }),
    );
    assert!(
        !locked_start.ok && locked_start.error.unwrap().code == ErrorCode::VaultLocked,
        "R5-08: Locked Vault MUST fail with VaultLocked!"
    );

    // 5. Unlock Vault -> production `CoreState` transport resolves key from Vault and executes real SSH start + stop!
    plugins.unlock_vault(&vault, "r5-08-master-pass").unwrap();
    let register = |request: &str, id: &str, reference: &str| {
        exec(
            &svc,
            &h,
            request,
            "ssh.env_register",
            json!({
                "envId":id,"host":"127.0.0.1","port":port,"restrictedAccount":"taomni-prod",
                "hostFingerprint":host_fp,"worktreeRoot":"/srv/taomni/wt","credentialVaultRef":reference,
                "remoteExecutorPath":"/opt/taomni/bin/taomni-remote-exec","remoteExecutorContract":"taomni-remote-exec.v1"
            }),
        )
    };
    assert!(register("r508-missing", "ssh-no-secret", "vault:missing").ok);
    let missing = exec(
        &svc,
        &h,
        "r508-missing-start",
        "ssh.exec_start",
        json!({
            "envId":"ssh-no-secret","runId":run_id,"taskId":task_id,"dispatchId":claim.dispatch_id
        }),
    );
    assert_eq!(missing.error.unwrap().code, ErrorCode::NotFound);
    assert_eq!(ssh_state.probe_calls.load(Ordering::SeqCst), 0);
    let started = exec(
        &svc,
        &h,
        "r508-start-ok",
        "ssh.exec_start",
        json!({ "envId": "ssh-prod-vault", "runId": run_id, "taskId": task_id, "dispatchId": claim.dispatch_id }),
    );
    assert!(
        started.ok,
        "R5-08: Production bootstrap transport MUST resolve Vault key and start SSH! got {started:?}"
    );
    let exec_id = started.result.unwrap()["remoteExecutionId"]
        .as_str()
        .unwrap()
        .to_string();

    assert_eq!(
        register("r508-change-live", "ssh-prod-vault", "vault:missing")
            .error
            .unwrap()
            .code,
        ErrorCode::Conflict
    );
    // Verify remote executor path `/opt/taomni/bin/taomni-remote-exec` was actually invoked!
    assert_eq!(ssh_state.probe_calls.load(Ordering::SeqCst), 1);
    let cmds = ssh_state.commands.lock().unwrap().clone();
    assert!(
        cmds.iter().any(
            |c| c.starts_with("'/opt/taomni/bin/taomni-remote-exec' start ")
                || c.starts_with("/opt/taomni/bin/taomni-remote-exec start ")
        ),
        "R5-08: Expected configured remoteExecutorPath in remote command, got {cmds:?}"
    );

    let stop_ok = exec(
        &svc,
        &h,
        "r508-stop-ok",
        "ssh.exec_reconcile",
        json!({ "remoteExecutionId": exec_id, "requestStop": true }),
    );
    assert!(stop_ok.ok, "{stop_ok:?}");
    assert_eq!(stop_ok.result.unwrap()["liveness"], "exited_reclaimed");
    srv.abort();
}
