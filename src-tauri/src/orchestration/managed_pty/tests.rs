use super::*;
use crate::orchestration::{
    billing_admission,
    contract::{CreateRunParams, PrincipalRole},
    grant_lineage,
    supervisor_actors::{ResolvedAdapter, resolve_provider_model, write_private_lease_file},
};
use serde_json::{Value, json};
use std::io;

const AGENT: &str = "pty:aider";
const PROMPT: &str = "Explain the public example";
const SCOPE: [&str; 2] = ["worktree:read", "pty.review"];

fn config(id: &str) -> Value {
    json!({"id":id,"version":"1.2.3","workerSha256":"a".repeat(64),"cliSha256":"b".repeat(64),
        "executable":"/opt/qa/example"})
}

struct Catalog;
impl Catalog {
    fn use_config(rows: Value) -> Self {
        pty_catalog::FIXTURE.with(|v| v.replace(Some(rows.to_string())));
        Self
    }
}
impl Drop for Catalog {
    fn drop(&mut self) {
        pty_catalog::FIXTURE.with(|v| v.replace(None));
    }
}

#[test]
fn r119_each_of_the_37_pty_catalog_ids_requires_a_distinct_host_selection() {
    let all = crate::orchestration::adapters::agent_catalog();
    let rows: Vec<_> = all
        .iter()
        .filter(|v| v.transport == "pty")
        .map(|v| config(v.id))
        .collect();
    assert_eq!(rows.len(), 37);
    let _config = Catalog::use_config(json!(&rows));
    let visible = pty_catalog::projection();
    assert_eq!(visible.len(), 37);
    assert!(!json!(visible).to_string().contains("/opt/"));
    let mut refs = std::collections::HashSet::new();
    for row in &rows {
        let id = row["id"].as_str().unwrap();
        let agent = format!("pty:{id}");
        assert!(resolve_provider_model(id, None).is_err());
        assert_eq!(
            resolve_provider_model(&agent, None).unwrap().adapter,
            ResolvedAdapter::Pty
        );
        assert!(resolve_provider_model(&agent, Some("alternative")).is_err());
        assert!(refs.insert(pty_catalog::target(&agent).unwrap().binding()));
    }
    assert!(resolve_provider_model("pty:claude-code", None).is_err());
    for change in [
        json!({"id":"acp-v2-preview"}),
        json!({"workerSha256":"0".repeat(64)}),
        json!({"cliSha256":"0".repeat(64)}),
        json!({"args":["-x"]}),
        json!({"executable":"../example"}),
        json!({"version":"1\n2"}),
        json!({"cliSha256":"a".repeat(64)}),
    ] {
        let mut row = config("aider");
        row.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let _bad = Catalog::use_config(json!([row]));
        assert!(pty_catalog::projection().is_empty());
    }
    let _dupe = Catalog::use_config(json!([config("aider"), config("aider")]));
    assert!(pty_catalog::projection().is_empty());
}

fn input() -> CreateRunParams {
    CreateRunParams {
        project_id: "example".into(),
        lead_agent: AGENT.into(),
        base_ref: "main".into(),
        objective: PROMPT.into(),
        policy_ref: None,
    }
}

