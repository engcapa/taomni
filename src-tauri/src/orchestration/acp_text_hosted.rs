//! Hosted native process, private SQLite, restricted stdio transport and
//! supervisor. The external test program is an offline protocol fixture.
use super::*;
#[cfg(unix)]
use crate::orchestration::listener::Listener;
#[cfg(windows)]
use crate::orchestration::listener_win::WindowsPipeListener as Listener;
#[cfg(unix)]
use crate::orchestration::provider_private::ensure_private_directory as create_sqlite_directory;
use crate::orchestration::{
    acp_peer::Pin,
    contract::{AuthenticatedPrincipal, CreateRunParams},
    service::OrchestrationService,
    store::now_ms,
    supervisor::{OrchestrationSupervisor, SupervisorConfig},
    supervisor_actors::WorkerActor,
};
#[cfg(any(windows, target_os = "linux"))]
use std::net::{Ipv4Addr, TcpListener};
#[cfg(windows)]
use taomni_profile_locks::windows_private_files::create_sqlite_directory;

#[cfg(windows)]
#[tokio::test]
#[ignore = "Requires Windows LPAC, paired CLI, private profile and provisioned offline ACP fixture"]
async fn orchestration_native_windows_text_lpac_release_and_cleanup() {
    assert!(!Pin::configured().unwrap().windows_workspace());
    hosted("offline.qa").await;
}

#[cfg(windows)]
#[tokio::test]
#[ignore = "Hosted Windows LPAC, paired CLI and actual reviewed workspace file"]
async fn orchestration_native_windows_workspace_lpac_review_and_teardown() {
    assert!(Pin::configured().unwrap().windows_workspace());
    hosted("offline.qa").await;
    exercise("offline.qa", true, true).await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "Requires signed macOS QA host, matching App Sandbox helper, CLI, WASI program and UDS"]
async fn orchestration_native_macos_signed_wasi_text_release_and_cleanup() {
    assert!(!Pin::configured().unwrap().mac_workspace());
    hosted("wasi.qa").await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "Hosted macOS signed helper and actual reviewed WASI stream"]
async fn orchestration_native_macos_signed_wasi_workspace_review_and_teardown() {
    assert!(Pin::configured().unwrap().mac_workspace());
    hosted("wasi.qa").await;
    exercise("wasi.qa", true, true).await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "Hosted Linux with the paired offline peer, CLI and unprivileged user namespaces"]
async fn orchestration_native_linux_offline_text_release_and_cleanup() {
    let pin = Pin::configured().unwrap();
    assert!(pin.linux_text() && !pin.workspace_snapshot());
    hosted("offline.qa").await;
}

async fn hosted(name: &str) {
    for with_document in [false, true] {
        exercise(name, with_document, false).await;
    }
}

async fn exercise(name: &str, with_document: bool, revoke: bool) {
    scenario(name, with_document, revoke, None).await
}

#[cfg(not(target_os = "linux"))]
#[tokio::test]
#[ignore = "requires the original paired offline worker, physical isolation and supervisor"]
async fn orchestration_native_offline_acp_review_binds_ack_idle_and_physical_stop() {
    let pin = Pin::configured().unwrap();
    assert!(pin.workspace_snapshot());
    scenario(&pin.name, false, false, Some(false)).await;
    scenario(&pin.name, true, false, Some(true)).await;
}

#[tokio::test]
#[ignore = "requires the original paired offline worker, scheduler and real rotated lease"]
async fn orchestration_native_offline_follow_up_uses_the_same_process_and_fresh_turn() {
    let pin = Pin::configured().unwrap();
    assert!(!pin.workspace_snapshot());
    scenario(&pin.name, false, false, Some(true)).await;
}

#[tokio::test]
#[ignore = "requires the installed offline worker and real reviewed public attachment"]
async fn orchestration_native_offline_document_context_preserves_the_original_turn() {
    let pin = Pin::configured().unwrap();
    assert!(!pin.workspace_snapshot());
    trial(&pin.name, true, false, Some(true), true, false, false).await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "Hosted Linux with real isolated Linux workspace approval and Vault lock"]
async fn orchestration_native_linux_offline_workspace_locks_the_original_process() {
    let pin = Pin::configured().unwrap();
    assert!(pin.linux_workspace());
    exercise(&pin.name, true, true).await;
}

