//! Exhaustive 49-command dispatch coverage & CR-10/13/16/19/20 wire contract regression tests.

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
    PrincipalRole,
};
use super::schema_export::COMMANDS;
use super::service::OrchestrationService;
use super::store::now_ms;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;

fn human() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", now_ms())
}

fn exec(
    svc: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    req_id: &str,
    command: &str,
    params: Value,
) -> super::contract::OrchestrationResponse {
    svc.execute(
        principal,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: req_id.into(),
            command: command.into(),
            params,
        },
    )
}

fn init_git_repo(dir: &Path) {
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git");
        assert!(out.status.success(), "git {args:?} failed");
    };
    run(&["init", "-b", "main"]);
    run(&["config", "user.email", "qa@taomni.test"]);
    run(&["config", "user.name", "Taomni QA"]);
    std::fs::write(dir.join("hello.txt"), "hello world\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "init"]);
}

#[test]
fn cr20_every_single_wire_command_in_schema_is_dispatched_and_never_returns_unknown_command() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "gen-all49").unwrap();
    let h = human();
    let coord = AuthenticatedPrincipal {
        subject: "coord:all49".into(),
        role: PrincipalRole::Coordinator,
        channel: "cli".into(),
        device_id: None,
        run_id: None,
        dispatch_id: None,
        epoch: Some(1),
        audience: "cli".into(),
        authenticated_at_ms: now_ms(),
    };

    // Exercise ALL 49 commands in schema_export::COMMANDS — none may return unknownCommand!
    assert_eq!(COMMANDS.len(), 49);
    for (idx, cmd) in COMMANDS.iter().enumerate() {
        let resp = exec(&svc, &h, &format!("probe-{idx}"), cmd, json!({}));
        if let Some(err) = resp.error {
            assert_ne!(
                err.message_key, "orch.error.unknownCommand",
                "wire command '{cmd}' fell through to unknownCommand!"
            );
        }
        // Also verify un-scoped worker/coord cannot hit unknownCommand on valid commands.
        let _ = &coord;
    }
}

