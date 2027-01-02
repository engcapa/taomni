//! Disposable hosted Git only. The test supplies the exit evidence and
//! dispatch outcomes. No provider, external account or remote is used.
use super::*;
use crate::orchestration::{
    adapters::LivenessState,
    contract::{CreateRunParams, WorkerDoneParams, WorkerOutcome},
    races::{create_multi_model_race, select_race_winner},
};
use std::fs;

#[test]
#[ignore = "Requires the disposable hosted Linux Git fixture"]
fn orchestration_native_race_cleanup_retains_open_and_unselected_changes() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let root = base.join("repo");
    fs::create_dir(&root).unwrap();
    let git = |cwd: &Path, args: &[&str]| WorktreeManager::run_safe_git(cwd, args).unwrap();
    let commit = |cwd: &Path| {
        git(
            cwd,
            &[
                "-c",
                "user.name=QA",
                "-c",
                "user.email=qa@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qam",
                "fixture",
            ],
        )
    };
    git(&root, &["init", "-q", "-b", "main"]);
    fs::write(root.join("guide.txt"), "base").unwrap();
    git(&root, &["add", "guide.txt"]);
    commit(&root);
    let original = git(&root, &["rev-parse", "HEAD"]);
    fs::write(root.join("guide.txt"), "owner draft").unwrap();
    let service = OrchestrationService::open_in_memory("race").unwrap();
    let (run, _) = service
        .commit(|s| {
            s.create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: root.to_str().unwrap().into(),
                    base_ref: "main".into(),
                    objective: "Compare drafts".into(),
                    lead_agent: "Codex".into(),
                    policy_ref: None,
                },
                now_ms(),
            )
        })
        .unwrap();
    let manager = WorktreeManager::default();
    let race = create_multi_model_race(
        &service,
        &manager,
        &base.join("race"),
        &root,
        &run,
        "main",
        "Compare drafts",
        &["Claude Code", "Codex", "ACP · Gemini"],
        500_000_000,
        now_ms(),
    )
    .unwrap();
    let exit = ProcessExitProof {
        confirmed_exited: true,
        liveness: LivenessState::ExitedReclaimed,
        exit_code: Some(0),
        pid: None,
    };
    let mut retained = Vec::new();
    for _ in 0..3 {
        let claim = service.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
        let index = race
            .contestants
            .iter()
            .position(|m| m.task_id == claim.task_id)
            .unwrap();
        let member = &race.contestants[index];
        // A later attempt can own a separate checkout even when the
        // original race directory is still registered to that task.
        let wt = if index == 2 {
            manager
                .provision_attempt(
                    &service,
                    &base.join("later"),
                    &root,
                    &original,
                    &run,
                    &member.task_id,
                    &claim.dispatch_id,
                    &member.branch,
                    None,
                )
                .unwrap()
        } else {
            let id = member
                .worktree_path
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned();
            service.commit(|s|{
                let n=s.conn.execute("UPDATE worktrees SET owner_dispatch_id=?1 WHERE id=?2 AND task_id=?3 AND owner_dispatch_id IS NULL",
                    params![claim.dispatch_id,id,member.task_id]).unwrap();
                assert_eq!(n,1);
                Ok(())
            }).unwrap();
            ProvisionedWorktree {
                worktree_id: id,
                repo_root: root.clone(),
                worktree_path: member.worktree_path.clone(),
                branch: member.branch.clone(),
                base_commit: original.clone(),
                setup_config: None,
                copied_ignored: vec![],
            }
        };
        service
            .commit(|s| s.mark_dispatch_active(&claim.dispatch_id, now_ms()))
            .unwrap();
        let cwd = &wt.worktree_path;
        match index {
            0 => {
                fs::write(cwd.join("guide.txt"), "changed").unwrap();
                fs::write(cwd.join("draft.txt"), "keep").unwrap();
            }
            1 => {}
            _ => {
                fs::write(cwd.join("guide.txt"), "committed").unwrap();
                commit(cwd);
                assert!(git(cwd, &["status", "--porcelain"]).is_empty());
                assert_ne!(git(cwd, &["rev-parse", "HEAD"]), original);
            }
        }
        service
            .commit(|s| {
                let revision = s
                    .conn
                    .query_row(
                        "SELECT revision FROM tasks WHERE id=?1",
                        [&claim.task_id],
                        |r| r.get::<_, i64>(0),
                    )
                    .unwrap()
                    .to_string();
                s.worker_done(
                    &WorkerDoneParams {
                        task_id: claim.task_id.clone(),
                        dispatch_id: claim.dispatch_id.clone(),
                        revision,
                        outcome: WorkerOutcome::Succeeded,
                        evidence_refs: vec![],
                    },
                    now_ms(),
                )?;
                Ok(())
            })
            .unwrap();
        let art = manager
            .preserve_attempt_artifacts(
                &service,
                &wt,
                &member.task_id,
                &claim.dispatch_id,
                now_ms(),
            )
            .unwrap();
        assert!(art.fully_preserved);
        service
            .commit(|s| s.confirm_stop(&claim.dispatch_id, now_ms()))
            .unwrap();
        let result = manager.safe_cleanup(&service, &wt.worktree_id, &exit);
        if index == 1 {
            result.unwrap();
            assert!(!cwd.exists());
        } else {
            assert_eq!(
                result.unwrap_err().message_key,
                "orch.error.raceWorktreePreserved"
            );
            retained.push((index, wt, art));
        }
    }
    let winner = &race.contestants[1].task_id;
    let receipt = service
        .commit(|s| select_race_winner(s, &race.race_id, winner, &race.contestants, now_ms()))
        .unwrap();
    assert_eq!(receipt.winner_task_id, *winner);
    assert_eq!(retained.len(), 2);
    for (index, wt, art) in retained {
        assert_eq!(
            manager
                .safe_cleanup(&service, &wt.worktree_id, &exit)
                .unwrap_err()
                .message_key,
            "orch.error.raceWorktreePreserved"
        );
        let content = if index == 0 {
            assert_eq!(
                fs::read_to_string(wt.worktree_path.join("draft.txt")).unwrap(),
                "keep"
            );
            "changed"
        } else {
            "committed"
        };
        assert_eq!(
            fs::read_to_string(wt.worktree_path.join("guide.txt")).unwrap(),
            content
        );
        assert_eq!(
            git(&root, &["rev-parse", "--verify", &art.artifact_ref]),
            art.tree_oid
        );
        let store = service.store_guard().unwrap();
        assert!(checkout(&store, &wt.worktree_id).is_ok());
    }
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), original);
    assert_eq!(
        fs::read_to_string(root.join("guide.txt")).unwrap(),
        "owner draft"
    );
}