#[test]
fn r119_no_unreviewed_mixed_privileged_or_multiline_terminal_input() {
    let _config = Catalog::use_config(json!([config("aider")]));
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    for msg in [
        "",
        "/run",
        "@private",
        "\n",
        "!shell",
        "-argument",
        "\x1b[1mwrapped",
        "x\ry",
        "x\ny",
        "x\u{202e}y",
        "x\u{061c}y",
        "x\u{2064}y",
        "Bearer example",
        "sk-proj-opaque",
    ] {
        assert!(!pty_catalog::valid_prompt(msg));
    }
    assert!(!pty_catalog::valid_prompt(&"x".repeat(1025)));
    assert!(pty_catalog::valid_prompt("检查示例"));
    let scope = SCOPE.map(String::from);
    for optional in [
        vec![],
        vec!["model.request".into()],
        vec![scope[1].clone(), "document.edit".into()],
    ] {
        assert!(
            s.create_scoped_plan("desktop-human", &input(), &optional, 100)
                .is_err()
        );
    }
    let (run, task, _) = s
        .create_scoped_plan("desktop-human", &input(), &scope[1..], 100)
        .unwrap();
    assert_eq!(
        s.list_tasks_json(Some(&run))
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(
        s.narrow_plan_scope(
            &run,
            &[scope[0].clone(), scope[1].clone(), "worktree:write".into()]
        )
        .is_err()
    );
    assert!(
        s.approve_or_cancel_plan(&run, "desktop-human", "approve", None, None, None, 101)
            .is_err()
    );
    assert!(pty_catalog::check(&s, &task, AGENT).is_err());
    let _replacement = Catalog::use_config(json!([config("amp")]));
    assert!(
        s.approve_or_cancel_plan(
            &run,
            "desktop-human",
            "approve",
            Some("example"),
            Some("main"),
            Some(&scope),
            102
        )
        .is_err()
    );
    s.approve_or_cancel_plan(&run, "desktop-human", "cancel", None, None, None, 103)
        .unwrap();
}

#[derive(Default, Clone)]
struct Memory {
    output: Arc<Mutex<Vec<u8>>>,
    writes: Arc<Mutex<Vec<String>>>,
    partial: bool,
}
impl terminal::Endpoint for Memory {
    fn drain_into(&self, screen: &mut screen::Screen) -> Result<terminal::ReadStatus> {
        screen.push(&std::mem::take(&mut *self.output.lock().unwrap()))?;
        Ok(terminal::ReadStatus::Current)
    }
    fn send_line(&self, text: &str) -> io::Result<usize> {
        self.writes.lock().unwrap().push(text.into());
        Ok(if self.partial { 1 } else { text.len() + 1 })
    }
}

struct Fixture {
    _root: tempfile::TempDir,
    _catalog: Catalog,
    owner: Arc<OrchestrationService>,
    session: Arc<Session>,
    memory: Memory,
}
impl Fixture {
    fn new(partial: bool) -> Self {
        Self::with_config(partial, config("aider"), None)
    }
    fn with_config(partial: bool, preset: Value, limit: Option<u128>) -> Self {
        Self::program(AGENT, partial, preset, limit)
    }
    fn program(agent: &str, partial: bool, preset: Value, limit: Option<u128>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let config = Catalog::use_config(json!([preset]));
        let (owner, claim, path) = planned_for(root.path(), limit, agent);
        let now = now_ms();
        let grant = grant_lineage::dispatch_binding(
            &owner.store_guard().unwrap(),
            &claim.run_id,
            &claim.dispatch_id,
            now,
        )
        .unwrap();
        let memory = Memory {
            partial,
            ..Default::default()
        };
        memory
            .output
            .lock()
            .unwrap()
            .extend_from_slice(b"ready\x1b]133;A\x07");
        let session = Arc::new(Session {
            service: Arc::downgrade(&owner),
            vault: owner.vault_epoch(),
            dispatch: claim.dispatch_id,
            task: claim.task_id,
            run: claim.run_id,
            epoch: claim.epoch,
            agent: agent.into(),
            lease: path,
            preset: pty_catalog::target(agent).unwrap(),
            grant,
            id: "local-session".into(),
            panel: Mutex::new(Panel {
                master: Some(Box::new(memory.clone())),
                screen: screen::Screen::for_session(pty_catalog::target(agent).unwrap().capture()),
                ..Default::default()
            }),
            stop: CancellationToken::new(),
            retiring: AtomicBool::new(false),
        });
        owner.pty_sessions.register(&session).unwrap();
        Self {
            _root: root,
            _catalog: config,
            owner,
            session,
            memory,
        }
    }
    fn call(&self, window: &str, answer: Value) -> Result<Value> {
        let request = serde_json::from_value(json!({"generation":"g","taskId":self.session.task,
            "dispatchId":self.session.dispatch,"answer":answer}))
        .unwrap();
        execute(&self.owner, window, self.session.vault, request)
    }
    fn inspect(&self) -> Value {
        self.call("main", Value::Null).unwrap()
    }
    fn exited(&self, code: i32) {
        let mut panel = self.session.panel.lock().unwrap();
        panel.master = None;
        panel.ticket = None;
        panel.exit = Some(code);
    }
}
fn decide(view: &Value, action: &str) -> Value {
    json!({"review":view["review"],"action":action,"confirmed":true})
}

#[test]
fn r119_terminal_input_requires_latest_frame_and_one_human_decision_per_attempt() {
    let f = Fixture::new(false);
    assert!(f.call("detached", Value::Null).is_err());
    let first = f.inspect();
    assert_eq!(first["hints"], 1);
    assert_eq!(first["text"], "ready");
    assert_eq!(first["prompt"], PROMPT);
    let stale = decide(&first, "send");
    f.memory
        .output
        .lock()
        .unwrap()
        .extend_from_slice(b" changed");
    assert!(f.call("main", stale).is_err());
    let second = f.inspect();
    let view = f.inspect();
    assert!(f.call("main", decide(&second, "send")).is_err());
    assert!(f.memory.writes.lock().unwrap().is_empty());
    let send = decide(&view, "send");
    assert!(f.call("detached", send.clone()).is_err());
    assert!(f.call("main", decide(&view, "accept")).is_err());
    assert_eq!(f.call("main", send.clone()).unwrap()["status"], "written");
    assert!(f.call("main", send).is_err());
    let written = f.inspect();
    assert_eq!(written["canSend"], false);
    assert!(written["prompt"].is_null());
    assert_eq!(f.memory.writes.lock().unwrap().as_slice(), [PROMPT]);
    assert!(f.call("main", decide(&written, "accept")).is_err());
    f.exited(0);
    let exited = f.inspect();
    assert_eq!(exited["canAccept"], true);
    let receipt = f.call("main", decide(&exited, "accept")).unwrap();
    assert_eq!(receipt["status"], "reportAccepted");
    assert_eq!(receipt["outcome"], "succeeded");
    assert!(f.call("main", decide(&exited, "accept")).is_err());
    let store = f.owner.store_guard().unwrap();
    let rows = store.list_tasks_json(None).unwrap();
    assert_eq!(rows[0]["dispatchState"], "stopping");
    let event: String = store
        .conn
        .query_row(
            "SELECT group_concat(projection_json) FROM events WHERE event_type LIKE 'pty.%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!event.contains(PROMPT) && !event.contains("ready changed"));
}

#[test]
fn r119_partial_or_revoked_delivery_never_enables_success_or_resend() {
    for case in [
        "partial", "exit", "revoked", "locked", "lease", "prompt", "scope", "expanded", "alias",
        "backup",
    ] {
        let f = Fixture::new(case == "partial");
        let view = f.inspect();
        match case {
            "partial" => {
                assert_eq!(
                    f.call("main", decide(&view, "send")).unwrap()["status"],
                    "unknown"
                );
                let panel = f.inspect();
                assert_eq!(panel["canSend"], false);
                assert!(f.call("main", decide(&panel, "send")).is_err());
                f.exited(0);
            }
            "exit" => f.exited(0),
            "locked" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
                f.owner.on_vault_unlocked();
            }
            "lease" => {
                f.owner.leases.revoke_for_dispatch(&f.session.dispatch);
            }
            "revoked" => {
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute("UPDATE grants SET revoked_at=1", [])
                    .unwrap();
            }
            "prompt" => {
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute("UPDATE runs SET objective='changed'", [])
                    .unwrap();
            }
            "scope" => {
                f.owner.store_guard().unwrap().conn.execute("UPDATE tasks SET requested_scope_json='[\"worktree:write\",\"pty.review\"]'",[]).unwrap();
            }
            "expanded" | "alias" => {
                let extra = if case == "alias" {
                    "local"
                } else {
                    "local:desktop"
                };
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "UPDATE grants SET destinations_json=?1",
                        [json!(["local:workspace", extra]).to_string()],
                    )
                    .unwrap();
            }
            "backup" => {
                let path = f._root.path().join("backup.db");
                f.owner
                    .store_guard()
                    .unwrap()
                    .backup_to_path(&path)
                    .unwrap();
                let copy = OrchestrationStore::open(&path, "g").unwrap();
                assert!(pty_catalog::check(&copy, &f.session.task, AGENT).is_err());
                continue;
            }
            _ => unreachable!(),
        }
        assert!(f.call("main", decide(&view, "send")).is_err(), "{case}");
        if matches!(case, "exit" | "partial") {
            let done = f.inspect();
            assert_eq!(done["canAccept"], false);
            assert!(f.call("main", decide(&done, "accept")).is_err());
            assert_eq!(
                f.call("main", decide(&done, "fail")).unwrap()["outcome"],
                "failed"
            );
        } else {
            assert!(f.call("main", Value::Null).is_err(), "{case}");
            assert!(f.memory.writes.lock().unwrap().is_empty());
        }
    }
}

