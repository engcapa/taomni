//! Clone publication reconciliation and native process ownership regressions.
use super::*;
use crate::mobile::{
    Core, MobileRuntime,
    auth::{Auth, DeviceCapabilities},
    listener_policy::HostPolicy,
    orchestration_routes::{WorkspaceOpBody, workspace_op},
};
use crate::runtime::{bootstrap::bootstrap, paths::ProfilePaths, profile::StartupMode};
use axum::{
    Json,
    extract::{ConnectInfo, State},
    http::{HeaderMap, header},
};
use tokio::io::AsyncReadExt;

#[test]
fn clone_marker_proves_only_the_exact_published_nonce() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().canonicalize().unwrap();
    let nonce = uuid::Uuid::new_v4().to_string();
    let git = target.join(".git");
    fs::create_dir(&git).unwrap();
    assert!(!marker_matches(&target, &nonce));
    fs::write(git.join(MARKER), "other").unwrap();
    assert!(!marker_matches(&target, &nonce));
    fs::write(git.join(MARKER), &nonce).unwrap();
    assert!(marker_matches(&target, &nonce));
    assert!(!marker_matches(&target, ""));
    #[cfg(unix)]
    {
        // A same-size link is not an independently established receipt.
        let marker = git.join(MARKER);
        let elsewhere = target.join("unrelated");
        fs::rename(&marker, &elsewhere).unwrap();
        std::os::unix::fs::symlink(elsewhere, marker).unwrap();
        assert!(!marker_matches(&target, &nonce));
    }
}

struct Fixture {
    // Retain the actual runtime owner; dropping it shuts down live plugin
    // admission even when no background listener was started.
    _runtime: crate::runtime::ApplicationRuntime,
    _dir: tempfile::TempDir,
    service: Service,
    root: PathBuf,
    device: String,
    headers: HeaderMap,
    generation: String,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let boot = bootstrap(
            ProfilePaths::isolated(dir.path()),
            StartupMode::Headless,
            None,
            false,
        )
        .unwrap();
        let state = Arc::new(boot.state);
        let root = dir.path().join("workspace");
        fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let runtime = Arc::new(MobileRuntime::default());
        runtime.allow_workspace_root(root.clone());
        runtime.allow_clone_origin("https://example.invalid/team".into());
        let mut auth = Auth::default();
        let code = auth.pairing_code();
        let paired = auth
            .pair("clone-fixture", &code, None, "127.0.0.1")
            .unwrap();
        let device = paired["device_id"].as_str().unwrap().to_owned();
        auth.set_capabilities(
            &device,
            DeviceCapabilities {
                observe: true,
                operate: true,
                reply: false,
                approve: false,
            },
        )
        .unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {}", paired["token"].as_str().unwrap())
                .parse()
                .unwrap(),
        );
        *runtime.auth.lock().unwrap() = auth;
        let generation = state.core.orchestration.service().generation().to_owned();
        let service = Service {
            core: Core::Headless(state),
            hosts: Arc::new(std::sync::RwLock::new(
                HostPolicy::load(dir.path(), 8787, false).unwrap(),
            )),
            runtime,
            cancel: CancellationToken::new(),
        };
        Self {
            _runtime: boot.runtime,
            _dir: dir,
            service,
            root,
            device,
            headers,
            generation,
        }
    }
    async fn route(
        &self,
        action: &str,
        target: &Path,
        id: &str,
        source: Option<&str>,
    ) -> Result<Value, String> {
        let body: WorkspaceOpBody = serde_json::from_value(json!({
            "action":action,"targetDir":target,"operationId":id,
            "repoUrl":source,"expectedGeneration":self.generation,
        }))
        .unwrap();
        workspace_op(
            State(self.service.clone()),
            ConnectInfo("127.0.0.1:33333".parse().unwrap()),
            self.headers.clone(),
            Json(body),
        )
        .await
        .map(|json| json.0)
        .map_err(|error| error.0)
    }
    async fn wait_terminal(&self, target: &Path, id: &str) -> Value {
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let result = self.route("clone_status", target, id, None).await.unwrap();
                if !matches!(result["status"].as_str(), Some("running" | "cancelling")) {
                    return result;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("clone must reach a terminal state")
    }
    fn assert_no_staging(&self) {
        assert!(fs::read_dir(&self.root).unwrap().all(|p| {
            !p.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".taomni-clone-")
        }));
    }
}

