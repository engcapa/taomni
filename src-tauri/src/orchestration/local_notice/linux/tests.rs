//! Synthetic isolated unit fixtures. Exercise the real scheduler and durable
//! authorization boundary without opening a bus, executing a provider, or
//! delivering any desktop notification.
use super::*;
use crate::orchestration::{
    contract::{
        AuthenticatedPrincipal, CreateRunParams, CreateTaskParams, WorkerDoneParams, WorkerOutcome,
    },
    domain_auth::dispatch_has_public_code_egress,
    domain_replay,
    policy::SensitivityLabel,
};
use std::sync::atomic::{AtomicU64, Ordering};
use tempfile::TempDir;

#[path = "ledger_tests.rs"]
mod ledger;

pub(super) fn settle(service: &OrchestrationService, state: StatusKind) -> Target {
    service
        .commit(|s| {
            let now = now_ms();
            let (run_id, _) = s.create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: "private-project".into(),
                    base_ref: "main".into(),
                    objective: "private-objective".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                now,
            )?;
            s.create_task(
                &CreateTaskParams {
                    run_id: run_id.clone(),
                    title: "private-title".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({"input":"private-content"}),
                    requested_scope: vec!["workspace.read".into()],
                    branch: None,
                },
                now,
            )?;
            let claim = s.claim_next(now)?.expect("ready task");
            assert_eq!(run_id, claim.run_id);
            s.mark_dispatch_active(&claim.dispatch_id, now)?;
            fn revision(s: &OrchestrationStore, task: &str) -> String {
                s.conn
                    .query_row("SELECT revision FROM tasks WHERE id=?1", [task], |r| {
                        r.get::<_, i64>(0)
                    })
                    .unwrap()
                    .to_string()
            }
            s.worker_done(
                &WorkerDoneParams {
                    task_id: claim.task_id.clone(),
                    dispatch_id: claim.dispatch_id.clone(),
                    revision: revision(s, &claim.task_id),
                    outcome: match state {
                        StatusKind::Completed => WorkerOutcome::Succeeded,
                        StatusKind::Failed => WorkerOutcome::Failed,
                    },
                    evidence_refs: vec!["private-evidence".into()],
                },
                now,
            )?;
            s.confirm_stop(&claim.dispatch_id, now)?;
            Ok(Target {
                run_id,
                revision: revision(s, &claim.task_id),
                task_id: claim.task_id,
                state,
                attempt: 1,
                updated_at_ms: now,
            })
        })
        .unwrap()
}

fn client(service: Arc<OrchestrationService>, target: Target) -> Client {
    let main = service.subscribe("main").unwrap();
    assert!(
        main.capabilities
            .iter()
            .any(|x| x == "notification.taskStatus")
    );
    let binding = Binding {
        generation: service.generation().to_owned(),
        subscription_id: main.subscription_id,
        context: fresh(),
        target,
    };
    let original = Owner::capture(&service, "main", 7, binding).unwrap();
    Client {
        service,
        window: Window::Fixture(AtomicU64::new(7)),
        original,
    }
}

fn reopen(dir: &TempDir) -> Arc<OrchestrationService> {
    Arc::new(OrchestrationService::open_persistent(dir.path(), "unit-notices").unwrap())
}

pub(super) fn fixture(state: StatusKind) -> (TempDir, Client) {
    let dir = tempfile::tempdir().unwrap();
    let service = reopen(&dir);
    let task = settle(&service, state);
    (dir, client(service, task))
}

pub(super) fn same_window(c: &Client) -> Client {
    Client {
        service: c.service.clone(),
        window: Window::Fixture(AtomicU64::new(7)),
        original: c.original.clone(),
    }
}

fn source(c: &Client) -> Source {
    c.inspect(|s, _| Ok(s)).unwrap()
}

fn review(c: &Client, language: Language) -> String {
    let reply = c.stage(source(c), language, transport::fixture()).unwrap();
    assert_eq!(reply["binding"], json!(c.original.binding));
    assert_eq!(reply["result"]["language"], json!(language));
    assert_eq!(
        reply["result"]["body"],
        language.body(c.original.binding.target.state)
    );
    assert_eq!(reply["result"]["title"], "Taomni");
    assert!(!reply.to_string().contains("private-"));
    reply["result"]["review"].as_str().unwrap().to_owned()
}

fn ticket(c: &Client) -> Arc<Ticket> {
    let token = review(c, Language::English);
    c.claim(&token, Language::English).unwrap()
}