fn planned(
    root: &Path,
    limit: Option<u128>,
) -> (Arc<OrchestrationService>, ClaimedDispatch, PathBuf) {
    planned_for(root, limit, AGENT)
}

fn planned_for(
    root: &Path,
    limit: Option<u128>,
    agent: &str,
) -> (Arc<OrchestrationService>, ClaimedDispatch, PathBuf) {
    let owner = Arc::new(OrchestrationService::open_persistent(root, "g").unwrap());
    let now = now_ms();
    let claim = owner
        .commit(|s| {
            let scope = SCOPE.map(String::from);
            let (run, task, _) = s.create_scoped_plan(
                "desktop-human",
                &CreateRunParams {
                    lead_agent: agent.into(),
                    ..input()
                },
                &scope[1..],
                now,
            )?;
            s.approve_or_cancel_plan(
                &run,
                "desktop-human",
                "approve",
                Some("example"),
                Some("main"),
                Some(&scope),
                now,
            )?;
            assert_eq!(pty_catalog::check(s, &task, agent)?, PROMPT);
            if let Some(limit) = limit {
                let scope = format!("run:{run}");
                s.set_budget_policy(&scope, limit, None, now)?;
                crate::orchestration::run_budget::configure(
                    s,
                    &scope,
                    limit,
                    &json!({"turnNano":"10","turnMode":"reserve"}),
                )?;
            }
            let (claim, _) = billing_admission::claim(s, true, now)?.unwrap();
            s.mark_dispatch_active(&claim.dispatch_id, now)?;
            Ok(claim)
        })
        .unwrap();
    let lease = owner
        .leases
        .issue(
            &format!("worker:{}", claim.task_id),
            PrincipalRole::Worker,
            "g",
            owner.instance_id(),
            Some(claim.run_id.clone()),
            Some(claim.dispatch_id.clone()),
            1,
            "cli",
            now,
        )
        .unwrap();
    let path = write_private_lease_file(root, &claim.dispatch_id, &lease.token).unwrap();

    (owner, claim, path)
}

#[path = "exit_tests.rs"]
mod exit_tests;

#[path = "shell_hint_tests.rs"]
mod shell_hints;

#[path = "hosted.rs"]
mod hosted;

#[path = "capture_tests.rs"]
mod capture;

#[path = "continuation_tests.rs"]
mod continuation;
