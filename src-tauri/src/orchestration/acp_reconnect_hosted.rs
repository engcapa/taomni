//! A full supervisor claim, isolated program, handover and original task
//! approval. Only the hosted job supplies this disposable program and CLI.
use super::*;
use crate::orchestration::{
    contract::{AnswerQuestionParams, AskQuestionParams, CreateRunParams},
    listener::Listener,
    supervisor::SupervisorConfig,
    supervisor_loop::spawn_worker_pump,
};
use std::{fs, process::Command};
use tokio_util::sync::CancellationToken;

async fn until(mut check: impl FnMut() -> bool) {
    timeout(Duration::from_secs(25), async {
        while !check() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("missing supervised ACP transition");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Hosted Linux namespaces, actual paired CLI and two isolated pinned ACP processes"]
async fn orchestration_native_acp_reconnects_without_repeating_the_inserted_message() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert!(acp_peer::Pin::configured().unwrap().active_resume());
    assert!(acp_peer::Pin::configured().unwrap().resident_resume());
    for (followup, bad_replay) in [(false, false), (false, true), (true, false), (true, true)] {
        let temp =
            crate::orchestration::store::snapshot::temporary(&std::env::temp_dir(), "acp-replay-")
                .unwrap();
        let root = temp.path().canonicalize().unwrap();
        let repo = root.join("source");
        fs::create_dir(&repo).unwrap();
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec![
                "-c",
                "user.name=QA",
                "-c",
                "user.email=qa@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "--allow-empty",
                "-qm",
                "test",
            ],
        ] {
            assert!(
                Command::new("git")
                    .current_dir(&repo)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let data = root.join("profile");
        crate::orchestration::store::snapshot::Directory::create(&data).unwrap();
        let service = Arc::new(OrchestrationService::open_persistent(&data, "g").unwrap());
        let socket = Listener::start(&service).unwrap();
        let cli = PathBuf::from(std::env::var_os("TAOMNI_QA_CLI").unwrap())
            .canonicalize()
            .unwrap();
        let runtime = Arc::new(
            OrchestrationSupervisor::new(
                service.clone(),
                SupervisorConfig {
                    claude_binary: String::new(),
                    cli_binary: Some(cli),
                    worktree_base_dir: root.join("worktrees"),
                    default_repo_root: None,
                    proxy_url: None,
                },
            )
            .with_provider_binaries(None, Some(std::env::var("TAOMNI_ORCH_ACP_BIN").unwrap())),
        );
        let id = service
            .commit(|s| {
                let project = repo.to_str().unwrap();
                let (run, task, _) = s.create_plan(
                    "desktop-human",
                    &CreateRunParams {
                        project_id: project.into(),
                        lead_agent: "acp-v2".into(),
                        base_ref: "main".into(),
                        objective: if followup && bad_replay {
                            "RESIDENT_FAIL_REPLAY"
                        } else if followup {
                            "RESIDENT_SECOND"
                        } else if bad_replay {
                            "FAIL_REPLAY"
                        } else {
                            "reconnect"
                        }
                        .into(),
                        policy_ref: None,
                    },
                    now_ms(),
                )?;
                s.approve_or_cancel_plan(
                    &run,
                    "desktop-human",
                    "approve",
                    Some(project),
                    Some("main"),
                    Some(&["worktree:read".into()]),
                    now_ms(),
                )?;
                Ok(task)
            })
            .unwrap();
        let c = runtime.tick_claim_and_launch().await.unwrap().unwrap();
        assert_eq!(id, c.task_id);
        let cancel = CancellationToken::new();
        let pump = spawn_worker_pump(runtime.clone(), c.dispatch_id.clone(), cancel.clone())
            .await
            .unwrap();
        let snapshot = || {
            let store = service.store_guard().unwrap();
            let view = store
                .build_snapshot_for_window("local".into(), "main", true)
                .unwrap();
            let task = view
                .tasks
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["id"] == id)
                .unwrap();
            assert!(!task.to_string().contains("message-qa"));
            assert!(!task.to_string().contains("session-qa"));
            task.clone()
        };
        until(|| snapshot()["acpInterruption"] == "available").await;
        let review = |answer: Value| {
            execute_live(&service,&runtime,"main",serde_json::from_value(
            json!({"generation":"g","taskId":id,"dispatchId":c.dispatch_id,"foreground":true,"answer":answer})
        ).unwrap())
        };
        let home = data.join("provider-homes").join(&c.dispatch_id);
        if followup {
            let id = service
                .commit(|s| {
                    s.ask_question(
                        &AskQuestionParams {
                            dispatch_id: c.dispatch_id.clone(),
                            question_id: None,
                            body: "continue?".into(),
                            allowed_responders: vec!["human".into()],
                            deadline_ms: None,
                        },
                        now_ms(),
                    )
                    .map(|v| v.0)
                })
                .unwrap();
            fs::write(home.join("finish-first"), "").unwrap();
            until(|| service.store_guard().unwrap().active_slot_count().unwrap() == 0).await;
            service
                .commit(|s| {
                    s.answer_question(
                        "human",
                        &AnswerQuestionParams {
                            dispatch_id: c.dispatch_id.clone(),
                            question_id: id.clone(),
                            revision: "1".into(),
                            body: "RESIDENT_ANSWER".into(),
                        },
                        now_ms(),
                    )
                    .map(|_| ())
                })
                .unwrap();
            let next = runtime.tick_claim_and_launch().await.unwrap().unwrap();
            assert!(next.resumed);
            assert_eq!(next.epoch, 2);
            assert_eq!(next.dispatch_id, c.dispatch_id);
            until(|| snapshot()["acpInterruption"] == "available").await;
            assert!(home.join("second").exists());
        }
        let prior = review(Value::Null).await.unwrap();
        fs::write(home.join("disconnect"), "").unwrap();
        until(|| home.join("reattaching").exists()).await;
        assert_eq!(snapshot()["acpRecovery"], "reconnecting");
        assert!(review(Value::Null).await.is_err());
        assert_eq!(
            service.store_guard().unwrap().active_slot_count().unwrap(),
            1
        );
        fs::write(home.join("replay"), "").unwrap();
        if bad_replay {
            until(|| snapshot()["acpRecovery"] == "unverified").await;
            assert!(review(Value::Null).await.is_err());
        } else {
            until(|| snapshot()["acpRecovery"] == "reconnected").await;
            assert_eq!(
                service.store_guard().unwrap().active_slot_count().unwrap(),
                1
            );
            let decision =
                |value: &Value| json!({"review":value["review"],"confirmed":true,"ordinal":1});
            assert!(review(decision(&prior)).await.is_err());
            let fresh = timeout(Duration::from_secs(5), async {
                loop {
                    if let Ok(value) = review(Value::Null).await {
                        break value;
                    }
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
            })
            .await
            .unwrap();
            assert_eq!(review(decision(&fresh)).await.unwrap()["status"], "sent");
            until(|| snapshot()["acpInterruption"] == "stopped").await;
            assert_eq!(
                service.store_guard().unwrap().active_slot_count().unwrap(),
                0
            );
        }
        timeout(Duration::from_secs(12), pump)
            .await
            .unwrap()
            .unwrap();
        let count = |kind: &str| {
            service
                .store_guard()
                .unwrap()
                .conn
                .query_row(
                    "SELECT count(*) FROM events WHERE entity_id=?1 AND event_type=?2",
                    params![c.dispatch_id, kind],
                    |r| r.get::<_, i64>(0),
                )
                .unwrap()
        };
        assert_eq!(count("dispatch.resumed"), i64::from(followup));
        if followup {
            assert_eq!(service.store_guard().unwrap().conn.query_row(
                "SELECT count(*) FROM question_wakes WHERE dispatch_id=?1 AND wake_generation=1 AND status='delivered'",
                [&c.dispatch_id],|r|r.get::<_,i64>(0)).unwrap(),1);
        }
        assert_eq!(count("dispatch.acp_reconnecting"), 1);
        assert_eq!(count("dispatch.acp_reconnected"), i64::from(!bad_replay));
        assert_eq!(
            count("dispatch.acp_reconnect_failed"),
            i64::from(bad_replay)
        );
        cancel.cancel();
        runtime.shutdown_all().await;
        socket.stop();
    }
}
