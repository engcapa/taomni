//! Round 5 P0 regression tests (R5-06):
//! Strict DAG upstream artifact integrity (succeeded settled dispatch, complete, unquarantined,
//! valid `artifact_ref` resolving to `tree_oid`); blocks downstream verify on any defect!

use super::contract::{
    AuthenticatedPrincipal, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest, WorkerDoneParams,
    WorkerOutcome,
};
use super::service::OrchestrationService;
use super::store::now_ms;
use super::supervisor::{OrchestrationSupervisor, SupervisorConfig};
use rusqlite::params;
use serde_json::{Value, json};
use std::path::Path;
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

fn run_git(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .current_dir(repo)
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
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn write_verify_worker(path: &Path) -> String {
    let body = r#"#!/usr/bin/env python3
import json, os, sys
for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    msg = json.loads(line)
    if msg.get("type") != "user":
        continue
    content = msg.get("message", {}).get("content", "")
    print(json.dumps({"type": "system", "subtype": "init", "session_id": "cc-r506", "model": "claude-sonnet-4-5"}), flush=True)
    if "PHASE: implement" in content:
        with open("impl.txt", "w") as fh:
            fh.write("UPSTREAM_IMPLEMENT_OK\n")
        print(json.dumps({"type": "result", "subtype": "success", "session_id": "cc-r506", "is_error": False}), flush=True)
    elif "PHASE: verify" in content:
        # Must observe upstream materialized file; if launched on stale base, we also assert it never ran!
        ok = os.path.exists("impl.txt") and "UPSTREAM_IMPLEMENT_OK" in open("impl.txt").read()
        print(json.dumps({"type": "result", "subtype": "success" if ok else "error_missing_impl", "session_id": "cc-r506", "is_error": not ok}), flush=True)
    else:
        print(json.dumps({"type": "result", "subtype": "success", "session_id": "cc-r506", "is_error": False}), flush=True)
    break
"#;
    std::fs::write(path, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path.to_string_lossy().into_owned()
}

#[tokio::test]
async fn r5_06_dag_downstream_verify_blocks_missing_partial_inconsistent_quarantined_and_drifted_artifacts()
 {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-q", "-b", "main", "--template="]);
    std::fs::write(repo.join("base.txt"), "base\n").unwrap();
    run_git(&repo, &["add", "."]);
    let _ = run_git(&repo, &["commit", "-qm", "init"]);
    let base_tree = run_git(&repo, &["rev-parse", "HEAD^{tree}"]);
    let worker_bin = write_verify_worker(&dir.path().join("r506-worker.py"));

    let svc = Arc::new(OrchestrationService::open_persistent(dir.path(), "gen-r5-06").unwrap());
    let sup = OrchestrationSupervisor::fixture(
        svc.clone(),
        SupervisorConfig {
            claude_binary: worker_bin,
            cli_binary: None,
            worktree_base_dir: dir.path().join("wt"),
            default_repo_root: None,
            proxy_url: None,
        },
    );
    let h = human();
    let run_id = exec(
        &svc,
        &h,
        "r506-run",
        "run.create",
        json!({ "projectId": repo.to_string_lossy(), "baseRef": "main", "objective": "R5-06 DAG integrity", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();

    // Keep Run active across all downstream verify sub-cases via a planOnly anchor task.
    let _anchor = exec(
        &svc,
        &h,
        "r506-anchor",
        "task.create",
        json!({
            "runId": run_id,
            "title": "Run anchor",
            "agentId": "Claude Code",
            "spec": { "planOnly": true, "role":"coordinator" },
            "requestedScope":["worktree:read","worktree:write","delegate.task"]
        }),
    );

    let imp_tid = exec(
        &svc,
        &h,
        "r506-imp",
        "task.create",
        json!({
            "runId": run_id,
            "title": "Implement step",
            "parentTaskId":_anchor.result.unwrap()["taskId"],
            "agentId": "Claude Code",
            "spec": { "phase": "implement" },
            "requestedScope": ["worktree:read", "worktree:write"]
        }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();

    // Complete upstream `implement` task legitimately so we have a real preserved artifact row!
    let c_imp = sup.tick_claim_and_launch().await.unwrap().unwrap();
    let _ = sup
        .finish_or_idle_dispatch(&c_imp.dispatch_id)
        .await
        .unwrap();
    svc.commit(|s| {
        let rev: i64 = s
            .conn
            .query_row(
                "SELECT revision FROM tasks WHERE id = ?1",
                [&imp_tid],
                |r| r.get(0),
            )
            .unwrap();
        s.worker_done(
            &WorkerDoneParams {
                task_id: imp_tid.clone(),
                dispatch_id: c_imp.dispatch_id.clone(),
                revision: rev.to_string(),
                outcome: WorkerOutcome::Succeeded,
                evidence_refs: vec!["ok".into()],
            },
            now_ms(),
        )
        .map(|_| ())
    })
    .unwrap();
    assert!(
        sup.stop_and_settle(&c_imp.dispatch_id)
            .await
            .unwrap()
            .confirmed_exited
    );

    let (orig_wt_id, orig_art_ref, orig_tree_oid): (String, String, String) = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT worktree_id, artifact_ref, tree_oid FROM worktree_artifacts WHERE task_id = ?1",
                    [&imp_tid],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();

    let try_verify = |tag: &str| {
        let svc_c = svc.clone();
        let sup_ref = &sup;
        let run_c = run_id.clone();
        let imp_c = imp_tid.clone();
        let tag_s = tag.to_string();
        async move {
            let resp = exec(
                &svc_c,
                &human(),
                &format!("r506-v-{tag_s}"),
                "task.create",
                json!({
                    "runId": run_c,
                    "title": format!("Verify {tag_s}"),
                    "agentId": "Claude Code",
                    "dependsOn": [imp_c],
                    "spec": { "phase": "verify" },
                    "requestedScope": ["worktree:read"]
                }),
            );
            assert!(resp.ok, "create verify {tag_s}: {resp:?}");
            let v_tid = resp.result.unwrap()["taskId"].as_str().unwrap().to_string();
            let res = sup_ref.tick_claim_and_launch().await;
            (v_tid, res)
        }
    };

    // Case 1: `completeness = 'partial'` + non-empty `skipped_json` MUST block downstream verify!
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE worktree_artifacts SET completeness = 'partial', skipped_json = '[\"oversized:big.bin\"]' WHERE worktree_id = ?1",
                [&orig_wt_id],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();
    let (v1, r1) = try_verify("partial").await;
    assert_eq!(
        r1.unwrap_err().message_key,
        "orch.error.upstreamArtifactIncomplete"
    );
    let v1_state: String = svc
        .with_store(|s| {
            s.conn
                .query_row("SELECT state FROM tasks WHERE id = ?1", [&v1], |r| r.get(0))
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(v1_state, "failed");

    // Case 2: `completeness = 'inconsistent'` MUST block downstream verify!
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE worktree_artifacts SET completeness = 'inconsistent', skipped_json = '[]' WHERE worktree_id = ?1",
                [&orig_wt_id],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();
    let (_, r2) = try_verify("inconsistent").await;
    assert_eq!(
        r2.unwrap_err().message_key,
        "orch.error.upstreamArtifactIncomplete"
    );

    // Case 3: `worktrees.quarantined = 1` MUST block downstream verify!
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE worktree_artifacts SET completeness = 'complete', skipped_json = '[]' WHERE worktree_id = ?1",
                [&orig_wt_id],
            )
            .unwrap();
        s.conn
            .execute(
                "UPDATE worktrees SET quarantined = 1 WHERE id = ?1",
                [&orig_wt_id],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();
    let (_, r3) = try_verify("quarantined").await;
    assert_eq!(
        r3.unwrap_err().message_key,
        "orch.error.upstreamArtifactQuarantined"
    );

    // Case 4: `artifact_ref` repointed to base_tree (mismatched vs saved `tree_oid`) MUST block!
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE worktrees SET quarantined = 0 WHERE id = ?1",
                [&orig_wt_id],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();
    run_git(&repo, &["update-ref", &orig_art_ref, &base_tree]);
    let (_, r4) = try_verify("ref-drift").await;
    assert_eq!(
        r4.unwrap_err().message_key,
        "orch.error.upstreamArtifactRefMismatch"
    );
    run_git(&repo, &["update-ref", &orig_art_ref, &orig_tree_oid]);

    // Case 5: Artifact bound to a FAILED dispatch MUST block!
    svc.commit(|s| {
        s.conn
            .execute(
                "INSERT INTO dispatches (id, task_id, attempt_seq, agent_id, environment_id, worktree_id, grant_set_id, epoch, state, outcome, submission, slot_held, created_at, settled_at)
                 VALUES ('disp-failed-r506', ?1, 0, 'Claude Code', 'local', ?2, 'g-f', 1, 'settled', 'failed', 'accepted', 0, 1, 2)",
                params![imp_tid, orig_wt_id],
            )
            .unwrap();
        s.conn
            .execute(
                "UPDATE worktree_artifacts SET dispatch_id = 'disp-failed-r506' WHERE worktree_id = ?1",
                [&orig_wt_id],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();
    let (_, r5) = try_verify("failed-dispatch").await;
    assert_eq!(
        r5.unwrap_err().message_key,
        "orch.error.upstreamArtifactDispatchMismatch"
    );

    // Case 6: Missing artifact row MUST block downstream verify!
    svc.commit(|s| {
        s.conn
            .execute(
                "DELETE FROM worktree_artifacts WHERE worktree_id = ?1",
                [&orig_wt_id],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();
    let (_, r6) = try_verify("missing").await;
    assert_eq!(
        r6.unwrap_err().message_key,
        "orch.error.upstreamArtifactMissing"
    );

    // Case 7: Restore intact verified artifact -> verify launches, observes `impl.txt`, & succeeds!
    svc.commit(|s| {
        s.conn
            .execute(
                "INSERT INTO worktree_artifacts
                 (worktree_id, task_id, dispatch_id, artifact_ref, tree_oid, dirty_preserved, snapshot_id, preserved_at_ms, completeness, skipped_json, status_fingerprint)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, NULL, ?6, 'complete', '[]', 'fp-ok')",
                params![orig_wt_id, imp_tid, c_imp.dispatch_id, orig_art_ref, orig_tree_oid, now_ms()],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();
    let (v_ok, r_ok) = try_verify("valid").await;
    let claim_ok = r_ok
        .expect("R5-06: valid verified upstream artifact MUST allow downstream verify!")
        .unwrap();
    let ver_proof = sup
        .finish_or_idle_dispatch(&claim_ok.dispatch_id)
        .await
        .unwrap();
    assert!(
        ver_proof.is_none(),
        "R5-06: verify worker must succeed after materializing upstream impl.txt!"
    );
    svc.commit(|s| {
        let rev: i64 = s
            .conn
            .query_row("SELECT revision FROM tasks WHERE id = ?1", [&v_ok], |r| {
                r.get(0)
            })
            .unwrap();
        s.worker_done(
            &WorkerDoneParams {
                task_id: v_ok,
                dispatch_id: claim_ok.dispatch_id.clone(),
                revision: rev.to_string(),
                outcome: WorkerOutcome::Succeeded,
                evidence_refs: vec!["verified".into()],
            },
            now_ms(),
        )
        .map(|_| ())
    })
    .unwrap();
    assert!(
        sup.stop_and_settle(&claim_ok.dispatch_id)
            .await
            .unwrap()
            .confirmed_exited
    );
}
