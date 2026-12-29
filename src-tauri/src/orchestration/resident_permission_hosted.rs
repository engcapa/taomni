//! Hosted, paired Linux binaries only. No provider endpoint or credential.
use super::*;
use crate::orchestration::{
    approval::ApprovalDecisionInput,
    contract::{AuthenticatedPrincipal, CreateRunParams},
    listener::Listener,
    supervisor_loop::spawn_worker_pump,
};
use std::{fs, os::unix::fs::PermissionsExt, process::Command, time::Duration};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

async fn until(mut check: impl FnMut() -> bool) {
    timeout(Duration::from_secs(25), async {
        while !check() {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .expect("resident transition");
}

fn open(host: &OrchestrationService, command: &str) -> Option<(String, String)> {
    host.store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT id,preview_hash FROM approvals WHERE state='open' AND command=?1",
            [command],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok()
}

fn decide(host: &OrchestrationService, item: &(String, String), allow: bool, fill: bool) {
    host.commit(|s| {
        if fill {
            for n in 0..500 {
                s.append_event(None, "other", n, "test.busy", &json!({}), now_ms())
                    .map_err(|_| stale())?;
            }
        }
        s.decide_approval(
            &AuthenticatedPrincipal::desktop_human("main", now_ms()),
            &ApprovalDecisionInput {
                approval_id: item.0.clone(),
                expected_revision: 1,
                expected_owner_label: "main".into(),
                preview_hash: item.1.clone(),
                decision: if allow { "allow".into() } else { "deny".into() },
                reason: None,
            },
            now_ms(),
        )
        .map(drop)
    })
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Hosted Linux namespaces, local ACP v1 and the matching CLI"]
async fn orchestration_native_acp_resident_recovers_missed_decisions_on_the_original_pipe() {
    exercise(Peer::Acp).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Hosted Linux namespaces, isolated Codex JSON-RPC peer and the matching CLI"]
async fn orchestration_native_codex_delivers_once_to_the_first_accepted_thread_and_turn() {
    exercise(Peer::Codex).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "Hosted Linux namespaces, isolated Claude Code control protocol and matching CLI"]
async fn orchestration_native_claude_recovers_the_original_request_and_honors_cancellation() {
    exercise(Peer::Claude).await;
}

enum Peer {
    Acp,
    Codex,
    Claude,
}

async fn exercise(peer: Peer) {
    let codex = matches!(peer, Peer::Codex);
    let claude = matches!(peer, Peer::Claude);
    let first_method = if codex {
        "provider.item/commandExecution/requestApproval"
    } else {
        "provider.Read"
    };
    let second_method = if codex {
        "provider.item/fileChange/requestApproval"
    } else {
        "provider.Read"
    };
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for revoke in [false, true] {
        let temp = crate::orchestration::store::snapshot::temporary(
            &std::env::temp_dir(),
            "acp-resident-",
        )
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
        let program = root.join("resident.py");
        fs::write(
            &program,
            if claude {
                include_bytes!("../../tests/fixtures/claude-resident-permission.py").as_slice()
            } else if codex {
                include_bytes!("../../tests/fixtures/codex-resident-permission.py").as_slice()
            } else {
                include_bytes!("../../tests/fixtures/acp-resident-permission.py").as_slice()
            },
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let profile = root.join("profile");
        crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
        let host = Arc::new(OrchestrationService::open_persistent(&profile, "g").unwrap());
        let listener = Listener::start(&host).unwrap();
        let cli = PathBuf::from(std::env::var_os("TAOMNI_QA_CLI").unwrap())
            .canonicalize()
            .unwrap();
        let runtime = Arc::new(
            OrchestrationSupervisor::new(
                host.clone(),
                SupervisorConfig {
                    claude_binary: if claude {
                        program.to_str().unwrap().into()
                    } else {
                        String::new()
                    },
                    cli_binary: Some(cli),
                    worktree_base_dir: root.join("worktrees"),
                    default_repo_root: None,
                    proxy_url: None,
                },
            )
            .with_provider_binaries(
                codex.then(|| program.to_str().unwrap().into()),
                matches!(peer, Peer::Acp).then(|| program.to_str().unwrap().into()),
            ),
        );
        let task = host
            .commit(|s| {
                let project = repo.to_str().unwrap();
                let (run, task, _) = s.create_plan(
                    "desktop-human",
                    &CreateRunParams {
                        project_id: project.into(),
                        lead_agent: if claude {
                            "Claude Code".into()
                        } else if codex {
                            "Codex".into()
                        } else {
                            "ACP · Gemini".into()
                        },
                        base_ref: "main".into(),
                        objective: "Inspect native request handoff".into(),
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
        let mut cursor = watch::Cursor::current(&*host.store_guard().unwrap()).unwrap();
        let c = runtime.tick_claim_and_launch().await.unwrap().unwrap();
        assert_eq!(c.task_id, task);
        let cancel = CancellationToken::new();
        let pump = spawn_worker_pump(runtime.clone(), c.dispatch_id.clone(), cancel.clone())
            .await
            .unwrap();
        let home = profile.join("provider-homes").join(&c.dispatch_id);
        let log = home.join("resident-sequence");
        let status = || {
            let s = host.store_guard().unwrap();
            let view = s
                .build_snapshot_for_window("test".into(), "main", true)
                .unwrap();
            assert!(!view.tasks.to_string().contains("private-resident-session"));
            assert!(!view.tasks.to_string().contains("private-call"));
            assert!(!view.tasks.to_string().contains("private-turn"));
            view.tasks[0][if claude {
                "claudeResident"
            } else if codex {
                "codexResident"
            } else {
                "acpResident"
            }]
            .clone()
        };
        until(|| open(&host, first_method).is_some()).await;
        let first = open(&host, first_method).unwrap();
        let original = runtime
            .workers
            .lock()
            .await
            .get(&c.dispatch_id)
            .unwrap()
            .actor
            .clone();
        assert_eq!(status()["waiting"], 1);
        let mut lost = host.event_receiver();
        decide(&host, &first, true, false);
        for _ in 0..3 {
            host.commit(|s| {
                for n in 0..200 {
                    s.append_event(None, "other", n, "test.lag", &json!({}), now_ms())
                        .map_err(|_| stale())?;
                }
                Ok(())
            })
            .unwrap();
        }
        assert!(matches!(
            lost.try_recv(),
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_))
        ));
        assert_eq!(status()["recorded"], 1);
        if revoke {
            host.leases.revoke_for_dispatch(&c.dispatch_id);
        }
        watch::reconcile(&runtime, &mut cursor, &cancel)
            .await
            .unwrap();
        if revoke {
            assert_eq!(status()["written"], 0);
            assert_eq!(status()["blocked"], 1);
            assert!(!runtime.owns_actor(&c.dispatch_id, &original).await);
            assert_eq!(
                host.store_guard()
                    .unwrap()
                    .conn
                    .query_row(
                        "SELECT COUNT(*) FROM approvals WHERE consumed_at IS NOT NULL",
                        [],
                        |r| r.get::<_, i64>(0)
                    )
                    .unwrap(),
                0
            );
        } else {
            until(|| open(&host, second_method).is_some()).await;
            let second = open(&host, second_method).unwrap();
            assert_ne!(first.0, second.0);
            assert!(runtime.owns_actor(&c.dispatch_id, &original).await);
            assert_eq!(status()["recovered"], 1);
            assert!(
                runtime
                    .relay_approval_decision(&c.dispatch_id, &first.0, true)
                    .await
                    .is_err()
            );
            // Start a new receiver on the same writer. The next decision
            // falls outside the commit's live publication range.
            let monitor = watch::Monitor::start(runtime.clone(), cancel.child_token());
            decide(&host, &second, false, true);
            until(|| status()["recovered"] == 2).await;
            until(|| fs::read_to_string(&log).is_ok_and(|s| s.ends_with("deny-7\n"))).await;
            assert_eq!(
                fs::read_to_string(&log).unwrap(),
                "initialize\nnew\nprompt\nallow-7\ndeny-7\n"
            );
            assert_eq!(host.store_guard().unwrap().active_slot_count().unwrap(), 1);
            assert_eq!(
                host.store_guard()
                    .unwrap()
                    .conn
                    .query_row(
                        "SELECT COUNT(*) FROM sessions WHERE submission='accepted'",
                        [],
                        |r| r.get::<_, i64>(0)
                    )
                    .unwrap(),
                i64::from(codex || claude)
            );
            assert!(runtime.owns_actor(&c.dispatch_id, &original).await);
            assert!(
                runtime
                    .relay_approval_decision(&c.dispatch_id, &second.0, false)
                    .await
                    .is_err()
            );
            if claude {
                until(|| open(&host, second_method).is_some()).await;
                let last = open(&host, second_method).unwrap();
                assert_ne!(last.0, first.0);
                assert_ne!(last.0, second.0);
                assert_eq!(status()["waiting"], 1);
                fs::write(home.join("cancel-original"), "").unwrap();
                until(|| status()["blocked"] == 1).await;
                assert_eq!(status()["waiting"], 0);
                assert_eq!(status()["written"], 2);
                assert!(runtime.owns_actor(&c.dispatch_id, &original).await);
                assert!(
                    runtime
                        .relay_approval_decision(&c.dispatch_id, &last.0, true)
                        .await
                        .is_err()
                );
                let expired:bool=host.store_guard().unwrap().conn.query_row(
                    "SELECT state='expired' AND consumed_at IS NULL AND canonical_args_json IS NULL
                    FROM approvals WHERE id=?1",[last.0],|r|r.get(0)).unwrap();
                assert!(expired);
            }
            fs::write(home.join("finish-original"), "").unwrap();
            until(||host.store_guard().unwrap().conn.query_row(
                "SELECT COUNT(*) FROM sessions WHERE submission='accepted' AND foreground_state='idle'",
                [],|r|r.get::<_,i64>(0)).unwrap()==1).await;
            assert_eq!(
                fs::read_to_string(&log).unwrap(),
                "initialize\nnew\nprompt\nallow-7\ndeny-7\nend\n"
            );
            cancel.cancel();
            monitor.join().await.unwrap();
        }
        cancel.cancel();
        timeout(Duration::from_secs(12), pump)
            .await
            .unwrap()
            .unwrap();
        runtime.shutdown_all().await;
        listener.stop();
    }
}