#[tokio::test]
async fn clone_cancel_uses_exact_receipt_and_never_an_implicit_latest_job() {
    let fixture = Fixture::new();
    let target = fixture.root.join("interrupted-clone");
    let core = fixture.service.core.state().core.orchestration.service();
    let epoch = fixture
        .service
        .runtime
        .auth
        .lock()
        .unwrap()
        .handover_epoch(&fixture.device)
        .unwrap();
    let binding = Binding::new(
        &fixture.service,
        fixture.device.clone(),
        epoch,
        target.clone(),
    )
    .map_err(|error| error.0)
    .unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let receipt = Receipt {
        nonce: uuid::Uuid::new_v4().to_string(),
        status: "running".into(),
        error: None,
        host_proxy_used: false,
        cleanup_pending: false,
    };
    let other_target = fixture.root.join("other-clone");
    let other_owner = "mobile-clone:other-device:0";
    let other_receipt = Receipt {
        nonce: uuid::Uuid::new_v4().to_string(),
        ..receipt.clone()
    };
    // The durable operation ID is intentionally the same in two owners'
    // namespaces. Only the other owner's job is currently running.
    core.commit(|store| {
        for (owner, hash, record) in [
            (&*binding.owner, binding.target_hash.clone(), &receipt),
            (
                other_owner,
                digest(other_target.to_str().unwrap()),
                &other_receipt,
            ),
        ] {
            store.conn.execute(
                "INSERT INTO idempotency_keys(generation,principal_id,command,request_id,args_hash,
                    state,entity_ref,receipt_json,expires_at,created_at)
                 VALUES(?1,?2,?3,?4,'fixture','in_flight',?5,?6,?7,?8)",
                params![binding.generation, owner, COMMAND, id, hash,
                    serde_json::to_string(record).unwrap(), i64::MAX, now_ms()],
            ).unwrap();
        }
        Ok(())
    })
    .unwrap();

    let other_token = CancellationToken::new();
    fixture
        .service
        .runtime
        .clone_jobs
        .0
        .lock()
        .unwrap()
        .insert(other_receipt.nonce.clone(), other_token.clone());
    let stale = fixture
        .route("clone_cancel", &target, &id, None)
        .await
        .unwrap();
    assert_eq!(stale["status"], "unknown");
    assert!(!other_token.is_cancelled());

    let token = CancellationToken::new();
    fixture
        .service
        .runtime
        .clone_jobs
        .0
        .lock()
        .unwrap()
        .insert(receipt.nonce.clone(), token.clone());
    // A target-only cancel must not affect even our exact active receipt.
    let body: WorkspaceOpBody = serde_json::from_value(json!({
        "action": "clone_cancel", "targetDir": target, "expectedGeneration":fixture.generation,
    }))
    .unwrap();
    let implicit = workspace_op(
        State(fixture.service.clone()),
        ConnectInfo("127.0.0.1:33333".parse().unwrap()),
        fixture.headers.clone(),
        Json(body),
    )
    .await;
    assert_eq!(implicit.unwrap_err().0, "invalid_clone_operation");
    assert!(!token.is_cancelled());

    let cancelling = fixture
        .route("clone_cancel", &target, &id, None)
        .await
        .unwrap();
    assert_eq!(cancelling["status"], "cancelling");
    assert!(token.is_cancelled());
    assert!(!other_token.is_cancelled());
}

#[test]
fn queued_clone_deadline_is_checked_before_staging_or_spawning() {
    let fixture = Fixture::new();
    let target = fixture.root.join("expired-before-start");
    let epoch = fixture
        .service
        .runtime
        .auth
        .lock()
        .unwrap()
        .handover_epoch(&fixture.device)
        .unwrap();
    let binding = Binding::new(&fixture.service, fixture.device.clone(), epoch, target)
        .map_err(|error| error.0)
        .unwrap();
    let token = CancellationToken::new();
    let mut receipt = Receipt {
        nonce: uuid::Uuid::new_v4().to_string(),
        status: "running".into(),
        error: None,
        host_proxy_used: false,
        cleanup_pending: false,
    };
    run_clone(
        &fixture.service,
        &binding,
        "https://example.invalid/team/source.git",
        None,
        &token,
        Instant::now(),
        &mut receipt,
    );
    assert_eq!(receipt.status, "failed");
    assert_eq!(receipt.error.as_deref(), Some("clone_timeout"));
    assert!(!binding.target.exists());
    assert!(!receipt.cleanup_pending);
    fixture.assert_no_staging();
}

