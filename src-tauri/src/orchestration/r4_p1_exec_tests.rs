//! Round 4 P1 execution regression tests (R4-07 & R4-08):
//! - R4-07: Missing repo rejection, commit OID pinning & drift rejection, 200+ char objective tail
//!   requirement driving implement edit, verify stage materializing implement's artifact tree (and
//!   failing when edit removed), and follow-up review_revision receiving origin artifact + review notes.
//! - R4-08: Shared production launch plans (Claude permission_prompts_host+restricted+read_only,
//!   Codex sandbox="read-only"), ForegroundEnded classification (auth_required, failed, interrupted,
//!   normal without worker.done staying resident + subsequent resident process exit).

use super::contract::{
    AuthenticatedPrincipal, CreateRunParams, CreateTaskParams, ErrorCode,
    ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest, WorkerDoneParams, WorkerOutcome,
};
use super::service::OrchestrationService;
use super::store::now_ms;
use super::supervisor::{OrchestrationSupervisor, SupervisorConfig};
use super::supervisor_actors::{build_claude_launch_plan, build_codex_launch_plan};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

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

fn run_git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn init_repo(repo: &Path) -> String {
    std::fs::create_dir_all(repo).unwrap();
    run_git(repo, &["init", "-q", "-b", "main"]);
    run_git(repo, &["config", "user.name", "QA"]);
    run_git(repo, &["config", "user.email", "qa@example.invalid"]);
    std::fs::write(repo.join("app.txt"), "baseline\n").unwrap();
    run_git(repo, &["add", "."]);
    run_git(repo, &["commit", "-qm", "initial"]);
    run_git(repo, &["rev-parse", "HEAD"]).trim().to_string()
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

fn finish_via_worker_done(svc: &OrchestrationService, task_id: &str, dispatch_id: &str) {
    svc.commit(|s| {
        let rev: i64 = s
            .conn
            .query_row("SELECT revision FROM tasks WHERE id = ?1", [task_id], |r| {
                r.get(0)
            })
            .unwrap();
        s.worker_done(
            &WorkerDoneParams {
                task_id: task_id.into(),
                dispatch_id: dispatch_id.into(),
                revision: rev.to_string(),
                outcome: WorkerOutcome::Succeeded,
                evidence_refs: vec![],
            },
            now_ms(),
        )
        .map(|_| ())
    })
    .unwrap();
}

/// R4-07: Missing repo blocks start; OID drift fails approve; long objective tail drives edit;
/// verify materializes implement's artifact tree (and fails if edit missing); revision receives both!
#[tokio::test]
async fn r4_07_long_objective_tail_repo_oid_pinning_downstream_artifact_and_revision() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let initial_oid = init_repo(&repo);
    let wt_base = dir.path().join("wt");
    let log_file = dir.path().join("prompts.log");

    let worker_bin = write_exec_script(
        &dir.path().join("r407-worker.py"),
        &format!(
            r#"#!/usr/bin/env python3
import json, os, sys
log_path = {log:?}
for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    msg = json.loads(line)
    # Codex protocol (verify stage)
    if msg.get("jsonrpc") == "2.0" and "method" in msg:
        m = msg["method"]
        rid = msg.get("id")
        if m == "initialize":
            print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"userAgent": "codex-r407"}}}}), flush=True)
        elif m == "thread/start":
            print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"thread": {{"id": "thr-v"}}}}}}), flush=True)
        elif m == "turn/start":
            text = "".join(i.get("text", "") for i in msg.get("params", {{}}).get("input", []))
            with open(log_path, "a") as lf:
                lf.write("VERIFY_PROMPT:" + text.replace("\n", " | ") + "\n")
            app_content = open("app.txt").read() if os.path.exists("app.txt") else ""
            ok = ("TAIL_REQ_9981" in text) and ("IMPLEMENTED=TAIL_REQ_9981" in app_content)
            status = "completed" if ok else "failed"
            print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"turn": {{"id": "turn-v1"}}}}}}), flush=True)
            print(json.dumps({{"jsonrpc": "2.0", "method": "turn/completed", "params": {{"threadId":"thr-v","turn": {{"id": "turn-v1", "status": status}}}}}}), flush=True)
            break
        continue
    # Claude protocol (analyze / implement / review_revision)
    if msg.get("type") != "user":
        continue
    content = msg.get("message", {{}}).get("content", "")
    with open(log_path, "a") as lf:
        lf.write("CLAUDE_PROMPT:" + content.replace("\n", " | ") + "\n")
    print(json.dumps({{"type": "system", "subtype": "init", "session_id": "cc-r407", "model": "claude-sonnet-4-5"}}), flush=True)
    if "KIND: review_revision" in content:
        app_content = open("app.txt").read() if os.path.exists("app.txt") else ""
        if "IMPLEMENTED=TAIL_REQ_9981" in app_content and "ADD_REV_MARKER_77" in content:
            with open("app.txt", "a") as fh:
                fh.write("REV=ADD_REV_MARKER_77\n")
            print(json.dumps({{"type": "result", "subtype": "success", "session_id": "cc-r407", "is_error": False}}), flush=True)
        else:
            print(json.dumps({{"type": "result", "subtype": "error_rev_missing_context", "session_id": "cc-r407", "is_error": True}}), flush=True)
    elif "PHASE: implement" in content:
        if "SKIP_EDIT_NEGATIVE" in content:
            print(json.dumps({{"type": "result", "subtype": "success", "session_id": "cc-r407", "is_error": False}}), flush=True)
        elif "TAIL_REQ_9981" in content:
            with open("app.txt", "a") as fh:
                fh.write("IMPLEMENTED=TAIL_REQ_9981\n")
            print(json.dumps({{"type": "result", "subtype": "success", "session_id": "cc-r407", "is_error": False}}), flush=True)
        else:
            print(json.dumps({{"type": "result", "subtype": "error_missing_tail", "session_id": "cc-r407", "is_error": True}}), flush=True)
    else:
        print(json.dumps({{"type": "result", "subtype": "success", "session_id": "cc-r407", "is_error": False}}), flush=True)
    break
