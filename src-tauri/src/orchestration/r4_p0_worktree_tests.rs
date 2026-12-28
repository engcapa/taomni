//! Round 4 P0 regression tests for R4-05 (Worktree Preservation):
//! Lossless NUL-delimited Git paths (CJK & whitespace deletions), mid-capture edit detection,
//! ref repointing to different tree OID, and index failures blocking cleanup + quarantining worktree.

use super::actor_io::ProcessExitProof;
use super::adapters::LivenessState;
use super::checkpoints::capture_git_checkpoint;
use super::contract::{
    AuthenticatedPrincipal, CreateRunParams, CreateTaskParams, ORCHESTRATION_PROTOCOL_V1,
    OrchestrationRequest,
};
use super::service::OrchestrationService;
use super::store::now_ms;
use super::worktree_mgr::WorktreeManager;
use super::worktrees::CheckpointCompleteness;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;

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
        .args(["-c", "core.quotePath=false"])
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

fn init_repo_with_tricky_paths(repo: &Path) {
    std::fs::create_dir_all(repo).unwrap();
    run_git(repo, &["init", "-q", "-b", "main"]);
    run_git(repo, &["config", "user.name", "QA"]);
    run_git(repo, &["config", "user.email", "qa@example.invalid"]);
    std::fs::write(repo.join("base.txt"), "baseline\n").unwrap();
    std::fs::write(repo.join("中文报告.txt"), "中文内容\n").unwrap();
    std::fs::write(repo.join(" leading and trailing .txt "), "space-content\n").unwrap();
    run_git(repo, &["add", "."]);
    run_git(repo, &["commit", "-qm", "init tricky paths"]);
}