#[tokio::test]
#[ignore = "Hosted native Git and loopback process/network ownership verification"]
async fn mobile_clone_managed_process_cancel_revoke_and_reconcile() {
    let fixture = Fixture::new();
    // A local source and real Git clone test publication and a lost response
    // without personal credentials or a real external repository.
    let source = fixture.root.join("source");
    fs::create_dir(&source).unwrap();
    let git = |args: &[&str]| {
        crate::orchestration::worktree_mgr::WorktreeManager::run_safe_git(&source, args).unwrap()
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.name", "Fixture"]);
    git(&["config", "user.email", "fixture@example.invalid"]);
    fs::write(source.join("readme.txt"), "fixture").unwrap();
    git(&["add", "readme.txt"]);
    git(&["commit", "-qm", "fixture"]);
    let target = fixture.root.join("clone-ok");
    let id = uuid::Uuid::new_v4().to_string();
    let started = fixture
        .route("clone", &target, &id, source.to_str())
        .await
        .unwrap();
    assert_eq!(started["status"], "running");
    let success = fixture.wait_terminal(&target, &id).await;
    assert_eq!(success["status"], "succeeded");
    assert_eq!(
        fs::read_to_string(target.join("readme.txt")).unwrap(),
        "fixture"
    );
    fixture.assert_no_staging();
    let core = fixture.service.core.state().core.orchestration.service();
    // The terminal DB receipt can become visible just before the worker
    // releases the active guard. Model a restarted Core only after it does.
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if fixture
                .service
                .runtime
                .clone_jobs
                .0
                .lock()
                .unwrap()
                .is_empty()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    // Model a crash after rename but before committing the final result.
    core.commit(|store| {
        store.conn.execute(
            "UPDATE idempotency_keys SET state='in_flight',receipt_json=json_set(receipt_json,'$.status','running')
             WHERE command=?1 AND request_id=?2",params![COMMAND,id],
        ).unwrap();
        Ok(())
    }).unwrap();
    let recovery = fixture
        .route("clone_status", &target, &id, None)
        .await
        .unwrap();
    assert_eq!(recovery["status"], "succeeded");
    assert_eq!(recovery["destinationExists"], true);
    assert_eq!(
        fixture
            .route("clone", &target, &id, source.to_str())
            .await
            .unwrap()["status"],
        "succeeded"
    );
    assert!(
        fixture
            .route(
                "clone",
                &target,
                &id,
                Some("https://example.invalid/team/x.git")
            )
            .await
            .is_err()
    );

    for revoke in [false, true] {
        // Git connects to a trusted disposable loopback proxy which deliberately
        // never answers CONNECT. Cancel/revoke must close the socket and reap
        // the actual Git process tree, not simply drop an HTTP handler.
        let proxy = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        fixture
            .service
            .runtime
            .set_clone_proxy(Some(format!("http://{}", proxy.local_addr().unwrap())));
        let target = fixture.root.join(if revoke { "revoke" } else { "cancel" });
        let id = uuid::Uuid::new_v4().to_string();
        let response = fixture
            .route(
                "clone",
                &target,
                &id,
                Some("https://example.invalid/team/x.git"),
            )
            .await
            .unwrap();
        assert_eq!(response["status"], "running");
        let (mut socket, _) = tokio::time::timeout(Duration::from_secs(15), proxy.accept())
            .await
            .unwrap()
            .unwrap();
        let mut buf = [0u8; 1024];
        let n = tokio::time::timeout(Duration::from_secs(5), socket.read(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert!(String::from_utf8_lossy(&buf[..n]).contains("CONNECT example.invalid:443"));
        if revoke {
            fixture
                .service
                .runtime
                .auth
                .lock()
                .unwrap()
                .revoke(&fixture.device)
                .unwrap();
        } else {
            let response = fixture
                .route("clone_cancel", &target, &id, None)
                .await
                .unwrap();
            assert_eq!(response["status"], "cancelling");
        }
        tokio::time::timeout(Duration::from_secs(10), async {
            while socket.read(&mut buf).await.unwrap_or(0) != 0 {}
        })
        .await
        .expect("cancellation must stop network IO");
        if revoke {
            tokio::time::timeout(Duration::from_secs(15), async {
                loop {
                    let value = core
                        .with_store(|s| {
                            s.conn.query_row(
                        "SELECT state FROM idempotency_keys WHERE command=?1 AND request_id=?2",
                        params![COMMAND,id], |r|r.get::<_,String>(0)
                    ).map_err(|e|e.to_string())
                        })
                        .unwrap();
                    if value == "committed" {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            })
            .await
            .unwrap();
            assert!(
                fixture
                    .route("clone_status", &target, &id, None)
                    .await
                    .is_err()
            );
        } else {
            let result = fixture.wait_terminal(&target, &id).await;
            assert_eq!(result["status"], "cancelled");
            assert_eq!(result["cleanupPending"], false);
        }
        assert!(!target.exists());
        fixture.assert_no_staging();
    }
}

#[tokio::test]
async fn r41_regranted_device_can_reconcile_its_exact_prior_terminal_clone() {
    let fixture = Fixture::new();
    let target = fixture.root.join("old-terminal");
    let core = fixture.service.core.state().core.orchestration.service();
    let (binding, id, receipt) = {
        let auth = fixture.service.runtime.auth.lock().unwrap();
        let epoch = auth.handover_epoch(&fixture.device).unwrap();
        (
            Binding::new(
                &fixture.service,
                fixture.device.clone(),
                epoch,
                target.clone(),
            )
            .map_err(|e| e.0)
            .unwrap(),
            uuid::Uuid::new_v4().to_string(),
            Receipt {
                nonce: uuid::Uuid::new_v4().to_string(),
                status: "cancelled".into(),
                error: Some("clone_revoked".into()),
                host_proxy_used: false,
                cleanup_pending: false,
            },
        )
    };
    core.commit(|store| {
        store.conn.execute(
            "INSERT INTO idempotency_keys(generation,principal_id,command,request_id,args_hash,state,entity_ref,receipt_json,expires_at,created_at) VALUES(?1,?2,?3,?4,'fixture','committed',?5,?6,?7,?8)",
            params![binding.generation,binding.owner,COMMAND,id,binding.target_hash,serde_json::to_string(&receipt).unwrap(),i64::MAX,now_ms()]
        ).unwrap();
        Ok(())
    }).unwrap();
    {
        let mut auth = fixture.service.runtime.auth.lock().unwrap();
        let allowed = auth.capabilities_for(&fixture.device).unwrap();
        auth.set_capabilities(
            &fixture.device,
            DeviceCapabilities {
                operate: false,
                ..allowed
            },
        )
        .unwrap();
        auth.set_capabilities(&fixture.device, allowed).unwrap();
        assert_ne!(auth.handover_epoch(&fixture.device), Some(binding.epoch));
    }
    let status = fixture
        .route("clone_status", &target, &id, None)
        .await
        .unwrap();
    assert_eq!(status["status"], "cancelled");
    assert_eq!(status["operationId"], id);
    assert!(!target.exists());
}

#[test]
fn r41_empty_vault_workspace_holds_real_profile_lease_until_publication() {
    let fixture = Fixture::new();
    let state = fixture.service.core.state();
    assert!(!state.core.vault.is_initialized().unwrap());
    let root = taomni_profile_locks::ProfileRoot::prepare(fixture._dir.path()).unwrap();
    let fence = VaultFence::begin(
        &fixture.service,
        state.core.orchestration.service().vault_epoch(),
        Instant::now() + Duration::from_secs(5),
    )
    .unwrap_or_else(|error| panic!("workspace guard failed: {}", error.0));
    assert!(taomni_profile_locks::VaultOperationLease::try_write(&root).is_err());
    assert!(fence.with_current(&fixture.service, || Ok(())).is_ok());
    drop(fence);
    assert!(taomni_profile_locks::VaultOperationLease::try_write(&root).is_ok());
}

#[tokio::test]
async fn r41_locked_vault_prevents_workspace_creation_and_clone_start() {
    let fixture = Fixture::new();
    let core = fixture.service.core.state().core.orchestration.service();
    core.on_vault_locked(now_ms()).unwrap();
    let target = fixture.root.join("locked-create");
    let id = uuid::Uuid::new_v4().to_string();
    assert!(fixture.route("create", &target, &id, None).await.is_err());
    assert!(!target.exists());
    assert!(
        fixture
            .route(
                "clone",
                &target,
                &id,
                Some("https://example.invalid/team/x.git")
            )
            .await
            .is_err()
    );
    assert!(!target.exists());
    assert!(
        fixture
            .service
            .runtime
            .clone_jobs
            .0
            .lock()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn r41_mobile_answer_is_bound_to_current_reply_authority_and_receipt() {
    use crate::mobile::orchestration_routes::{AnswerBody, answer};
    use crate::orchestration::contract::{AskQuestionParams, CreateRunParams, CreateTaskParams};
    let fixture = Fixture::new();
    let core = fixture.service.core.state().core.orchestration.service();
    let (question, dispatch) = core
        .commit(|store| {
            let (run, _) = store.create_run(
                "human",
                &CreateRunParams {
                    project_id: "repo".into(),
                    base_ref: "main".into(),
                    objective: "Question fixture".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                now_ms(),
            )?;
            store.create_task(
                &CreateTaskParams {
                    run_id: run,
                    title: "Question".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({"planOnly":false}),
                    requested_scope: vec!["worktree:read".into()],
                    branch: None,
                },
                now_ms(),
            )?;
            let claim = store.claim_next(now_ms())?.unwrap();
            store.mark_dispatch_active(&claim.dispatch_id, now_ms())?;
            let (id, _) = store.ask_question(
                &AskQuestionParams {
                    dispatch_id: claim.dispatch_id.clone(),
                    question_id: None,
                    body: "Question?".into(),
                    allowed_responders: vec!["human".into()],
                    deadline_ms: None,
                },
                now_ms(),
            )?;
            Ok((id, claim.dispatch_id))
        })
        .unwrap();
    let (old, current) = {
        let mut auth = fixture.service.runtime.auth.lock().unwrap();
        let enabled = DeviceCapabilities {
            reply: true,
            ..auth.capabilities_for(&fixture.device).unwrap()
        };
        auth.set_capabilities(&fixture.device, enabled).unwrap();
        let old = auth
            .authority_for(&fixture.device)
            .unwrap()
            .reply_epoch
            .to_string();
        auth.set_capabilities(
            &fixture.device,
            DeviceCapabilities {
                observe: false,
                ..enabled
            },
        )
        .unwrap();
        auth.set_capabilities(&fixture.device, enabled).unwrap();
        (
            old,
            auth.authority_for(&fixture.device)
                .unwrap()
                .reply_epoch
                .to_string(),
        )
    };
    async fn post(
        fixture: &Fixture,
        question: &str,
        dispatch: &str,
        epoch: Option<&str>,
    ) -> Result<Value, String> {
        let body: AnswerBody = serde_json::from_value(json!({
            "questionId": question, "dispatchId": dispatch, "revision":"1", "body":"Proceed",
            "expectedGeneration":fixture.generation,"requestId":"answer-fixture", "replyAuthorityEpoch":epoch,
        })).unwrap();
        answer(
            State(fixture.service.clone()),
            ConnectInfo("127.0.0.1:33333".parse().unwrap()),
            fixture.headers.clone(),
            Json(body),
        )
        .await
        .map(|v| v.0)
        .map_err(|e| e.0)
    }
    assert_eq!(
        post(&fixture, &question, &dispatch, None)
            .await
            .unwrap_err(),
        "reply_authority_changed"
    );
    assert_eq!(
        post(&fixture, &question, &dispatch, Some(&old))
            .await
            .unwrap_err(),
        "reply_authority_changed"
    );
    let first = post(&fixture, &question, &dispatch, Some(&current))
        .await
        .unwrap();
    assert_eq!(
        post(&fixture, &question, &dispatch, Some(&current))
            .await
            .unwrap(),
        first
    );
    // Exactly one committed result; prior-epoch requests never receive it.
    assert_eq!(
        post(&fixture, &question, &dispatch, Some(&old))
            .await
            .unwrap_err(),
        "reply_authority_changed"
    );
}

#[path = "orchestration_workspace_tests.rs"]
mod workspace;