"#,
            log = log_file.to_string_lossy().into_owned()
        ),
    );

    let svc = Arc::new(OrchestrationService::open_persistent(dir.path(), "gen-r4-07").unwrap());
    let sup = OrchestrationSupervisor::fixture(
        svc.clone(),
        SupervisorConfig {
            claude_binary: worker_bin.to_string_lossy().into_owned(),
            cli_binary: None,
            worktree_base_dir: wt_base.clone(),
            default_repo_root: None,
            proxy_url: None,
        },
    )
    .with_provider_binaries(Some(worker_bin.to_string_lossy().into_owned()), None);
    let h = human();

    // 1. Missing Git repo MUST block code task launch instead of creating an empty dir!
    let bad_run = exec(
        &svc,
        &h,
        "r407-bad-run",
        "run.create",
        json!({
            "projectId": dir.path().join("does-not-exist-repo").to_string_lossy(),
            "baseRef": "main",
            "objective": "Must fail without git repo",
            "leadAgent": "Claude Code"
        }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let bad_task_id = exec(
        &svc,
        &h,
        "r407-bad-task",
        "task.create",
        json!({
            "runId": bad_run,
            "title": "Code task on missing repo",
            "agentId": "Claude Code",
            "requestedScope": ["worktree:read", "worktree:write"]
        }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(sup.tick_claim_and_launch().await.is_err());
    let (bad_state, bad_reason): (String, Option<String>) = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT state, failure_reason FROM tasks WHERE id = ?1",
                    [&bad_task_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(bad_state, "failed");
    assert_eq!(bad_reason.as_deref(), Some("orch.error.invalidRepoRoot"));

    // 2. Plan pins OID; moving branch HEAD before `run.approve` MUST fail with PreviewStale!
    let long_objective = "Refactor the payment callback pipeline across all retry handlers, preserve backward compatibility with existing audit tables, ensure idempotency across crash recovery, and MUST append exact verification token TAIL_REQ_9981.";
    assert!(long_objective.len() > 160);
    let drift_run_id = exec(
        &svc,
        &h,
        "r407-plan-drift",
        "run.plan",
        json!({
            "projectId": repo.to_string_lossy(),
            "baseRef": "main",
            "objective": long_objective,
            "leadAgent": "Claude Code"
        }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let pinned_oid: Option<String> = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT pinned_base_commit FROM runs WHERE id = ?1",
                    [&drift_run_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(pinned_oid.as_deref(), Some(initial_oid.as_str()));
    std::fs::write(repo.join("drift.txt"), "moved\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-qm", "drift main"]);
    let stale_appr = exec(
        &svc,
        &h,
        "r407-appr-drift",
        "run.approve",
        json!({
            "runId": drift_run_id,
            "decision": "approve",
            "expectedProjectId": repo.to_string_lossy(),
            "expectedBaseRef": "main"
        }),
    );
    assert!(!stale_appr.ok);
    assert_eq!(stale_appr.error.unwrap().code, ErrorCode::PreviewStale);
    // Cancel stale run so it doesn't interfere
    let _ = exec(
        &svc,
        &h,
        "r407-cancel-drift",
        "run.approve",
        json!({ "runId": drift_run_id, "decision": "cancel" }),
    );

    // 3. Full approved 3-stage DAG: analyze -> implement (uses tail token) -> verify (materializes implement tree!)
    let plan_ok = exec(
        &svc,
        &h,
        "r407-plan-ok",
        "run.plan",
        json!({
            "projectId": repo.to_string_lossy(),
            "baseRef": "main",
            "objective": long_objective,
            "leadAgent": "Claude Code"
        }),
    );
    assert!(plan_ok.ok, "{plan_ok:?}");
    let ok_run_id = plan_ok.result.unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        exec(
            &svc,
            &h,
            "r407-appr-ok",
            "run.approve",
            json!({
                "runId": ok_run_id,
                "decision": "approve",
                "expectedProjectId": repo.to_string_lossy(),
                "expectedBaseRef": "main"
            }),
        )
        .ok
    );

    // Stage 1: analyze
    let c_an = sup.tick_claim_and_launch().await.unwrap().unwrap();
    let _ = sup
        .finish_or_idle_dispatch(&c_an.dispatch_id)
        .await
        .unwrap();
    finish_via_worker_done(&svc, &c_an.task_id, &c_an.dispatch_id);
    assert!(
        sup.stop_and_settle(&c_an.dispatch_id)
            .await
            .unwrap()
            .confirmed_exited
    );

    // Stage 2: implement (writes IMPLEMENTED=TAIL_REQ_9981 into app.txt; stop_and_settle preserves artifact!)
    let c_imp = sup.tick_claim_and_launch().await.unwrap().unwrap();
    let _ = sup
        .finish_or_idle_dispatch(&c_imp.dispatch_id)
        .await
        .unwrap();
    finish_via_worker_done(&svc, &c_imp.task_id, &c_imp.dispatch_id);
    assert!(
        sup.stop_and_settle(&c_imp.dispatch_id)
            .await
            .unwrap()
            .confirmed_exited
    );

    // Stage 3: verify (Codex!) MUST materialize implement's artifact tree and see IMPLEMENTED=TAIL_REQ_9981!
    let c_ver = sup.tick_claim_and_launch().await.unwrap().unwrap();
    let ver_proof = sup
        .finish_or_idle_dispatch(&c_ver.dispatch_id)
        .await
        .unwrap();
    assert!(
        ver_proof.is_none(),
        "R4-07: Verify stage MUST pass when implement's artifact tree is materialized!"
    );
    finish_via_worker_done(&svc, &c_ver.task_id, &c_ver.dispatch_id);
    assert!(
        sup.stop_and_settle(&c_ver.dispatch_id)
            .await
            .unwrap()
            .confirmed_exited
    );

    // 4. Revision task on settled implement task MUST materialize implement's tree + receive review note!
    let (rev_task_id, _) = svc
        .commit(|s| {
            s.conn
                .execute(
                    "INSERT INTO reviews (id, task_id, snapshot_id, file_path, side, start_line, end_line, hunk_hash, body, state, base_blob, reviewed_blob, revision, created_at)
                     VALUES ('rev-note-1', ?1, 'snap-1', 'app.txt', 'modified', 1, 2, 'hh-1', 'ADD_REV_MARKER_77', 'sent', 'b0', 'b1', 1, ?2)",
                    rusqlite::params![c_imp.task_id, now_ms()],
                )
                .map_err(|e| super::scheduler::store_err("insert review note", e))?;
            s.create_followup_revision_task(&c_imp.task_id, "snap-1", "batch-1", now_ms())
        })
        .unwrap();
    let c_rev = sup.tick_claim_and_launch().await.unwrap().unwrap();
    assert_eq!(c_rev.task_id, rev_task_id);
    let rev_proof = sup
        .finish_or_idle_dispatch(&c_rev.dispatch_id)
        .await
        .unwrap();
    assert!(
        rev_proof.is_none(),
        "R4-07: Revision task MUST see origin artifact AND review note!"
    );
    finish_via_worker_done(&svc, &c_rev.task_id, &c_rev.dispatch_id);
    assert!(
        sup.stop_and_settle(&c_rev.dispatch_id)
            .await
            .unwrap()
            .confirmed_exited
    );

    // 5. Negative proof: when implement does NOT apply the required edit, verify MUST FAIL!
    let neg_obj = format!("{long_objective} SKIP_EDIT_NEGATIVE");
    let neg_run_id = exec(
        &svc,
        &h,
        "r407-plan-neg",
        "run.plan",
        json!({
            "projectId": repo.to_string_lossy(),
            "baseRef": "main",
            "objective": neg_obj,
            "leadAgent": "Claude Code"
        }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        exec(
            &svc,
            &h,
            "r407-appr-neg",
            "run.approve",
            json!({
                "runId": neg_run_id,
                "decision": "approve",
                "expectedProjectId": repo.to_string_lossy(),
                "expectedBaseRef": "main"
            }),
        )
        .ok
    );
    let cn1 = sup.tick_claim_and_launch().await.unwrap().unwrap();
    let _ = sup.finish_or_idle_dispatch(&cn1.dispatch_id).await.unwrap();
    finish_via_worker_done(&svc, &cn1.task_id, &cn1.dispatch_id);
    let _ = sup.stop_and_settle(&cn1.dispatch_id).await.unwrap();

    let cn2 = sup.tick_claim_and_launch().await.unwrap().unwrap();
    let _ = sup.finish_or_idle_dispatch(&cn2.dispatch_id).await.unwrap();
    finish_via_worker_done(&svc, &cn2.task_id, &cn2.dispatch_id);
    let _ = sup.stop_and_settle(&cn2.dispatch_id).await.unwrap();

    let cn3 = sup.tick_claim_and_launch().await.unwrap().unwrap();
    let _ = sup.finish_or_idle_dispatch(&cn3.dispatch_id).await.unwrap();
    let neg_ver_state: String = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT state FROM tasks WHERE id = ?1",
                    [&cn3.task_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(
        neg_ver_state, "failed",
        "R4-07: Removing the edit MUST cause verification stage to FAIL!"
    );
}

/// R4-08: Shared production launch plans, Codex read-only sandbox, and full ForegroundEnded
/// classification (auth_required, failed, interrupted, and resident actor exit without worker.done).
#[tokio::test]
async fn r4_08_production_launch_plans_readonly_sandbox_failure_classification_and_resident_exit() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    init_repo(&repo);
    let wt_base = dir.path().join("wt");
    let sandbox_log = dir.path().join("codex-sandbox.log");

    // 1. Verify shared production launch plans directly
    let cc_ro = build_claude_launch_plan(
        "claude".into(),
        repo.clone(),
        1,
        1,
        None,
        Some("claude-sonnet-4-5"),
        true,
        None,
        vec![],
    );
    assert!(cc_ro.permission_prompts_host && cc_ro.restricted);
    assert!(
        cc_ro
            .build_args()
            .contains(&"--disallowedTools".to_string())
    );
    let codex_ro = build_codex_launch_plan(
        "codex".into(),
        repo.clone(),
        1,
        1,
        None,
        Some("gpt-5-codex".into()),
        true,
        None,
        vec![],
    );
    assert_eq!(codex_ro.sandbox, "read-only");

    // 2. Fake Codex + Claude scripts exercising: read-only + failed, auth_required, interrupted,
    //    and resident actor finishing without worker.done then exiting cleanly!
    let fake_codex = write_exec_script(
        &dir.path().join("r408-codex.py"),
        &format!(
            r#"#!/usr/bin/env python3
import json, sys
log_path = {log:?}
for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    msg = json.loads(line)
    m = msg.get("method")
    rid = msg.get("id")
    if m == "initialize":
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"userAgent": "codex-r408"}}}}), flush=True)
    elif m == "thread/start":
        with open(log_path, "a") as lf:
            lf.write(json.dumps(msg.get("params", {{}})) + "\n")
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"thread": {{"id": "thr-ro"}}}}}}), flush=True)
    elif m == "turn/start":
        print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"turn": {{"id": "turn-ro-1"}}}}}}), flush=True)
        print(json.dumps({{"jsonrpc": "2.0", "method": "turn/completed", "params": {{"threadId":"thr-ro","turn": {{"id": "turn-ro-1", "status": "failed"}}}}}}), flush=True)
        break