fn sql(c: &Client, query: &str) {
    c.service
        .commit(|s| {
            s.conn.execute_batch(query).unwrap();
            Ok(())
        })
        .unwrap();
}

#[test]
fn r1296_shell_document_is_not_a_remote_frame_plugin_or_dev_server_in_release() {
    let allowed = |src: &str, dev| shell_document(&tauri::Url::parse(src).unwrap(), dev);
    assert!(allowed("tauri://localhost/", false));
    assert!(allowed("tauri://localhost/index.html#workspace", false));
    assert!(allowed("http://localhost:1980/", true));
    for candidate in [
        "http://localhost:1980/",
        "tauri://localhost:1980/",
        "tauri://localhost/office.html",
        "tauri://user@localhost/",
        "tauri://localhost/renderer/index.html",
        "https://localhost/",
        "tauri://localhost.example/",
        "about:blank",
    ] {
        assert!(!allowed(candidate, false));
    }
}

#[test]
fn r1296_main_registration_does_not_enable_generics_or_secondary_windows() {
    let (_dir, c) = fixture(StatusKind::Completed);
    let registry = include_str!("../../../commands/orchestration.rs");
    assert!(registry.contains("\"orchestration_local_notice\""));
    assert!(registry.contains("::notice::orchestration_local_notice,"));
    assert!(!include_str!("../../domain_dispatch.rs").contains(ACTION));
    assert!(crate::orchestration::command_authority::requires_unlocked_vault(COMMAND));
    let monitor = c.service.subscribe("monitor").unwrap();
    assert!(
        !monitor
            .capabilities
            .iter()
            .any(|x| x == "notification.taskStatus")
    );
    let mut binding = c.original.binding.clone();
    assert!(Owner::capture(&c.service, "monitor", 7, binding.clone()).is_err());
    binding.subscription_id = monitor.subscription_id;
    assert!(Owner::capture(&c.service, "main", 7, binding).is_err());
}

#[test]
fn r1296_dedicated_action_cannot_be_combined_with_worker_or_egress_grants() {
    let (_dir, c) = fixture(StatusKind::Completed);
    let store = c.service.store_guard().unwrap();
    let now = now_ms();
    let owner = AuthenticatedPrincipal::desktop_human("main", now);
    let grant = proof::grant(c.original.epoch, now + TTL);
    assert!(!dispatch_has_public_code_egress(&store, &owner, &grant).unwrap());
    proof::scope(&store, c.original.epoch, now + TTL).unwrap();
    assert!(proof::scope(&store, c.original.epoch, now).is_err());
    let mut delegated = owner.clone();
    delegated.run_id = Some(c.original.binding.target.run_id.clone());
    assert!(dispatch_has_public_code_egress(&store, &delegated, &grant).unwrap());
    for i in 0..4 {
        let mut modified = proof::grant(c.original.epoch, now + TTL);
        match i {
            0 => {
                modified.actions.insert("notification.send".into());
            }
            1 => {
                modified.permitted_labels.insert(SensitivityLabel::Public);
            }
            2 => {
                modified.permitted_destinations.insert("local".into());
            }
            _ => {
                modified.worktree_root = Some("/tmp".into());
            }
        }
        assert!(dispatch_has_public_code_egress(&store, &owner, &modified).unwrap());
    }
}

#[test]
fn r1296_rejects_free_form_content_unknown_fields_and_silent_consent() {
    let (_dir, c) = fixture(StatusKind::Completed);
    let binding = json!(c.original.binding);
    let parse = |command: Value| {
        serde_json::from_value::<Request>(json!({"binding":binding,"command":command}))
    };
    assert!(parse(json!({"type":"status"})).is_ok());
    assert!(parse(json!({"type":"review","language":"zh-CN"})).is_ok());
    for command in [
        json!({"type":"review","language":"zh"}),
        json!({"type":"review","language":"en","title":"custom"}),
        json!({"type":"submit","language":"en","review":fresh()}),
        json!({"type":"submit","language":"en","review":fresh(),"confirmed":true,"body":"text"}),
        json!({"type":"cancel","review":fresh(),"retry":true}),
        json!({"type":"status","path":"/private"}),
        json!({"type":"send","clipboard":true}),
    ] {
        assert!(parse(command).is_err());
    }
    let mut extra = binding;
    extra["target"]["destination"] = json!("remote");
    assert!(
        serde_json::from_value::<Request>(json!({"binding":extra,"command":{"type":"status"}}))
            .is_err()
    );
}