/// R4-05: Lossless CJK & whitespace deletions, mid-capture edit detection, ref OID mismatch,
/// and index failure ALL block cleanup and preserve worktree in quarantine.
#[test]
fn r4_05_lossless_cjk_whitespace_deletion_mid_capture_ref_drift_and_index_failure() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    init_repo_with_tricky_paths(&repo);

    let svc = OrchestrationService::open_persistent(dir.path(), "gen-r4-05").unwrap();
    let wt_base = dir.path().join("wt");
    let mgr = WorktreeManager::default();
    let exit_ok = ProcessExitProof {
        pid: Some(1234),
        confirmed_exited: true,
        exit_code: Some(0),
        liveness: LivenessState::ExitedReclaimed,
    };

    let (run_id, _) = svc
        .commit(|s| {
            s.create_run(
                "human",
                &CreateRunParams {
                    project_id: repo.to_string_lossy().into_owned(),
                    base_ref: "main".into(),
                    objective: "R4-05 tricky paths".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                now_ms(),
            )
        })
        .unwrap();
    let _ = exec(
        &svc,
        &human(),
        "r405-slots",
        "settings.update",
        json!({ "maxConcurrentSlots": 5 }),
    );

    // Case 1: Delete CJK & leading/trailing-space files + repoint ref -> ref OID mismatch blocks cleanup!
    let (t1, _, _) = svc
        .commit(|s| {
            s.create_task(
                &CreateTaskParams {
                    run_id: run_id.clone(),
                    title: "Delete tricky files".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec!["worktree:write".into()],
                    branch: Some("task/tricky-1".into()),
                },
                now_ms(),
            )
        })
        .unwrap();
    let c1 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    let wt1 = mgr
        .provision_attempt(
            &svc,
            &wt_base,
            &repo,
            "main",
            &run_id,
            &t1,
            &c1.dispatch_id,
            "task/tricky-1",
            None,
        )
        .unwrap();

    std::fs::remove_file(wt1.worktree_path.join("中文报告.txt")).unwrap();
    std::fs::remove_file(wt1.worktree_path.join(" leading and trailing .txt ")).unwrap();
    std::fs::write(wt1.worktree_path.join("base.txt"), "edited\n").unwrap();

    let cp = capture_git_checkpoint(&wt1.worktree_path, "th-r405", "turn-1", 10).unwrap();
    assert_eq!(cp.completeness, CheckpointCompleteness::Complete);
    let tree_files_raw = run_git(
        &wt1.worktree_path,
        &["ls-tree", "-r", "-z", "--name-only", &cp.tree_oid],
    );
    let tree_files: Vec<&str> = tree_files_raw
        .split('\0')
        .filter(|s| !s.is_empty())
        .collect();
    assert!(!tree_files.contains(&"中文报告.txt"));
    assert!(!tree_files.contains(&" leading and trailing .txt "));
    assert!(tree_files.contains(&"base.txt"));

    let art1 = mgr
        .preserve_attempt_artifacts(&svc, &wt1, &t1, &c1.dispatch_id, now_ms())
        .unwrap();
    assert!(art1.fully_preserved);

    // Repoint artifact_ref to HEAD^{tree} -> safe_cleanup MUST reject & quarantine!
    let head_tree = run_git(&repo, &["rev-parse", "--verify", "HEAD^{tree}"])
        .trim()
        .to_string();
    assert_ne!(head_tree, art1.tree_oid);
    run_git(&repo, &["update-ref", &art1.artifact_ref, &head_tree]);
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE dispatches SET state = 'settled', slot_held = 0, settled_at = 1 WHERE id = ?1",
                [&c1.dispatch_id],
            )
            .map_err(|e| super::scheduler::store_err("settle", e))?;
        Ok(())
    })
    .unwrap();
    let err1 = mgr
        .safe_cleanup(&svc, &wt1.worktree_id, &exit_ok)
        .unwrap_err();
    assert_eq!(err1.message_key, "orch.error.worktreeArtifactRefMismatch");
    assert!(wt1.worktree_path.exists());

    // Case 2: Mid-capture modification -> preserve reports Inconsistent & quarantines, safe_cleanup refuses!
    let (t2, _, _) = svc
        .commit(|s| {
            s.create_task(
                &CreateTaskParams {
                    run_id: run_id.clone(),
                    title: "Mid-capture edit".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec!["worktree:write".into()],
                    branch: Some("task/tricky-2".into()),
                },
                now_ms(),
            )
        })
        .unwrap();
    let c2 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    let wt2 = mgr
        .provision_attempt(
            &svc,
            &wt_base,
            &repo,
            "main",
            &run_id,
            &t2,
            &c2.dispatch_id,
            "task/tricky-2",
            None,
        )
        .unwrap();
    std::fs::write(wt2.worktree_path.join("base.txt"), "before-mid-edit\n").unwrap();
    let art2 = mgr
        .preserve_attempt_artifacts_with_hook(
            &svc,
            &wt2,
            &t2,
            &c2.dispatch_id,
            now_ms(),
            &|wt_dir| {
                std::fs::write(wt_dir.join("base.txt"), "edited-mid-capture\n").unwrap();
            },
        )
        .unwrap();
    assert_eq!(art2.completeness, CheckpointCompleteness::Inconsistent);
    assert!(!art2.fully_preserved);
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE dispatches SET state = 'settled', slot_held = 0, settled_at = 1 WHERE id = ?1",
                [&c2.dispatch_id],
            )
            .map_err(|e| super::scheduler::store_err("settle", e))?;
        Ok(())
    })
    .unwrap();
    assert!(mgr.safe_cleanup(&svc, &wt2.worktree_id, &exit_ok).is_err());
    assert!(wt2.worktree_path.exists());
    assert_eq!(
        std::fs::read_to_string(wt2.worktree_path.join("base.txt")).unwrap(),
        "edited-mid-capture\n"
    );

    // Case 3: Index failure (unreadable file) -> MUST NOT report Complete & MUST block cleanup!
    let (t3, _, _) = svc
        .commit(|s| {
            s.create_task(
                &CreateTaskParams {
                    run_id: run_id.clone(),
                    title: "Index failure".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec!["worktree:write".into()],
                    branch: Some("task/tricky-3".into()),
                },
                now_ms(),
            )
        })
        .unwrap();
    let c3 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    let wt3 = mgr
        .provision_attempt(
            &svc,
            &wt_base,
            &repo,
            "main",
            &run_id,
            &t3,
            &c3.dispatch_id,
            "task/tricky-3",
            None,
        )
        .unwrap();
    let secret_file = wt3.worktree_path.join("unreadable.bin");
    std::fs::write(&secret_file, "cant-read").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&secret_file, std::fs::Permissions::from_mode(0o000)).unwrap();
    }
    let art3 = mgr
        .preserve_attempt_artifacts(&svc, &wt3, &t3, &c3.dispatch_id, now_ms())
        .unwrap();
    assert_ne!(art3.completeness, CheckpointCompleteness::Complete);
    assert!(!art3.fully_preserved);
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE dispatches SET state = 'settled', slot_held = 0, settled_at = 1 WHERE id = ?1",
                [&c3.dispatch_id],
            )
            .map_err(|e| super::scheduler::store_err("settle", e))?;
        Ok(())
    })
    .unwrap();
    assert!(mgr.safe_cleanup(&svc, &wt3.worktree_id, &exit_ok).is_err());
    assert!(wt3.worktree_path.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&secret_file, std::fs::Permissions::from_mode(0o644));
    }
}
