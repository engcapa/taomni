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
        run(fault, false).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Requires managed Linux Git, bwrap, Python, Node and real process evidence"]
async fn orchestration_native_worktree_setup_reviews_a_pinned_script_before_releasing_its_output() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for fault in [
        "approved", "node", "refused", "unsafe", "changed", "existing", "revoked", "lost",
        "cancel", "nonzero",
    ] {
        run(fault, true).await;
    }
}

async fn run(fault: &str, generated: bool) {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("project");
    let profile = base.join("data");
    crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
    fs::create_dir(&root).unwrap();
    init_git_repo(&root);
    let git = |args: &[&str]| WorktreeManager::run_safe_git(&root, args).unwrap();
    fs::write(root.join(".gitignore"), "local.sample\nother.example\n").unwrap();
    let script = if fault == "node" {
        "import fs from 'node:fs'; if (fs.existsSync('/review/app.txt') || process.cwd() !== '/review/tools') process.exit(10); process.stdout.write('safe-config');"
    } else if fault == "unsafe" {
        "print('a' * 8193)"
    } else if fault == "cancel" {
        "import time; time.sleep(30)"
    } else if fault == "nonzero" {
        "raise SystemExit(7)"
    } else {
        "import os\nassert os.getcwd() == '/review/tools'\nassert not os.path.exists('/review/app.txt')\nassert not os.path.exists('/review/.git')\nprint('safe-config', end='')"
    };
    let filename = if fault == "node" {
        "generate.mjs"
    } else {
        "generate.py"
    };
    let source = root.join("tools").join(filename);
    if generated {
        let (program, args) = if fault == "node" {
            ("node", vec!["--no-addons", filename])
        } else {
            ("python3", vec!["-I", "-B", "-S", filename])
        };
        fs::create_dir(root.join("tools")).unwrap();
        fs::write(&source, script).unwrap();
        fs::write(
            root.join(CONFIG),
            json!({"copyIgnored":[SECOND],"setup":[{
                "program":program,"args":args,"relativeCwd":"tools",
                "reviewedOutput":{"isolation":"linux-offline-v1","file":NAME}
            }]})
            .to_string(),
        )
        .unwrap();
        git(&["add", "tools"]);
    } else {
        fs::write(root.join(CONFIG), RAW).unwrap();
    }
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
    if generated {
        fs::write(&source, "raise SystemExit(26)").unwrap();
    }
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
    let list = execute(
        owner.clone(),
        "main",
        request(json!({"type":if generated{"listSetup"}else{"list"}})),
    )
    .await
    .unwrap();
    let catalog = &list["result"]["catalog"];
    if generated {
        assert_eq!(catalog["files"], json!([NAME]));
        assert!(!list.to_string().contains(script));
    } else {
        assert_eq!(catalog["files"], json!([NAME, SECOND]));
    }
    assert_eq!(catalog["commit"], head);
    assert!(!list.to_string().contains(TEXT));
    let read = json!({"type":if generated{"readSetup"}else{"read"},"manifest":catalog["manifest"],"index":0,"confirmed":true});
    assert!(
        execute(owner.clone(), "other", request(read.clone()))
            .await
            .is_err()
    );
    let view = execute(owner.clone(), "main", request(read)).await.unwrap();
    let mut result = view["result"].clone();
    if generated {
        assert_eq!(result["status"], "script");
        assert_eq!(result["text"], script);
        let mut generate = json!({"type":"runSetup","review":result["review"],"manifest":catalog["manifest"],"index":0,
                "sha256":result["sha256"],"offline":false,"confirmed":true});
        assert!(
            execute(owner.clone(), "main", request(generate.clone()))
                .await
                .is_err()
        );
        if fault == "refused" {
            execute(
                owner.clone(),
                "main",
                request(json!({"type":"dismiss","review":result["review"]})),
            )
            .await
            .unwrap();
            generate["offline"] = json!(true);
            assert!(
                execute(owner.clone(), "main", request(generate))
                    .await
                    .is_err()
            );
            assert_eq!(
                owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .query_row(
                        "SELECT COUNT(*) FROM audit_log WHERE policy='worktree.setup.linux.v1'",
                        [],
                        |r| r.get::<_, u32>(0)
                    )
                    .unwrap(),
                0
            );
            return;
        }
        generate["offline"] = json!(true);
        let op = tokio::spawn(execute(owner.clone(), "main", request(generate.clone())));
        if fault == "cancel" {
            tokio::time::timeout(std::time::Duration::from_secs(5),async {
                    loop {
                        if owner.store_guard().unwrap().conn.query_row(
                        "SELECT COUNT(*) FROM audit_log WHERE policy='worktree.setup.linux.v1' AND decision='authorized'",
                        [],|r|r.get::<_,u32>(0)).unwrap()==1 {break;}
                        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                    }
                }).await.unwrap();
            execute(
                owner.clone(),
                "main",
                request(json!({"type":"dismiss","review":result["review"]})),
            )
            .await
            .unwrap();
            assert!(op.await.unwrap().is_err());
            return;
        }
        let finished = op.await.unwrap().unwrap();
        assert!(
            execute(owner.clone(), "main", request(generate))
                .await
                .is_err()
        );
        assert_eq!(fs::read_to_string(&source).unwrap(), "raise SystemExit(26)");
        assert_eq!(fs::read_to_string(root.join(NAME)).unwrap(), TEXT);
        if matches!(fault, "unsafe" | "nonzero") {
            assert_eq!(
                finished["result"]["status"],
                if fault == "unsafe" {
                    "rejected"
                } else {
                    "failed"
                }
            );
            assert!(finished["result"].get("text").is_none());
            assert!(finished["result"].get("review").is_none());
            return;
        }
        assert_eq!(finished["result"]["status"], "review");
        assert_eq!(finished["result"]["generated"]["exit"], 0);
        assert_eq!(
            finished["result"]["generated"]["scriptSha256"],
            result["sha256"]
        );
        assert_ne!(finished["result"]["review"], result["review"]);
        result = finished["result"].clone();
    }
    assert_eq!(result["text"], TEXT);
    let mut input = json!({"review":result["review"],"taskId":task,"manifest":catalog["manifest"],"index":0,
                "sha256":result["sha256"],"confirmed":true,"public":true});
    if generated {
        input["generated"] = result["generated"].clone();
    }
    let grant = send(
        "run.approve",
        json!({"decision":"approve","runId":run,"expectedProjectId":root,
            "expectedBaseRef":"main","approvedScope":["worktree:read"],"worktreeInput":input}),
    );
    if generated {
        assert_eq!(grant["worktreeInput"]["generated"], result["generated"]);
    }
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
        "approved" | "node" | "changed" => {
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
            if matches!(fault, "approved" | "node") {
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