#[test]
fn r1296_legacy_event_receipt_keeps_its_bit_but_cannot_claim_os_delivery() {
    let event = json!({"sent":true,"eventSeq":"9","windowCount":2,"title":"private-title",
        "body":"private-content","notificationId":format!("notif-{}",Uuid::new_v4().simple())});
    let saved = domain_replay::protect("b", "notification.send", &event);
    assert!(domain_replay::release("changed", saved.clone()).is_err());
    let local = domain_replay::release("b", saved.clone()).unwrap();
    assert_eq!(local["sent"], true);
    assert_eq!(local["channel"], "localEvent");
    assert_eq!(local["eventQueued"], true);
    assert_eq!(local["deliveryConfirmed"], false);
    assert_eq!(local["systemRequested"], false);
    assert!(!local.to_string().contains("private-"));
    for (k, v) in [
        ("eventSeq", json!("0")),
        ("windowCount", json!(7)),
        ("sent", json!(false)),
        ("systemRequested", json!(true)),
        ("deliveryConfirmed", json!(true)),
        ("body", json!("secret")),
    ] {
        let mut forged = saved.clone();
        forged["result"][k] = v;
        assert!(domain_replay::release("b", forged).is_err());
    }
}

#[test]
fn r1296_target_and_review_require_exact_settlement_identity() {
    let (_dir, c) = fixture(StatusKind::Completed);
    let store = c.service.store_guard().unwrap();
    let original = &c.original.binding.target;
    assert!(proof::load(&store, original).is_ok());
    for i in 0..9 {
        let mut wrong = original.clone();
        match i {
            0 => wrong.task_id = format!("task-{}", Uuid::new_v4().simple()),
            1 => wrong.run_id = format!("run-{}", Uuid::new_v4().simple()),
            2 => wrong.state = StatusKind::Failed,
            3 => wrong.revision = "999999".into(),
            4 => wrong.revision = format!("0{}", original.revision),
            5 => wrong.attempt = 2,
            6 => wrong.updated_at_ms -= 1,
            7 => wrong.run_id = "run-test".into(),
            _ => wrong.attempt = 0,
        }
        assert!(proof::load(&store, &wrong).is_err());
    }
}

#[test]
fn r1296_source_rejects_mismatched_event_status_ownership_or_open_work() {
    let (_dir, c) = fixture(StatusKind::Failed);
    let store = c.service.store_guard().unwrap();
    let target = &c.original.binding.target;
    let original = proof::load(&store, target).unwrap();
    for mutation in [
        "UPDATE events SET projection_json='{}' WHERE event_type='dispatch.claimed'",
        "UPDATE events SET projection_json='{}' WHERE event_type='dispatch.settled'",
        "UPDATE events SET revision=3 WHERE event_type='dispatch.settled'",
        "UPDATE events SET generation='prior' WHERE event_type='dispatch.claimed'",
        "UPDATE runs SET coordinator_principal='automation'",
        "UPDATE runs SET state='archived'",
        "UPDATE tasks SET depth=1",
        "UPDATE tasks SET role='coordinator'",
        "UPDATE tasks SET spec_json='{\"planOnly\":true}'",
        "UPDATE dispatches SET slot_held=1",
        "UPDATE dispatches SET submission='prepared'",
        "UPDATE dispatches SET outcome='succeeded'",
        "UPDATE dispatches SET fenced_at=1",
        "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
        SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at
        FROM events WHERE event_type='dispatch.settled'",
        "INSERT INTO effects(operation_id,run_id,task_id,dispatch_id,request_id,kind,target_ref,state,created_at,updated_at)
        SELECT 'fx',t.run_id,t.id,d.id,'r','test','t','unknown',1,1 FROM tasks t JOIN dispatches d ON t.id=d.task_id",
    ] {
        store.conn.execute_batch("SAVEPOINT malformed").unwrap();
        // Either the immutable-store guard or the read boundary must refuse it.
        if store.conn.execute(mutation,[]).is_ok() {
            assert!(proof::load(&store,target).is_err(),"{mutation}");
        }
        store.conn.execute_batch("ROLLBACK TO malformed; RELEASE malformed").unwrap();
        assert!(proof::load(&store,target).is_ok_and(|s|s==original));
    }
}

