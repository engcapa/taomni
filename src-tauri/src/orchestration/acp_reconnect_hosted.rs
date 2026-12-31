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
    cases(Scenario::Foreground).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Hosted Linux namespaces and paired CLI, original and replacement background peers"]
async fn orchestration_native_acp_recovers_only_live_background_entities() {
    cases(Scenario::Direct).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Hosted isolated ACP replay with both closed and live background objects"]
async fn orchestration_native_acp_confirms_finished_history_and_fresh_controls() {
    cases(Scenario::History).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Hosted isolated ACP recovery and cancellation inside a descendant session"]
async fn orchestration_native_acp_validates_deep_background_owners_and_child_barriers() {
    cases(Scenario::Tree).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Hosted Linux namespaces and a separately authorized tree with prior verified exits"]
async fn orchestration_native_acp_replays_closed_descendants_before_resuming_live_controls() {
    cases(Scenario::TreeHistory).await;
}

#[derive(Clone, Copy)]
enum Scenario {
    Foreground,
    Direct,
    History,
    Tree,
    TreeHistory,
}

async fn cases(mode: Scenario) {
    let background = !matches!(mode, Scenario::Foreground);
    let tree = matches!(mode, Scenario::Tree | Scenario::TreeHistory);
    let archive = matches!(mode, Scenario::TreeHistory);
    assert_eq!(
        acp_peer::Pin::configured()
            .unwrap()
            .background_tree_history_resume(),
        archive
    );
    let history = matches!(mode, Scenario::History);
    assert_eq!(
        acp_peer::Pin::configured()
            .unwrap()
            .background_tree_resume(),
        tree
    );
    assert_eq!(
        acp_peer::Pin::configured()
            .unwrap()
            .background_history_resume(),
        history
    );
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(
        acp_peer::Pin::configured().unwrap().background_resume(),
        background
    );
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
                        objective: if archive {
                            match (followup, bad_replay) {
                                (true, true) => "RESIDENT_ARCHIVED_TREE_BACKGROUND_DRIFT",
                                (true, false) => "RESIDENT_ARCHIVED_TREE_BACKGROUND",
                                (false, true) => "ARCHIVED_TREE_BACKGROUND_DRIFT",
                                (false, false) => "ARCHIVED_TREE_BACKGROUND",
                            }
                        } else if tree {
                            match (followup, bad_replay) {
                                (true, true) => "RESIDENT_TREE_BACKGROUND_DRIFT",
                                (true, false) => "RESIDENT_TREE_BACKGROUND",
                                (false, true) => "TREE_BACKGROUND_DRIFT",
                                (false, false) => "TREE_BACKGROUND",
                            }
                        } else if history {
                            match (followup, bad_replay) {
                                (true, true) => "RESIDENT_HISTORY_BACKGROUND_DRIFT",
                                (true, false) => "RESIDENT_HISTORY_BACKGROUND",
                                (false, true) => "HISTORY_BACKGROUND_DRIFT",
                                (false, false) => "HISTORY_BACKGROUND",
                            }
                        } else if background {
                            match (followup, bad_replay) {
                                (true, true) => "RESIDENT_BACKGROUND_DRIFT",
                                (true, false) => "RESIDENT_BACKGROUND",
                                (false, true) => "BACKGROUND_DRIFT",
                                (false, false) => "BACKGROUND",
                            }
                        } else if followup && bad_replay {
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
            assert!(!task.to_string().contains("private-"));
            task.clone()
        };
        until(|| snapshot()["acpInterruption"] == "available").await;
        let review = |answer: Value| {
            execute_live(&service,&runtime,"main",serde_json::from_value(
            json!({"generation":"g","taskId":id,"dispatchId":c.dispatch_id,"foreground":!background,"answer":answer})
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
        let counts = json!({"reported":true,"terminals":1,"toolCalls":1,"subagents":1,"other":0});
        if background {
            fs::write(home.join("hold-background"), "").unwrap();
            if archive {
                let full =
                    json!({"reported":true,"terminals":2,"toolCalls":1,"subagents":1,"other":0});
                until(|| snapshot()["acpBackground"] == full).await;
                let initial = review(Value::Null).await.unwrap();
                assert_eq!(initial["items"].as_array().unwrap().len(), 10);
                assert!(initial["tree"].is_null());
                fs::write(home.join("retire-background"), "").unwrap();
            }
            if history {
                let full =
                    json!({"reported":true,"terminals":2,"toolCalls":2,"subagents":2,"other":0});
                until(|| snapshot()["acpBackground"] == full).await;
                assert!(snapshot()["acpRecoveredHistory"].is_null());
                let initial = review(Value::Null).await.unwrap();
                assert_eq!(initial["items"].as_array().unwrap().len(), 6);
                fs::write(home.join("retire-background"), "").unwrap();
            }
            until(|| snapshot()["acpBackground"] == counts).await;
            assert_eq!(
                service.store_guard().unwrap().active_slot_count().unwrap(),
                1
            );
        }
        let prior = review(Value::Null).await.unwrap();
        if background {
            assert_eq!(
                prior["items"].as_array().unwrap().len(),
                if tree { 6 } else { 3 }
            );
            assert!(prior["tree"].is_null());
            assert!(snapshot()["acpRecoveredTree"].is_null());
            assert_eq!(
                prior["items"][0]["ordinal"],
                if archive {
                    2
                } else if history {
                    4
                } else {
                    1
                }
            );
            assert!(snapshot()["acpRecoveredHistory"].is_null());
            assert!(!prior.to_string().contains("private-"));
        }
        fs::write(home.join("disconnect"), "").unwrap();
        until(|| home.join("reattaching").exists()).await;
        assert_eq!(snapshot()["acpRecovery"], "reconnecting");
        assert!(snapshot()["acpRecoveredTree"].is_null());
        assert!(snapshot()["acpRecoveredHistory"].is_null());
        assert!(review(Value::Null).await.is_err());
        assert_eq!(
            service.store_guard().unwrap().active_slot_count().unwrap(),
            1
        );
        fs::write(home.join("replay"), "").unwrap();
        if bad_replay {
            until(|| snapshot()["acpRecovery"] == "unverified").await;
            assert!(snapshot()["acpRecoveredTree"].is_null());
            assert!(snapshot()["acpRecoveredHistory"].is_null());
            assert!(review(Value::Null).await.is_err());
        } else {
            until(|| snapshot()["acpRecovery"] == "reconnected").await;
            assert_eq!(
                service.store_guard().unwrap().active_slot_count().unwrap(),
                1
            );
            let decision = |value: &Value| json!({"review":value["review"],"confirmed":true,"ordinal":if tree {5}else{1}});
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
            if background {
                assert_eq!(snapshot()["acpBackground"], counts);
                // Exercise owner loss in a private copy while the real actor
                // still holds the original slot and can complete normally.
                let copy = root.join("reopen").join("orchestration.db");
                service
                    .store_guard()
                    .unwrap()
                    .backup_to_path(&copy)
                    .unwrap();
                let stale = OrchestrationStore::open(&copy, "g").unwrap();
                let fenced = stale
                    .build_snapshot_for_window("copy".into(), "main", true)
                    .unwrap();
                let task = &fenced.tasks[0];
                assert_eq!(task["id"], id);
                assert_eq!(task["dispatchState"], "fenced");
                assert_eq!(task["slotHeld"], true);
                assert_eq!(task["retryBlocked"], true);
                assert_eq!(task["acpRecovery"], "unverified");
                assert_eq!(task["acpLastBackground"]["root"], counts);
                assert!(task["acpBackground"].is_null());
                assert!(task["acpRecoveredHistory"].is_null());
                assert!(task["acpRecoveredTree"].is_null());
                assert!(!task.to_string().contains("private-"));
                let observer = stale
                    .build_snapshot_for_window("observer".into(), "detached", true)
                    .unwrap();
                assert!(observer.tasks[0]["acpLastBackground"].is_null());
                drop(stale);
                assert_eq!(snapshot()["acpRecovery"], "reconnected");
                assert_eq!(
                    fresh["items"].as_array().unwrap().len(),
                    if tree { 6 } else { 3 }
                );
                if tree {
                    let summary = snapshot()["acpRecoveredTree"].clone();
                    if archive {
                        let closed = json!({"originalLevels":3,
                            "total":{"reported":true,"terminals":2,"toolCalls":1,"subagents":1,"other":0},
                            "root":{"reported":true,"terminals":1,"toolCalls":0,"subagents":0,"other":0}});
                        assert_eq!(summary["closed"], closed);
                        assert_eq!(fresh["tree"]["closed"], closed);
                        assert_eq!(summary["version"], 2);
                        assert_eq!(fresh["tree"]["version"], 2);
                    }
                    assert_eq!(summary["levels"], 2);
                    assert_eq!(summary["root"], counts);
                    assert_eq!(
                        summary["total"],
                        json!({"reported":true,"terminals":2,"toolCalls":2,"subagents":2,"other":0})
                    );
                    assert_eq!(fresh["tree"]["nodes"][3]["parent"], 3);
                    assert_eq!(fresh["tree"]["nodes"][4]["parent"], 4);
                    assert_eq!(fresh["items"][4]["kind"], "terminal");
                } else {
                    assert!(snapshot()["acpRecoveredTree"].is_null());
                    assert!(fresh["tree"].is_null());
                }
                assert_eq!(fresh["items"][0]["kind"], "terminal");
                assert_eq!(fresh["items"][0]["ordinal"], 1);
                if history {
                    assert_eq!(snapshot()["acpRecoveredHistory"], counts);
                    let stale = json!({"review":fresh["review"],"confirmed":true,"ordinal":4});
                    assert!(review(stale).await.is_err());
                } else {
                    assert!(snapshot()["acpRecoveredHistory"].is_null());
                }
                assert!(!fresh.to_string().contains("private-"));
                assert_ne!(prior["review"], fresh["review"]);
                assert_eq!(
                    review(decision(&fresh)).await.unwrap()["status"],
                    "accepted"
                );
                assert!(review(decision(&fresh)).await.is_err());
                assert_eq!(snapshot()["acpBackground"], counts);
                assert_eq!(
                    service.store_guard().unwrap().active_slot_count().unwrap(),
                    1
                );
                if tree {
                    fs::write(home.join("hold-descendants"), "").unwrap();
                    let branch = timeout(Duration::from_secs(5), async {
                        loop {
                            if let Ok(view) = review(Value::Null).await
                                && view["tree"]["nodes"][3]["mode"] == "waiting"
                            {
                                break view;
                            }
                            tokio::time::sleep(Duration::from_millis(25)).await;
                        }
                    })
                    .await
                    .unwrap();
                    assert_eq!(branch["items"].as_array().unwrap().len(), 5);
                    assert_eq!(branch["tree"]["nodes"][4]["mode"], "requested");
                    assert_eq!(branch["tree"]["nodes"][5]["mode"], "ready");
                    assert_eq!(
                        service.store_guard().unwrap().active_slot_count().unwrap(),
                        1
                    );
                    assert_eq!(snapshot()["acpBackground"], counts);
                }
                fs::write(home.join("finish-background"), "").unwrap();
                until(|| service.store_guard().unwrap().active_slot_count().unwrap() == 0).await;
                assert!(snapshot()["acpBackground"].is_null());
                assert!(snapshot()["acpRecoveredTree"].is_null());
                assert!(snapshot()["acpRecoveredHistory"].is_null());
                assert!(review(Value::Null).await.is_err());
                let proof = runtime.stop_and_settle(&c.dispatch_id).await.unwrap();
                assert!(proof.confirmed_exited && proof.exit_code == Some(0));
                cancel.cancel();
            } else {
                assert_eq!(review(decision(&fresh)).await.unwrap()["status"], "sent");
                until(|| snapshot()["acpInterruption"] == "stopped").await;
            }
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
        if background {
            assert_eq!(count("dispatch.acp_cancel"), if bad_replay { 0 } else { 2 });
            assert_eq!(count("dispatch.acp_interrupt"), 0);
        }
        if followup {
            assert_eq!(service.store_guard().unwrap().conn.query_row(
                "SELECT count(*) FROM question_wakes WHERE dispatch_id=?1 AND wake_generation=1 AND status='delivered'",
                [&c.dispatch_id],|r|r.get::<_,i64>(0)).unwrap(),1);
        }
        assert_eq!(
            count("dispatch.acp_tree_verified"),
            i64::from(tree && !bad_replay)
        );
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