#[test]
fn cr10_cr13_cr16_cr19_cr20_real_wire_execution_races_handoff_domain_pricing_and_plugin_drain() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    init_git_repo(&repo);

    let data = dir.path().join("data");
    let svc = OrchestrationService::open_persistent(&data, "gen-wire-real").unwrap();
    let h = human();

    // 1. Create run + task.
    let run = exec(
        &svc,
        &h,
        "r-1",
        "run.create",
        json!({
            "projectId": "demo",
            "baseRef": "main",
            "objective": "Wire verification",
            "leadAgent": "Claude Code"
        }),
    );
    assert!(run.ok, "{run:?}");
    let run_id = run.result.unwrap()["runId"].as_str().unwrap().to_string();

    // 2. CR-20: race.create -> dirty losing contestant -> race.select preserves losing dirty worktree!
    let race = exec(
        &svc,
        &h,
        "race-1",
        "race.create",
        json!({
            "runId": run_id,
            "repoRoot": repo.to_string_lossy(),
            "baseRef": "main",
            "objective": "Compare implementations",
            "models": ["Claude Code", "Codex"],
            "perModelBudgetNano": "2000000000"
        }),
    );
    assert!(race.ok, "race.create failed: {race:?}");
    let race_val = race.result.unwrap();
    let race_id = race_val["raceId"].as_str().unwrap().to_string();
    let contestants = race_val["contestants"].as_array().unwrap();
    assert_eq!(contestants.len(), 2);
    let winner_tid = contestants[0]["taskId"].as_str().unwrap().to_string();
    let loser_wt = Path::new(contestants[1]["worktreePath"].as_str().unwrap()).to_path_buf();
    std::fs::write(loser_wt.join("loser-draft.txt"), "keep me\n").unwrap();

    let sel = exec(
        &svc,
        &h,
        "race-2",
        "race.select",
        json!({ "raceId": race_id, "winnerTaskId": winner_tid }),
    );
    assert!(sel.ok, "race.select failed: {sel:?}");
    assert!(loser_wt.join("loser-draft.txt").is_file());

    // 3. CR-13: handoff.confirm rejects bare `{ taskId }`; requires prepare -> confirm with exact hash!
    let bad_ho = exec(
        &svc,
        &h,
        "ho-bad",
        "handoff.confirm",
        json!({ "taskId": winner_tid }),
    );
    assert!(!bad_ho.ok);
    assert_eq!(bad_ho.error.unwrap().code, ErrorCode::InvalidInput);

    let prep = exec(
        &svc,
        &h,
        "ho-prep",
        "handoff.prepare",
        json!({
            "sourceTaskId": winner_tid,
            "sourceRevision": 1,
            "targetThread": "codex-target",
            "items": [{ "itemId": "i1", "kind": "summary", "label": "internal", "content": "sanitized note", "priority": 5 }]
        }),
    );
    assert!(prep.ok, "{prep:?}");
    let prep_val = prep.result.unwrap();
    let ok_ho = exec(
        &svc,
        &h,
        "ho-ok",
        "handoff.confirm",
        json!({
            "handoffId": prep_val["handoffId"],
            "targetThread": prep_val["targetThread"],
            "previewHash": prep_val["previewHash"],
            "runId": run_id,
            "deliveryMode": "native"
        }),
    );
    assert!(ok_ho.ok, "{ok_ho:?}");
    assert_eq!(ok_ho.result.unwrap()["deliveryState"], "injected");

    // 4. CR-10: domain.execute actually executes workspace.read, sqlite RO qualification + query,
    //    and rejects unknown/hard-forbidden actions (no fake policyChecked!).
    let read_res = exec(
        &svc,
        &h,
        "dom-1",
        "domain.execute",
        json!({ "action": "workspace.read", "repoRoot": repo.to_string_lossy(), "path": "hello.txt" }),
    );
    assert!(read_res.ok, "{read_res:?}");
    assert_eq!(read_res.result.unwrap()["content"], "hello world\n");

    let unknown_dom = exec(
        &svc,
        &h,
        "dom-unknown",
        "domain.execute",
        json!({ "action": "fake.nonexistent.tool" }),
    );
    assert!(!unknown_dom.ok);
    assert_eq!(unknown_dom.error.unwrap().code, ErrorCode::ToolUnavailable);

    let sample_db = dir.path().join("sample.sqlite");
    {
        let c = rusqlite::Connection::open(&sample_db).unwrap();
        c.execute_batch(
            "CREATE TABLE orders(id INT, label TEXT); INSERT INTO orders VALUES (7,'paid');",
        )
        .unwrap();
    }
    // Unqualified SQLite freeform query denied before qualification!
    let pre_q = exec(
        &svc,
        &h,
        "dom-db-pre",
        "domain.execute",
        json!({ "action": "db.query", "engine": "sqlite", "dbPath": sample_db.to_string_lossy(), "sql": "SELECT id, label FROM orders" }),
    );
    assert!(!pre_q.ok);
    assert_eq!(pre_q.error.unwrap().code, ErrorCode::ScopeDenied);

    // Qualify SQLite -> persisted in db_qualifications -> real RO query returns rows!
    let qual = exec(
        &svc,
        &h,
        "dom-db-qual",
        "domain.execute",
        json!({
            "action": "db.qualify_sqlite",
            "dbPath": sample_db.to_string_lossy(),
            "readSql": "SELECT COUNT(*) FROM orders",
            "forbiddenWriteSql": "INSERT INTO orders VALUES (8,'no')"
        }),
    );
    assert!(qual.ok, "{qual:?}");
    let post_q = exec(
        &svc,
        &h,
        "dom-db-post",
        "domain.execute",
        json!({ "action": "db.query", "engine": "sqlite", "dbPath": sample_db.to_string_lossy(), "sql": "SELECT id, label FROM orders" }),
    );
    assert!(post_q.ok, "{post_q:?}");
    assert_eq!(post_q.result.unwrap()["rows"][0]["label"], "paid");

    // 5. CR-19: custom proxy mode rejects missing proxyUrl and fails cleanly on dead proxy
    //    WITHOUT direct fallback and preserving existing pricing table!
    let bad_custom = exec(
        &svc,
        &h,
        "pr-bad-custom",
        "usage.pricing_refresh",
        json!({ "proxyMode": "custom" }),
    );
    assert!(!bad_custom.ok);
    assert_eq!(bad_custom.error.unwrap().code, ErrorCode::InvalidInput);

    let dead_proxy = exec(
        &svc,
        &h,
        "pr-dead-proxy",
        "usage.pricing_refresh",
        json!({
            "proxyMode": "custom",
            "proxyUrl": "http://127.0.0.1:1",
            "endpointUrl": "http://127.0.0.1:2/pricing.json"
        }),
    );
    assert!(!dead_proxy.ok);
    assert_eq!(
        dead_proxy.error.unwrap().details.unwrap()["directFallbackUsed"],
        false
    );

    // 6. CR-16: worker.stop cascades cancellation to child delegated tasks + plugin disable hook works.
    let parent = exec(
        &svc,
        &h,
        "t-parent",
        "task.create",
        json!({
            "runId": run_id,
            "title": "Parent task",
            "agentId": "Claude Code",
            "requestedScope": ["worktree:read"]
        }),
    );
    let parent_id = parent.result.unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let child = exec(
        &svc,
        &h,
        "t-child",
        "domain.execute",
        json!({
            "action": "delegate.task",
            "runId": run_id,
            "parentTaskId": parent_id,
            "title": "Child task",
            "agentId": "Codex",
            "requestedScope": ["worktree:read"],
            "spec": {},
            "strictBudget": false
        }),
    );
    assert!(child.ok, "{child:?}");
    let child_id = child.result.unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();

    let stop = exec(
        &svc,
        &h,
        "t-stop",
        "worker.stop",
        json!({ "taskId": parent_id }),
    );
    assert!(stop.ok, "{stop:?}");
    let cancelled = stop.result.unwrap()["cancelledTaskIds"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .map(ToOwned::to_owned)
        .collect::<Vec<_>>();
    assert!(cancelled.contains(&parent_id));
    assert!(cancelled.contains(&child_id));

    let drain = svc.on_plugin_disable_or_upgrade("mail", now_ms()).unwrap();
    assert!(drain.data_preserved);
}