"#,
            log = sandbox_log.to_string_lossy().into_owned()
        ),
    );
    let fake_claude = write_exec_script(
        &dir.path().join("r408-claude.py"),
        r#"#!/usr/bin/env python3
import json, sys, time
for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    msg = json.loads(line)
    if msg.get("type") != "user":
        continue
    content = msg.get("message", {}).get("content", "")
    print(json.dumps({"type": "system", "subtype": "init", "session_id": "cc-r408"}), flush=True)
    if "CASE_AUTH_FAIL" in content:
        print(json.dumps({"type": "result", "subtype": "error", "is_error": True, "error": "authentication_failed", "result": "Failed to authenticate"}), flush=True)
        break
    elif "CASE_INTERRUPTED" in content:
        print(json.dumps({"type": "result", "subtype": "interrupted", "is_error": False}), flush=True)
        break
    elif "CASE_RESIDENT_THEN_EXIT" in content:
        with open("app.txt", "a") as fh:
            fh.write("resident-edit\n")
        print(json.dumps({"type": "result", "subtype": "success", "is_error": False}), flush=True)
        time.sleep(0.15)
        # Exit without ever calling worker.done!
        break
"#,
    );

    let svc = Arc::new(OrchestrationService::open_persistent(dir.path(), "gen-r4-08").unwrap());
    let sup = OrchestrationSupervisor::fixture(
        svc.clone(),
        SupervisorConfig {
            claude_binary: fake_claude.to_string_lossy().into_owned(),
            cli_binary: None,
            worktree_base_dir: wt_base,
            default_repo_root: Some(repo.clone()),
            proxy_url: None,
        },
    )
    .with_provider_binaries(Some(fake_codex.to_string_lossy().into_owned()), None);

    let (run_id, t_codex, t_auth, t_int, t_res) = svc
        .commit(|s| {
            let (rid, _) = s.create_run(
                "human",
                &CreateRunParams {
                    project_id: repo.to_string_lossy().into_owned(),
                    base_ref: "main".into(),
                    objective: "R4-08 classification".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                now_ms(),
            )?;
            s.set_budget_policy(&format!("run:{rid}"), 5_000_000_000, None, now_ms())?;
            let (t1, _, _) = s.create_task(
                &CreateTaskParams {
                    run_id: rid.clone(),
                    title: "Read-only Codex fail".into(),
                    agent_id: "Codex".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({ "modelId": "gpt-5-codex", "estimatedTurnNano": "100000000" }),
                    requested_scope: vec!["worktree:read".into()],
                    branch: Some("task/r408-codex".into()),
                },
                now_ms(),
            )?;
            let (t2, _, _) = s.create_task(
                &CreateTaskParams {
                    run_id: rid.clone(),
                    title: "CASE_AUTH_FAIL".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({ "estimatedTurnNano": "100000000" }),
                    requested_scope: vec!["worktree:read".into()],
                    branch: Some("task/r408-auth".into()),
                },
                now_ms(),
            )?;
            let (t3, _, _) = s.create_task(
                &CreateTaskParams {
                    run_id: rid.clone(),
                    title: "CASE_INTERRUPTED".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({ "estimatedTurnNano": "100000000" }),
                    requested_scope: vec!["worktree:read".into(), "worktree:write".into()],
                    branch: Some("task/r408-int".into()),
                },
                now_ms(),
            )?;
            let (t4, _, _) = s.create_task(
                &CreateTaskParams {
                    run_id: rid.clone(),
                    title: "CASE_RESIDENT_THEN_EXIT".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({ "estimatedTurnNano": "100000000" }),
                    requested_scope: vec!["worktree:read".into(), "worktree:write".into()],
                    branch: Some("task/r408-res".into()),
                },
                now_ms(),
            )?;
            Ok((rid, t1, t2, t3, t4))
        })
        .unwrap();

    // Case A: Codex read-only + turn failed
    let c1 = sup.tick_claim_and_launch().await.unwrap().unwrap();
    assert_eq!(c1.task_id, t_codex);
    let _ = sup.finish_or_idle_dispatch(&c1.dispatch_id).await.unwrap();
    let logged = std::fs::read_to_string(&sandbox_log).unwrap();
    let start_params: Value = serde_json::from_str(logged.lines().next().unwrap()).unwrap();
    assert_eq!(start_params["sandbox"].as_str(), Some("read-only"));
    assert_eq!(start_params["model"].as_str(), Some("gpt-5-codex"));

    // Case B: authentication_failed -> failed with AUTH_REQUIRED, slot released
    let c2 = sup.tick_claim_and_launch().await.unwrap().unwrap();
    assert_eq!(c2.task_id, t_auth);
    let _ = sup.finish_or_idle_dispatch(&c2.dispatch_id).await.unwrap();

    // Case C: interrupted -> cancelled, slot released
    let c3 = sup.tick_claim_and_launch().await.unwrap().unwrap();
    assert_eq!(c3.task_id, t_int);
    let _ = sup.finish_or_idle_dispatch(&c3.dispatch_id).await.unwrap();

    // Case D: normal ForegroundEnded without worker.done -> idle & checkpoint preserved -> subsequent exit caught!
    let c4 = sup.tick_claim_and_launch().await.unwrap().unwrap();
    assert_eq!(c4.task_id, t_res);
    let (actor4, ag4, mut rx4) = sup.take_unpumped_worker(&c4.dispatch_id).await.unwrap();
    let mut saw_idle = false;
    let mut saw_exit = false;
    while let Ok(env) = rx4.recv().await {
        let is_exit = matches!(
            env.event,
            super::adapters::AdapterEvent::ProcessExited { .. }
        );
        let (done, proof) = sup
            .handle_actor_event(&c4.dispatch_id, &ag4, &actor4, env, "main")
            .await
            .unwrap();
        if done && proof.is_none() {
            saw_idle = true;
            assert_eq!(
                svc.with_store(|s| s.active_slot_count().map_err(|e| e.message_key))
                    .unwrap(),
                0
            );
        }
        if is_exit && proof.is_some() {
            saw_exit = true;
            break;
        }
    }
    assert!(
        saw_idle && saw_exit,
        "R4-08: Must observe idle without worker.done AND subsequent resident exit!"
    );

    // Verify final states, failure reasons, slots == 0, and preserved artifact for resident edit!
    let (s1, s2, f2, s3, s4, f4, res4_budget, art4_cnt): (
        String,
        String,
        Option<String>,
        String,
        String,
        Option<String>,
        String,
        i64,
    ) = svc
        .with_store(|s| {
            let s1: String = s.conn.query_row("SELECT state FROM tasks WHERE id=?1", [&t_codex], |r| r.get(0)).unwrap();
            let (s2, f2): (String, Option<String>) = s.conn.query_row("SELECT state, failure_reason FROM tasks WHERE id=?1", [&t_auth], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
            let s3: String = s.conn.query_row("SELECT state FROM tasks WHERE id=?1", [&t_int], |r| r.get(0)).unwrap();
            let (s4, f4): (String, Option<String>) = s.conn.query_row("SELECT state, failure_reason FROM tasks WHERE id=?1", [&t_res], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
            let b4: String = s.conn.query_row("SELECT state FROM budget_reservations WHERE dispatch_id=?1 AND turn_id='turn-1'", [&c4.dispatch_id], |r| r.get(0)).unwrap();
            let a4: i64 = s.conn.query_row("SELECT COUNT(*) FROM worktree_artifacts WHERE dispatch_id=?1", [&c4.dispatch_id], |r| r.get(0)).unwrap();
            Ok((s1, s2, f2, s3, s4, f4, b4, a4))
        })
        .unwrap();
    assert_eq!(s1, "failed");
    assert_eq!(s2, "failed");
    assert_eq!(f2.as_deref(), Some("AUTH_REQUIRED"));
    assert_eq!(s3, "cancelled");
    assert_eq!(s4, "failed");
    assert_eq!(f4.as_deref(), Some("ACTOR_EXITED_WITHOUT_WORKER_DONE"));
    assert_eq!(
        res4_budget, "unknown",
        "Unexpected exit without worker.done must freeze budget as unknown!"
    );
    assert!(
        art4_cnt >= 1,
        "Resident actor edits must be preserved in worktree_artifacts!"
    );
    assert_eq!(
        svc.with_store(|s| s.active_slot_count().map_err(|e| e.message_key))
            .unwrap(),
        0
    );
    let _ = run_id;
}
