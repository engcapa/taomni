//! Real Git, kernel publication and private restore handling are hosted
//! checks. A supplied process-exit proof does not exercise a live worker.
use super::*;
use crate::orchestration::{
    actor_io::ProcessExitProof,
    adapters::LivenessState,
    contract::{ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest},
    worktree_mgr::tests::{init_git_repo, mark_dispatch_settled},
};
use std::os::unix::fs::PermissionsExt;

#[tokio::test]
#[ignore = "Requires an isolated Linux QA checkout, real Git, openat2 and anonymous files"]
async fn orchestration_native_worktree_input_copies_only_the_selected_public_sample_after_approval()
{
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for fault in [
        "approved", "replaced", "existing", "changed", "revoked", "lost",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("project");
        let profile = base.join("data");
        crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
        fs::create_dir(&root).unwrap();
        init_git_repo(&root);
        let git = |args: &[&str]| WorktreeManager::run_safe_git(&root, args).unwrap();
        fs::write(root.join(".gitignore"), "local.sample\nother.example\n").unwrap();
        fs::write(root.join(CONFIG), RAW).unwrap();
        fs::set_permissions(root.join(NAME), fs::Permissions::from_mode(0o600)).unwrap();
        put(&root, SECOND, "not selected");
        git(&["add", ".gitignore", CONFIG]);
        git(&[
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "second sample",
        ]);
        let head = git(&["rev-parse", "HEAD"]);
        let owner = Arc::new(OrchestrationService::open_persistent(&profile, "g").unwrap());
        let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let send = |command: &str, params: Value| {
            let reply = owner.execute(
                &human,
                OrchestrationRequest {
                    protocol: ORCHESTRATION_PROTOCOL_V1.to_owned(),
                    request_id: Uuid::new_v4().to_string(),
                    command: command.into(),
                    params,
                },
            );
            assert!(reply.ok, "{command} {:?}", reply.error);
            reply.result.unwrap()
        };
        let plan = send(
            "run.plan",
            json!({"projectId":root,"baseRef":"main","objective":"inspect samples","leadAgent":"Codex"}),
        );
        let run = plan["runId"].as_str().unwrap();
        let task = plan["taskId"].as_str().unwrap();
        let entry = owner.subscribe("main").unwrap();
        let sub = entry.subscription_id;
        let revision = entry
            .tasks
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == task)
            .unwrap()["revision"]
            .clone();
        let request = |input: Value| {
            serde_json::from_value::<Request>(json!({
            "generation":"g","subscriptionId":sub,"taskId":task,"runId":run,"revision":revision,"input":input
        })).unwrap()
        };
        let list = execute(owner.clone(), "main", request(json!({"type":"list"})))
            .await
            .unwrap();
        let catalog = &list["result"]["catalog"];
        assert_eq!(catalog["files"], json!([NAME, SECOND]));
        assert_eq!(catalog["commit"], head);
        assert!(!list.to_string().contains(TEXT));
        let read = json!({"type":"read","manifest":catalog["manifest"],"index":0,"confirmed":true});
        assert!(
            execute(owner.clone(), "other", request(read.clone()))
                .await
                .is_err()
        );
        let view = execute(owner.clone(), "main", request(read)).await.unwrap();
        let result = &view["result"];
        assert_eq!(result["text"], TEXT);
        let grant = send(
            "run.approve",
            json!({"decision":"approve","runId":run,"expectedProjectId":root,
            "expectedBaseRef":"main","approvedScope":["worktree:read"],"worktreeInput":{
                "review":result["review"],"taskId":task,"manifest":catalog["manifest"],"index":0,
                "sha256":result["sha256"],"confirmed":true,"public":true}}),
        );
        assert_eq!(grant["worktreeInput"]["copied"], false);
        assert_eq!(grant["affectedTasks"], 3);
        assert!(owner.unsubscribe_window(&sub, "main"));
        let claim = owner.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
        let manager = WorktreeManager::default();
        let mut checkout = manager
            .provision_attempt(
                &owner,
                &base.join("worktrees"),
                &root,
                &head,
                run,
                task,
                &claim.dispatch_id,
                &format!("task/{run}/analyze"),
                None,
            )
            .unwrap();
        let path = checkout.worktree_path.clone();
        assert!(checkout.copied_ignored.is_empty());
        assert!(!path.join(NAME).exists());
        assert!(!path.join(SECOND).exists());
        match fault{
            "replaced"=>{fs::rename(root.join(NAME),root.join("older")).unwrap();put(&root,NAME,TEXT);},
            "existing"=>put(&path,NAME,"user copy"),
            "revoked"=>{owner.on_vault_locked(now_ms()).unwrap();owner.on_vault_unlocked();},
            "lost"=>owner.store_guard().unwrap().conn.execute_batch(
                "CREATE TEMP TRIGGER fail_copy BEFORE INSERT ON audit_log WHEN NEW.decision='copied'
                 BEGIN SELECT RAISE(ABORT,'stop'); END;").unwrap(),
            _=>{}
        }
        let outcome = prepare(&manager, &owner, &claim, true, Some(&mut checkout));
        assert!(!path.join(SECOND).exists());
        assert_eq!(fs::read_to_string(root.join(NAME)).unwrap(), TEXT);
        let quarantine = || {
            owner
                .store_guard()
                .unwrap()
                .conn
                .query_row(
                    "SELECT quarantined FROM worktrees WHERE id=?1",
                    [&checkout.worktree_id],
                    |r| r.get::<_, bool>(0),
                )
                .unwrap()
        };
        match fault {
            "approved" | "changed" => {
                outcome.unwrap();
                assert!(!quarantine());
                assert_eq!(checkout.copied_ignored, [NAME]);
                assert_eq!(
                    fs::read_to_string(path.join("local.sample")).unwrap(),
                    "safe-config"
                );
                assert_eq!(
                    fs::metadata(path.join(NAME)).unwrap().permissions().mode() & 0o777,
                    0o600
                );
                if fault == "changed" {
                    fs::rename(path.join(NAME), base.join("old-copy")).unwrap();
                    put(&path, NAME, TEXT);
                }
                mark_dispatch_settled(&owner, &claim.dispatch_id);
                let cleaned = manager.safe_cleanup(
                    &owner,
                    &checkout.worktree_id,
                    &ProcessExitProof {
                        confirmed_exited: true,
                        liveness: LivenessState::ExitedReclaimed,
                        exit_code: Some(0),
                        pid: None,
                    },
                );
                if fault == "approved" {
                    cleaned.unwrap();
                    assert!(!path.exists());
                } else {
                    assert!(cleaned.is_err());
                    assert!(quarantine());
                    assert_eq!(fs::read_to_string(path.join(NAME)).unwrap(), TEXT);
                }
            }
            _ => {
                assert!(outcome.is_err());
                assert!(quarantine());
                if fault == "existing" {
                    assert_eq!(fs::read_to_string(path.join(NAME)).unwrap(), "user copy");
                } else if fault == "lost" {
                    assert_eq!(fs::read_to_string(path.join(NAME)).unwrap(), TEXT);
                } else {
                    assert!(!path.join(NAME).exists());
                }
            }
        }
        assert_eq!(git(&["rev-parse", "HEAD"]), head);
        assert_eq!(
            fs::read_to_string(root.join("app.txt")).unwrap(),
            "user-uncommitted-draft\n"
        );
    }
}