#[tokio::test]
#[ignore = "requires the original physical snapshot and real rotated worker lease"]
async fn orchestration_native_offline_snapshot_context_preserves_the_original_turn() {
    let pin = Pin::configured().unwrap();
    assert!(pin.workspace_snapshot());
    trial(&pin.name, true, false, Some(true), true, false, false).await;
}

async fn scenario(name: &str, with_document: bool, revoke: bool, report: Option<bool>) {
    trial(name, with_document, revoke, report, false, false, false).await;
}

#[path = "acp_text_turn_hosted.rs"]
mod turn_file;

async fn trial(
    name: &str,
    with_document: bool,
    revoke: bool,
    report: Option<bool>,
    context: bool,
    add_file: bool,
    tables: bool,
) {
    if tables {
        assert!(add_file && Pin::configured().unwrap().workspace_snapshot());
    }
    if add_file {
        assert!(context && with_document);
    }
    if revoke {
        assert!(with_document && Pin::configured().unwrap().workspace_snapshot());
    }
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let peer = Pin::configured().unwrap();
    assert!(peer.text_only());
    assert_eq!(peer.name, name);
    let root = tempfile::tempdir().unwrap();
    let profile = root
        .path()
        .canonicalize()
        .unwrap()
        .join("private-qa-profile-文字");
    create_sqlite_directory(&profile).unwrap();
    let owner = Arc::new(OrchestrationService::open_persistent(&profile, "text").unwrap());
    let listener = Listener::start(&owner).unwrap();
    #[cfg(any(windows, target_os = "linux"))]
    let (control, objective) = {
        let control = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        control.set_nonblocking(true).unwrap();
        let port = control.local_addr().unwrap().port();
        (control, format!("loopback:{port}"))
    };
    #[cfg(target_os = "macos")]
    let objective = "approved example".to_owned();
    let objective = if add_file {
        format!("{objective} turn-file")
    } else {
        objective
    };
    let follow = context || (report.is_some() && !peer.workspace_snapshot());
    let objective = if context {
        assert!(with_document && report.is_some() && !revoke);
        format!("{objective} context-follow")
    } else if follow {
        format!("{objective} public-follow")
    } else {
        objective
    };
    let agent = std::env::var("TAOMNI_ORCH_ACP_BIN").unwrap();
    let cli = crate::orchestration::cli_install::resolve_managed_cli_binary(
        &std::env::current_exe().unwrap(),
    )
    .unwrap()
    .path;
    let runtime = OrchestrationSupervisor::new(
        owner.clone(),
        SupervisorConfig {
            claude_binary: String::new(),
            cli_binary: None,
            worktree_base_dir: profile.join("worktrees"),
            default_repo_root: None,
            proxy_url: None,
        },
    )
    .with_provider_binaries(None, Some(agent.clone()));
    let now = now_ms();
    let main = AuthenticatedPrincipal::desktop_human("main", now);
    let project = root.path().canonicalize().unwrap().join("chosen-source-qa");
    let source = project.join("review-only-qa.txt");
    let (project_id, objective) = if with_document {
        std::fs::create_dir(&project).unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &[
                "-c",
                "user.name=QA",
                "-c",
                "user.email=agent@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--allow-empty",
                "-qm",
                "base",
            ][..],
        ] {
            assert!(
                std::process::Command::new("git")
                    .current_dir(&project)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        std::fs::write(&source, "public QA text 文字").unwrap();
        let mode = if peer.workspace_snapshot() {
            std::fs::write(
                project.join("second-source-qa.rs"),
                "pub const QA: i32 = 7;",
            )
            .unwrap();
            std::fs::write(
                project.join("unselected-source-qa.md"),
                "private unselected text",
            )
            .unwrap();
            "attach-workspace"
        } else {
            "attach-sample"
        };
        (
            project.to_str().unwrap().to_owned(),
            format!("{objective} {mode}"),
        )
    } else {
        ("private-qa-profile".to_owned(), objective)
    };
    let (run, task, _) = owner
        .commit(|s| {
            s.create_scoped_plan(
                "desktop-human",
                &CreateRunParams {
                    project_id: project_id.clone(),
                    base_ref: "main".into(),
                    objective,
                    lead_agent: "acp-v2".into(),
                    policy_ref: None,
                },
                &[],
                now,
            )
        })
        .unwrap();
    let mut params = json!({"decision":"approve","runId":run,"expectedProjectId":project_id,
        "expectedBaseRef":"main","approvedScope":["worktree:read"],"acpPeerRef":peer.binding()});
    if with_document {
        params["acpDocumentReview"] =
            crate::orchestration::acp_document::hosted_preview(&owner, &run, &task, &peer, source)
                .unwrap();
    }
    use crate::orchestration::contract::{ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest};
    let answer = owner.execute(
        &main,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: uuid::Uuid::new_v4().to_string(),
            command: "run.approve".into(),
            params,
        },
    );
    assert!(answer.ok, "{:?}", answer.error);
    let receipt = answer.result.unwrap();
    assert_eq!(receipt["affectedTasks"], 1);
    if with_document && peer.workspace_snapshot() {
        assert_eq!(receipt["acpWorkspaceReviewed"]["files"], 2);
        assert_eq!(
            receipt["acpWorkspaceReviewed"]["reviewRef"]
                .as_str()
                .unwrap()
                .len(),
            64
        );
    } else {
        assert!(receipt.get("acpWorkspaceReviewed").is_none());
    }
    let dispatch = runtime.tick_claim_and_launch().await.unwrap().unwrap();
    assert_eq!(dispatch.task_id, task);
    let (mut events, actor, lease) = {
        let mut workers = runtime.workers.lock().await;
        let worker = workers.get_mut(&dispatch.dispatch_id).unwrap();
        assert!(worker.worktree.is_none());
        let WorkerActor::Acp(actor) = &worker.actor else {
            panic!("wrong adapter")
        };
        (
            worker.initial_rx.take().unwrap(),
            actor.clone(),
            worker.lease_file.as_deref().unwrap().to_owned(),
        )
    };
    let stage = PathBuf::from(actor.child.lock().await.cwd().unwrap());
    assert!(stage.is_dir() && !stage.starts_with(&profile) && lease.is_file());
    #[cfg(unix)]
    assert_eq!(stage, PathBuf::from("/"));
    let mut accepted = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let envelope = events.recv().await.unwrap();
            if report.is_some() {
                let (_, proof) = runtime
                    .handle_actor_event(
                        &dispatch.dispatch_id,
                        "acp-v2",
                        &WorkerActor::Acp(actor.clone()),
                        envelope.clone(),
                        "main",
                    )
                    .await
                    .unwrap();
                assert!(proof.is_none());
            }
            match envelope.event {
                AdapterEvent::PromptAccepted { .. } => accepted = true,
                AdapterEvent::ForegroundEnded { stop_reason } => {
                    assert_eq!(stop_reason, "end_turn");
                    break;
                }
                AdapterEvent::RequiresAction { .. } | AdapterEvent::Disconnected { .. } => {
                    panic!("unexpected ACP event")
                }
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    assert!(accepted && actor.pending_permissions().is_empty());
    let count: i64 = owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT count(*) FROM events WHERE event_type='dispatch.acp_document' AND entity_id=?1",
            [&dispatch.dispatch_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, i64::from(with_document));
    #[cfg(windows)]
    if peer.windows_workspace() && with_document {
        let path = stage.join("reviewed-workspace.json");
        let file = std::fs::read_to_string(&path).unwrap();
        let snapshot: Value = serde_json::from_str(&file).unwrap();
        assert_eq!(
            snapshot,
            json!({"version":1,"entries":[
                {"ordinal":1,"text":"public QA text 文字"},{"ordinal":2,"text":"pub const QA: i32 = 7;"}
            ]})
        );
        assert!(!file.contains("private unselected text") && !file.contains("chosen-source-qa"));
        assert!(std::fs::write(&path, "changed").is_err());
    } else {
        assert!(!stage.join("reviewed-workspace.json").exists());
    }
    if peer.workspace_snapshot() && with_document {
        let raw:String=owner.store_guard().unwrap().conn.query_row(
            "SELECT projection_json FROM events WHERE event_type='dispatch.acp_document' AND entity_id=?1",
            [&dispatch.dispatch_id],|r|r.get(0)
        ).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&raw).unwrap(),
            json!({"status":"releaseAuthorized","count":2,"readOnlySnapshot":true})
        );
    }
    #[cfg(any(windows, target_os = "linux"))]
    assert_eq!(
        control.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    actor
        .verify_text(&owner, &dispatch, &lease, None, &agent)
        .unwrap();
    assert!(
        actor
            .verify_text(&owner, &dispatch, &lease, Some("replaced"), &agent)
            .is_err()
    );
    if revoke {
        owner.on_vault_locked(now_ms()).unwrap();
        tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                let exit = {
                    let mut process = actor.child.lock().await;
                    let Process::Text(text) = &mut *process else {
                        panic!("expected contained job")
                    };
                    text.session.try_wait().unwrap()
                };
                if let Some(code) = exit {
                    #[cfg(windows)]
                    assert_eq!(code, 254);
                    #[cfg(any(target_os = "macos", target_os = "linux"))]
                    assert!(!code.success());
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        #[cfg(windows)]
        assert!(!stage.exists());
        runtime.shutdown_all().await;
        listener.stop();
        return;
    }
    if let Some(accepted) = report {
        let revision = || -> String {
            owner
                .store_guard()
                .unwrap()
                .conn
                .query_row(
                    "SELECT CAST(revision AS TEXT) FROM tasks WHERE id=?1",
                    [&dispatch.task_id],
                    |r| r.get(0),
                )
                .unwrap()
        };
        let review = |window: &str, action: Value| {
            output_review::live::execute_live(
                &owner,
                &runtime,
                window,
                serde_json::from_value(
                    json!({"generation":owner.generation(),"runId":dispatch.run_id,
                    "taskId":dispatch.task_id,"dispatchId":dispatch.dispatch_id,
                    "revision":revision(),"peerRef":peer.binding(),"action":action}),
                )
                .unwrap(),
            )
        };
        assert!(review("detached", json!({"type":"readText"})).is_err());
        let result = review("main", json!({"type":"readText"})).unwrap();
        assert_eq!(
            result["messages"],
            json!(["offline reviewed answer", "second line"])
        );
        assert!(!result.to_string().contains("removed content"));
        assert!(!result.to_string().contains("hidden thought"));
        let result = if follow {
            let mut action = json!({"type":"followText","review":result["review"],"text":"Now compare the headings","confirmed":true});
            if context {
                let origin = &result["conversation"]["original"];
                let (kind, files) = if peer.workspace_snapshot() {
                    ("snapshot", 2)
                } else {
                    ("document", 1)
                };
                assert_eq!(origin["files"], files);
                assert_eq!(origin["kind"], kind);
                assert_eq!(origin["release"].as_str().unwrap().len(), 64);
                assert!(review("main", action.clone()).is_err());
                action["type"] = json!("followContext");
                action["original"] = origin.clone();
                action["useOriginal"] = json!(false);
                assert!(review("main", action.clone()).is_err());
                action["useOriginal"] = json!(true);
                let mut wrong = action.clone();
                wrong["original"]["release"] = json!("0".repeat(64));
                assert!(review("main", wrong).is_err());
                // The worker must not receive a new version or a new grant.
                std::fs::write(
                    project.join("review-only-qa.txt"),
                    "changed after first release",
                )
                .unwrap();
            }
            let mut result = result;
            let mut materials = Vec::new();
            let group = add_file && peer.workspace_snapshot();
            let last = if group {
                8
            } else if add_file {
                4
            } else {
                2
            };
            for epoch in 2_i64..=last {
                let mut action = action.clone();
                action["review"] = result["review"].clone();
                let selection = if matches!(epoch, 5 | 7) {
                    Some(turn_file::workspace(
                        &owner,
                        &runtime,
                        &project,
                        &result,
                        epoch == 7,
                        tables && epoch == 5,
                    ))
                } else {
                    (add_file && epoch < 4)
                        .then(|| turn_file::selected(&owner, &runtime, &project, &result))
                };
                if matches!(epoch, 6 | 8) {
                    turn_file::retire(&project, epoch == 8, tables && epoch == 6);
                }
                if epoch == 4 {
                    std::fs::remove_file(project.join("approved-later-qa.md")).unwrap();
                }
                let action =
                    turn_file::submit(&owner, &review, action, epoch, &selection, &mut materials);
                let next = runtime.tick_claim_and_launch().await.unwrap().unwrap();
                assert_eq!(next.dispatch_id, dispatch.dispatch_id);
                assert_eq!(next.epoch, epoch);
                assert!(next.resumed);
                {
                    let workers = runtime.workers.lock().await;
                    let w = workers.get(&dispatch.dispatch_id).unwrap();
                    assert!(w.actor.same_actor(&WorkerActor::Acp(actor.clone())));
                    assert_eq!(w.claim, next);
                    assert_eq!(w.lease_file.as_deref(), Some(lease.as_path()));
                }
                let mut acknowledged = false;
                tokio::time::timeout(Duration::from_secs(15), async {
                    loop {
                        let envelope = events.recv().await.unwrap();
                        let (_, proof) = runtime
                            .handle_actor_event(
                                &dispatch.dispatch_id,
                                "acp-v2",
                                &WorkerActor::Acp(actor.clone()),
                                envelope.clone(),
                                "main",
                            )
                            .await
                            .unwrap();
                        assert!(proof.is_none());
                        match envelope.event {
                            AdapterEvent::PromptAccepted { turn_id } => {
                                assert_eq!(turn_id, format!("acp-{}", epoch + 2));
                                acknowledged = true;
                            }
                            AdapterEvent::ForegroundEnded { stop_reason } => {
                                assert!(acknowledged);
                                assert_eq!(stop_reason, "end_turn");
                                break;
                            }
                            AdapterEvent::RequiresAction { .. }
                            | AdapterEvent::Disconnected { .. } => {
                                panic!("offline follow-up failed")
                            }
                            _ => {}
                        }
                    }
                })
                .await
                .unwrap();
                assert_eq!(owner.store_guard().unwrap().active_slot_count().unwrap(), 0);
                let view = review("main", json!({"type":"readText"})).unwrap();
                let mut expected = json!({"turn":epoch,"canFollow":epoch<8});
                if context {
                    expected["original"] = action["original"].clone();
                    let count: u32 = owner
                        .store_guard()
                        .unwrap()
                        .conn
                        .query_row(
                            "SELECT COUNT(*) FROM events WHERE event_type='dispatch.acp_document'
                      AND entity_id=?1 AND revision=1",
                            [&dispatch.dispatch_id],
                            |r| r.get(0),
                        )
                        .unwrap();
                    assert_eq!(count, 1);
                    #[cfg(windows)]
                    if peer.windows_workspace() {
                        let text =
                            std::fs::read_to_string(stage.join("reviewed-workspace.json")).unwrap();
                        assert!(
                            text.contains("public QA text 文字")
                                && !text.contains("changed after first release")
                        );
                    }
                }
                if let Some(file) = &selection {
                    if epoch == 2 {
                        expected["added"] = file["added"].clone();
                    }
                    turn_file::assert_private(&owner, &view, file);
                    let mut bypass = action.clone();
                    bypass.as_object_mut().unwrap().remove("approval");
                    bypass["type"] = json!("followContext");
                    bypass["review"] = view["review"].clone();
                    assert!(review("main", bypass).is_err());
                }
                if epoch > 2 {
                    expected["documents"] = json!(materials);
                }
                assert_eq!(view["conversation"], expected);
                let reply = match epoch {
                    2 => "Only the new answer",
                    3 => "New version received",
                    4 => "Kept both versions",
                    5 if tables => "Received both approved tables",
                    5 => "Received the new group",
                    6 => "Kept every version",
                    7 => "Received the approved sources",
                    8 => "Retained the approved sources",
                    _ => unreachable!(),
                };
                assert_eq!(view["messages"], json!([reply]));
                assert_ne!(view["review"], result["review"]);
                assert!(review("main", action).is_err());
                assert_eq!(
                    owner
                        .store_guard()
                        .unwrap()
                        .conn
                        .query_row(
                            "SELECT COUNT(*) FROM audit_log WHERE policy='acp.text.follow.v1'
                AND instr(result,'Now compare')=0 AND instr(result,'Only the new answer')=0",
                            [],
                            |r| r.get::<_, u32>(0)
                        )
                        .unwrap(),
                    epoch as u32 - 1
                );
                result = view;
            }
            if group {
                assert_eq!(materials.len(), 4);
                assert_eq!(materials[3]["sources"], true);
                assert_eq!(materials[3]["files"], 2);
                assert_eq!(result["conversation"]["canFollow"], false);
                println!(
                    "Offline ACP received a reviewed source group once and stopped at eight turns."
                );
                assert_eq!(materials[2]["files"], 2);
                assert_eq!(materials[2].get("tables").is_some(), tables);
                if tables {
                    assert_eq!(materials[2]["tables"], true);
                    println!(
                        "The original workspace actor received both tables once and required independent table and source consent."
                    );
                }
                println!(
                    "Offline ACP received one separately approved workspace group and reused it without retransmission."
                );
            }
            if add_file {
                println!(
                    "Offline ACP reviewed two independent file grants and reused both without resending."
                );
            }
            result
        } else {
            result
        };
        let decision = json!({"type":"reportText","review":result["review"],"accepted":accepted,"confirmed":true});
        assert!(review("detached", decision.clone()).is_err());
        let receipt = review("main", decision.clone()).unwrap();
        assert_eq!(receipt["status"], "reportAccepted");
        assert_eq!(
            receipt["outcome"],
            if accepted { "succeeded" } else { "failed" }
        );
        assert_eq!(receipt["review"], result["review"]);
        assert!(!receipt.to_string().contains("offline reviewed answer"));
        assert!(review("main", decision).is_err());
        assert_eq!(
            owner
                .store_guard()
                .unwrap()
                .conn
                .query_row(
                    "SELECT state FROM dispatches WHERE id=?1",
                    [&dispatch.dispatch_id],
                    |r| r.get::<_, String>(0)
                )
                .unwrap(),
            "stopping"
        );
    }
    let proof = runtime
        .stop_and_settle(&dispatch.dispatch_id)
        .await
        .unwrap();
    assert_eq!(proof.exit_code, Some(0));
    assert!(proof.confirmed_exited && proof.pid.is_some());
    if let Some(accepted) = report {
        let store = owner.store_guard().unwrap();
        let (state, outcome): (String, String) = store
            .conn
            .query_row(
                "SELECT state,outcome FROM dispatches WHERE id=?1",
                [&dispatch.dispatch_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(state, "settled");
        assert_eq!(outcome, if accepted { "succeeded" } else { "failed" });
        assert_eq!(store.conn.query_row(
            "SELECT count(*) FROM events WHERE instr(projection_json,'offline reviewed answer')>0
              OR instr(projection_json,'hidden thought')>0 OR instr(projection_json,'Now compare')>0 OR instr(projection_json,'Only the new answer')>0",[],|r|r.get::<_,u32>(0)).unwrap(),0);
    }
    assert!(!lease.exists());
    #[cfg(windows)]
    assert!(!stage.exists());
    assert_eq!(owner.store_guard().unwrap().active_slot_count().unwrap(), 0);
    let program = PathBuf::from(&agent);
    #[cfg(windows)]
    windows_negative_cases(&cli, &program, &peer).await;
    #[cfg(target_os = "macos")]
    {
        use taomni_agent_isolation::macos::text::Plan;
        let other = "a".repeat(64);
        assert!(Plan::prepare(&cli, &peer.cli_sha256, &program, &other).is_err());
        assert!(Plan::prepare(&cli, &other, &program, &peer.worker_sha256).is_err());
        if peer.mac_workspace() {
            let contract =
                Plan::prepare_workspace(&cli, &peer.cli_sha256, &program, &peer.worker_sha256)
                    .unwrap();
            let legacy = taomni_agent_isolation::macos::text::READY;
            assert_ne!(contract.ready(), legacy);
            assert!(contract.release(std::process::id(), legacy).is_err());
            assert!(Plan::prepare_workspace(&cli, &peer.cli_sha256, &program, &other).is_err());
        }
    }
    listener.stop();
}

#[cfg(windows)]
async fn windows_negative_cases(cli: &std::path::Path, program: &std::path::Path, peer: &Pin) {
    let make = || taomni_agent_isolation::text::Request {
        cli,
        cli_sha256: &peer.cli_sha256,
        worker: program,
        worker_sha256: &peer.worker_sha256,
        version: env!("CARGO_PKG_VERSION"),
    };
    let mut wrong = make();
    let other = "a".repeat(64);
    wrong.worker_sha256 = &other;
    assert!(wrong.prepare(|| true).is_err());
    let mut wrong = make();
    wrong.cli_sha256 = &other;
    assert!(wrong.prepare(|| true).is_err());
    assert!(make().prepare(|| false).is_err());
    let suspended = make().prepare(|| true).unwrap();
    let (mut running, _streams) = suspended.start().unwrap();
    let path = running.root().to_owned();
    if peer.windows_workspace() {
        let revoker = running.snapshot_revocation().unwrap();
        assert!(revoker.upgrade().is_some());
        assert!(running.publish_snapshot(b"private", |_| false).is_err());
        assert!(!path.join("reviewed-workspace.json").exists());
        assert!(
            running
                .publish_snapshot(b"second", |publish| publish())
                .is_err()
        );
    }
    running.terminate();
    tokio::time::timeout(Duration::from_secs(8), async {
        while !matches!(running.try_wait(), Ok(Some(_))) {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap();
    assert!(!path.exists());
}