#[test]
fn r1296_subscription_context_language_renderer_and_previews_are_not_interchangeable() {
    let (_dir, c) = fixture(StatusKind::Failed);
    let token = review(&c, Language::Chinese);
    assert!(
        c.stage(source(&c), Language::English, transport::fixture())
            .is_err()
    );
    assert!(c.claim(&token, Language::English).is_err());
    assert!(c.claim(&fresh(), Language::Chinese).is_err());
    let mut other = same_window(&c);
    other.original.binding.context = fresh();
    assert!(other.claim(&token, Language::Chinese).is_err());
    let mut other = same_window(&c);
    other.original.binding.subscription_id = c.service.subscribe("main").unwrap().subscription_id;
    assert!(other.claim(&token, Language::Chinese).is_err());
    let mut other = same_window(&c);
    other.original.renderer = 9;
    assert!(other.claim(&token, Language::Chinese).is_err());
    let t = c.claim(&token, Language::Chinese).unwrap();
    assert!(c.claim(&token, Language::Chinese).is_err());
    assert_eq!(t.view()["body"], "一项任务失败。");
}

#[test]
fn r1296_generation_context_and_target_cannot_be_inferred_from_a_snapshot() {
    let (_dir, c) = fixture(StatusKind::Completed);
    for i in 0..5 {
        let mut changed = c.original.binding.clone();
        match i {
            0 => changed.generation.push('x'),
            1 => changed.context = "token".into(),
            2 => changed.subscription_id.clear(),
            3 => changed.target.attempt = 0,
            _ => changed.target.revision = "0".into(),
        }
        assert!(Owner::capture(&c.service, "main", 7, changed).is_err());
    }
}

#[test]
fn r1296_review_uses_two_clocks_and_never_outlives_the_original_deadline() {
    let (_dir, c) = fixture(StatusKind::Completed);
    let token = review(&c, Language::English);
    let mut pending = c
        .service
        .desktop_actions
        .notifications
        .pending
        .lock()
        .unwrap();
    let t = Arc::get_mut(&mut pending.as_mut().unwrap().ticket).unwrap();
    assert!(!t.live(t.started - 1));
    assert!(t.live(t.started));
    assert!(t.live(t.expires() - 1));
    assert!(!t.live(t.expires()));
    t.timer = Instant::now() - Duration::from_secs(31);
    drop(pending);
    assert!(c.claim(&token, Language::English).is_err());
    assert_ne!(review(&c, Language::English), token);
}

#[tokio::test(flavor = "current_thread")]
async fn r1296_cancel_and_unchecked_submit_never_reach_the_transport() {
    let (_dir, c) = fixture(StatusKind::Completed);
    let token = review(&c, Language::English);
    assert!(
        same_window(&c)
            .run(Command::Submit {
                review: token.clone(),
                language: Language::English,
                confirmed: false
            })
            .await
            .is_err()
    );
    assert!(
        same_window(&c)
            .run(Command::Cancel { review: fresh() })
            .await
            .is_err()
    );
    let reply = same_window(&c)
        .run(Command::Cancel {
            review: token.clone(),
        })
        .await
        .unwrap();
    assert_eq!(reply["result"]["status"], "cancelled");
    assert!(c.claim(&token, Language::English).is_err());
    let status = c.run(Command::Status {}).await.unwrap();
    assert_eq!(status["result"], json!({"status":"available"}));
}

#[test]
fn r1296_revoked_subscription_cannot_reopen_with_a_new_subscription() {
    let (_dir, c) = fixture(StatusKind::Completed);
    let t = ticket(&c);
    assert!(c.service.unsubscribe(&c.original.binding.subscription_id));
    let next = client(c.service.clone(), c.original.binding.target.clone());
    assert!(c.reserve(&t).is_err());
    assert!(next.claim(&t.token, Language::English).is_err());
    assert_ne!(review(&next, Language::English), t.token);
}

#[test]
fn r1296_vault_epoch_change_revokes_an_unconsumed_approval() {
    let (_dir, c) = fixture(StatusKind::Completed);
    let t = ticket(&c);
    c.service.on_vault_locked(now_ms()).unwrap();
    assert!(c.inspect(|_, _| Ok(())).is_err());
    assert!(Owner::capture(&c.service, "main", 7, c.original.binding.clone()).is_err());
    c.service.on_vault_unlocked();
    assert!(c.reserve(&t).is_err());
    let next = client(c.service.clone(), c.original.binding.target.clone());
    assert!(next.claim(&t.token, Language::English).is_err());
    assert_ne!(review(&next, Language::English), t.token);
}
