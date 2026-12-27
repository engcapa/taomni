//! Wire-command flow regression tests for R3-01, R3-06, R3-09, R3-13, and R3-15.

use super::approval::OperationPlan;
use super::contract::{
    AuthenticatedPrincipal, ErrorCode, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
    WorkerOutcome,
};
use super::service::OrchestrationService;
use super::store::now_ms;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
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
fn r3_01_r3_06_r3_13_r3_15_plan_approval_race_handoff_ack_domain_and_pricing_route() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    init_git_repo(&repo);

    let data = dir.path().join("data");
    let svc = OrchestrationService::open_persistent(&data, "gen-wire-real").unwrap();
    let h = human();

    // 1. R3-01: `run.plan` creates planOnly preview (ZERO claimable tasks!) -> `run.approve`
    //    flips tasks to claimable; double approval rejected; cancel settles Run!
    let planned = exec(
        &svc,
        &h,
        "plan-1",
        "run.plan",
        json!({
            "projectId": repo.to_string_lossy(),
            "baseRef": "main",
            "objective": "Full objective text preserved across approval",
            "leadAgent": "Claude Code"
        }),
    );
    assert!(planned.ok, "{planned:?}");
    let plan_run_id = planned.result.unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        svc.commit(|s| s.claim_next(now_ms())).unwrap().is_none(),
        "R3-01: planOnly tasks MUST NOT be claimed before human approval!"
    );
    let bad_appr = exec(
        &svc,
        &h,
        "plan-appr-bad",
        "run.approve",
        json!({ "runId": plan_run_id, "decision": "approve", "expectedProjectId": "/wrong/repo" }),
    );
    assert!(!bad_appr.ok);
    assert_eq!(bad_appr.error.unwrap().code, ErrorCode::PreviewStale);

    let ok_appr = exec(
        &svc,
        &h,
        "plan-appr-ok",
        "run.approve",
        json!({
            "runId": plan_run_id,
            "decision": "approve",
            "expectedProjectId": repo.to_string_lossy(),
            "expectedBaseRef": "main"
        }),
    );
    assert!(ok_appr.ok, "{ok_appr:?}");
    let dbl_appr = exec(
        &svc,
        &h,
        "plan-appr-dup",
        "run.approve",
        json!({ "runId": plan_run_id, "decision": "approve" }),
    );
    assert!(!dbl_appr.ok);
    let claimed_plan = svc.commit(|s| s.claim_next(now_ms())).unwrap();
    assert!(
        claimed_plan.is_some(),
        "R3-01: approved plan root task MUST be immediately claimable!"
    );

    let planned2 = exec(
        &svc,
        &h,
        "plan-2",
        "run.plan",
        json!({
            "projectId": repo.to_string_lossy(),
            "baseRef": "main",
            "objective": "Cancel me",
            "leadAgent": "Claude Code"
        }),
    );
    let cancel_run_id = planned2.result.unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let cancelled_plan = exec(
        &svc,
        &h,
        "plan-2-cancel",
        "run.approve",
        json!({ "runId": cancel_run_id, "decision": "cancel" }),
    );
    assert!(cancelled_plan.ok, "{cancelled_plan:?}");
    assert_eq!(cancelled_plan.result.unwrap()["decision"], "cancel");

    // 2. R3-01: `race.create` creates claimable contestants -> `race.select` REJECTS unexecuted
    //    contestant -> once completed & settled, `race.select` succeeds and preserves losing dirty worktree!
    let run = exec(
        &svc,
        &h,
        "r-1",
        "run.create",
        json!({
            "projectId": repo.to_string_lossy(),
            "baseRef": "main",
            "objective": "Wire verification",
            "leadAgent": "Claude Code"
        }),
    );
    assert!(run.ok, "{run:?}");
    let run_id = run.result.unwrap()["runId"].as_str().unwrap().to_string();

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

    let premature = exec(
        &svc,
        &h,
        "race-premature",
        "race.select",
        json!({ "raceId": race_id, "winnerTaskId": winner_tid }),
    );
    assert!(!premature.ok);
    assert_eq!(premature.error.unwrap().code, ErrorCode::Conflict);

    let mut w_claim = None;
    for _ in 0..4 {
        let Some(c) = svc.commit(|s| s.claim_next(now_ms())).unwrap() else {
            break;
        };
        if c.task_id == winner_tid {
            w_claim = Some(c);
            break;
        }
        svc.commit(|s| {
            s.mark_dispatch_active(&c.dispatch_id, now_ms())?;
            s.abandon_dispatch(&c.dispatch_id, now_ms())?;
            Ok(())
        })
        .unwrap();
    }
    let w_claim = w_claim.expect("race winner contestant must be claimable");
    assert_eq!(w_claim.task_id, winner_tid);
    svc.commit(|s| {
        s.mark_dispatch_active(&w_claim.dispatch_id, now_ms())?;
        s.worker_done(
            &super::contract::WorkerDoneParams {
                task_id: winner_tid.clone(),
                dispatch_id: w_claim.dispatch_id.clone(),
                revision: "2".into(),
                outcome: WorkerOutcome::Succeeded,
                evidence_refs: vec!["race:ok".into()],
            },
            now_ms(),
        )?;
        s.confirm_stop(&w_claim.dispatch_id, now_ms())?;
        Ok(())
    })
    .unwrap();

    let sel = exec(
        &svc,
        &h,
        "race-2",
        "race.select",
        json!({ "raceId": race_id, "winnerTaskId": winner_tid }),
    );
    assert!(sel.ok, "race.select failed: {sel:?}");
    assert!(loser_wt.join("loser-draft.txt").is_file());
    let sel_dup = exec(
        &svc,
        &h,
        "race-dup",
        "race.select",
        json!({ "raceId": race_id, "winnerTaskId": winner_tid }),
    );
    assert!(!sel_dup.ok);

    // 3. R3-13 & R4-04: handoff.prepare -> handoff.confirm (`pending`) -> target worker mail.check + mail.ack + handoff.ack (`injected`)!
    let bad_ho = exec(
        &svc,
        &h,
        "ho-bad",
        "handoff.confirm",
        json!({ "taskId": winner_tid }),
    );
    assert!(!bad_ho.ok);
    assert_eq!(bad_ho.error.unwrap().code, ErrorCode::InvalidInput);

    let target_res = exec(
        &svc,
        &h,
        "ho-target-task",
        "task.create",
        json!({
            "runId": run_id,
            "title": "Codex handoff recipient",
            "agentId": "Codex",
            "requestedScope": ["worktree:read"]
        }),
    );
    assert!(target_res.ok, "{target_res:?}");
    let target_tid = target_res.result.unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let mut target_claim = None;
    for _ in 0..8 {
        let Some(c) = svc.commit(|s| s.claim_next(now_ms())).unwrap() else {
            break;
        };
        svc.commit(|s| s.mark_dispatch_active(&c.dispatch_id, now_ms()))
            .unwrap();
        if c.task_id == target_tid {
            target_claim = Some(c);
            break;
        }
        svc.commit(|s| s.abandon_dispatch(&c.dispatch_id, now_ms()))
            .unwrap();
    }
    let target_claim = target_claim.expect("target handoff task must be claimable");
    let target_worker = AuthenticatedPrincipal {
        subject: format!("worker:{}", target_claim.dispatch_id),
        role: super::contract::PrincipalRole::Worker,
        channel: "cli".into(),
        device_id: None,
        run_id: Some(run_id.clone()),
        dispatch_id: Some(target_claim.dispatch_id.clone()),
        epoch: Some(target_claim.epoch as u64),
        audience: "cli".into(),
        authenticated_at_ms: now_ms(),
    };

    let prep = exec(
        &svc,
        &h,
        "ho-prep",
        "handoff.prepare",
        json!({
            "sourceTaskId": winner_tid,
            "sourceRevision": 1,
            "targetThread": target_tid,
            "items": [{ "itemId": "i1", "kind": "summary", "label": "internal", "content": "sanitized note", "priority": 5 }]
        }),
    );
    assert!(prep.ok, "{prep:?}");
    let prep_val = prep.result.unwrap();
    let handoff_id = prep_val["handoffId"].as_str().unwrap().to_string();
    let snap = svc.subscribe("main").unwrap();
    let projected = snap
        .tasks
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == winner_tid)
        .unwrap();
    assert_eq!(projected["handoff"]["recipient"], target_tid);
    assert_eq!(projected["handoff"]["fields"][0], "i1");

    let ok_ho = exec(
        &svc,
        &h,
        "ho-ok",
        "handoff.confirm",
        json!({
            "handoffId": handoff_id,
            "targetThread": prep_val["targetThread"],
            "previewHash": prep_val["previewHash"],
            "runId": run_id,
            "deliveryMode": "native"
        }),
    );
    assert!(ok_ho.ok, "{ok_ho:?}");
    let ok_ho_val = ok_ho.result.unwrap();
    assert_eq!(ok_ho_val["deliveryState"], "pending");
    let del_id = ok_ho_val["deliveryId"].as_str().unwrap().to_string();

    // Target worker must check & ack mailbox delivery before handoff.ack!
    let chk = exec(
        &svc,
        &target_worker,
        "ho-mail-check",
        "mail.check",
        json!({ "mailboxId": target_tid }),
    );
    assert!(chk.ok, "{chk:?}");
    let mack = exec(
        &svc,
        &target_worker,
        "ho-mail-ack",
        "mail.ack",
        json!({ "mailboxId": target_tid, "deliveryId": del_id, "consumerGeneration": 1 }),
    );
    assert!(mack.ok, "{mack:?}");
    let ack_ho = exec(
        &svc,
        &target_worker,
        "ho-ack",
        "handoff.ack",
        json!({ "handoffId": handoff_id, "recipientThread": target_tid, "deliveryId": del_id, "consumerGeneration": 1 }),
    );
    assert!(ack_ho.ok, "{ack_ho:?}");
    assert_eq!(ack_ho.result.unwrap()["deliveryState"], "injected");
    let _ = exec(
        &svc,
        &h,
        "wire-slots-up",
        "settings.update",
        json!({ "maxConcurrentSlots": 8 }),
    );

    // 4. R3-06 & R3-09: domain.execute with SQLite live identity + fixed SQL + single-use approval!
    let read_res = exec(
        &svc,
        &h,
        "dom-1",
        "domain.execute",
        json!({ "action": "workspace.read", "repoRoot": repo.to_string_lossy(), "path": "hello.txt" }),
    );
    assert!(read_res.ok, "{read_res:?}");
    assert_eq!(read_res.result.unwrap()["content"], "hello world\n");

    let sample_db = dir.path().join("sample.sqlite");
    {
        let c = rusqlite::Connection::open(&sample_db).unwrap();
        c.execute_batch(
            "CREATE TABLE orders(id INT, label TEXT); INSERT INTO orders VALUES (7,'paid');",
        )
        .unwrap();
    }
    let list_tbl = exec(
        &svc,
        &h,
        "dom-db-list",
        "domain.execute",
        json!({ "action": "db.list_tables", "engine": "sqlite", "dbPath": sample_db.to_string_lossy(), "sql": "DROP TABLE orders" }),
    );
    assert!(list_tbl.ok, "{list_tbl:?}");
    assert!(
        list_tbl.result.unwrap()["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["name"] == "orders")
    );
    let pre_q = exec(
        &svc,
        &h,
        "dom-db-pre",
        "domain.execute",
        json!({ "action": "db.query", "engine": "sqlite", "dbPath": sample_db.to_string_lossy(), "sql": "SELECT id, label FROM orders" }),
    );
    assert!(!pre_q.ok && pre_q.error.unwrap().code == ErrorCode::ScopeDenied);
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

    // SQL authorization is enforced on the real domain.execute path, even
    // after qualification. The caller cannot open another file or change
    // the connection policy.
    let refused = exec(
        &svc,
        &h,
        "dom-db-policy",
        "domain.execute",
        json!({
            "action":"db.query", "engine":"sqlite", "dbPath":sample_db,
            "sql":"PRAGMA query_only=OFF"
        }),
    );
    assert!(!refused.ok);
    let sibling = sample_db.with_file_name("never-created.db");
    let refused = exec(
        &svc,
        &h,
        "dom-db-attach",
        "domain.execute",
        json!({
            "action":"db.query", "engine":"sqlite", "dbPath":sample_db,
            "sql":format!("ATTACH DATABASE '{}' AS other", sibling.display())
        }),
    );
    assert!(!refused.ok);
    assert!(!sibling.exists());

    let write_no_appr = exec(
        &svc,
        &h,
        "dom-w-no-appr",
        "domain.execute",
        json!({
            "action": "worktree.write",
            "repoRoot": repo.to_string_lossy(),
            "path": "gated.txt",
            "content": "approved-once"
        }),
    );
    assert!(!write_no_appr.ok);
    assert_eq!(write_no_appr.error.unwrap().code, ErrorCode::HumanRequired);
    assert!(!repo.join("gated.txt").exists());

    let _appr_task = exec(
        &svc,
        &h,
        "dom-w-task",
        "task.create",
        json!({ "runId": run_id, "title": "Write gated file", "agentId": "Claude Code" }),
    );
    let appr_claim = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| s.mark_dispatch_active(&appr_claim.dispatch_id, now_ms()))
        .unwrap();

    let canonical_write_args = json!({
        "path": "gated.txt",
        "contentSha256": hex::encode(Sha256::digest(b"approved-once")),
        "humanConfirmed": false
    });
    let (appr_id, appr_hash, _) = svc
        .commit(|s| {
            s.create_approval(
                &OperationPlan {
                    run_id: appr_claim.run_id.clone(),
                    task_id: appr_claim.task_id.clone(),
                    dispatch_id: appr_claim.dispatch_id.clone(),
                    target_id: "gated.txt".into(),
                    command: "worktree.write".into(),
                    canonical_args: canonical_write_args,
                    person_only: false,
                    owner_label: "main".into(),
                    preview: json!({ "summary": "Write gated.txt" }),
                    expires_at_ms: Some(now_ms() + 60_000),
                },
                now_ms(),
            )
        })
        .unwrap();
    let dec = exec(
        &svc,
        &h,
        "dom-w-allow",
        "approval.decide",
        json!({
            "approvalId": appr_id,
            "expectedRevision": 1,
            "expectedOwnerLabel": "main",
            "previewHash": appr_hash,
            "decision": "allow"
        }),
    );
    assert!(dec.ok, "{dec:?}");
    let approved_params = json!({
        "action": "worktree.write",
        "repoRoot": repo.to_string_lossy(),
        "path": "gated.txt",
        "content": "approved-once",
        "approvalId": appr_id
    });
    let write_ok = exec(
        &svc,
        &h,
        "dom-w-exec",
        "domain.execute",
        approved_params.clone(),
    );
    assert!(write_ok.ok, "{write_ok:?}");
    assert_eq!(
        std::fs::read_to_string(repo.join("gated.txt")).unwrap(),
        "approved-once"
    );
    let write_replay = exec(&svc, &h, "dom-w-replay", "domain.execute", approved_params);
    assert!(!write_replay.ok);

    // 5. R3-15: Settings proxy error propagates without fallback; empty-arg retry preserves custom route!
    let proxy_err = svc.execute_with_settings_proxy(
        &h,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "pr-settings-err".into(),
            command: "usage.pricing_refresh".into(),
            params: json!({ "proxyMode": "settings" }),
        },
        Err("proxy_password_missing".into()),
    );
    assert!(!proxy_err.ok);
    assert_eq!(
        proxy_err.error.as_ref().unwrap().code,
        ErrorCode::RuntimeUnavailable
    );
    assert_eq!(
        proxy_err.error.as_ref().unwrap().details.as_ref().unwrap()["directFallbackUsed"],
        false
    );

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
    let retry_empty = exec(
        &svc,
        &h,
        "pr-retry-empty",
        "usage.pricing_refresh",
        json!({}),
    );
    assert!(
        !retry_empty.ok,
        "R3-15: empty-arg retry MUST reuse persisted custom proxy+endpoint, not reset to builtin!"
    );

    // 6. R3-06: Vault lock blocks mutating commands with zero side effects & plugin disable preserves data!
    svc.on_vault_locked(now_ms()).unwrap();
    let locked_resp = exec(
        &svc,
        &h,
        "locked-task",
        "task.create",
        json!({ "runId": run_id, "title": "Should not exist", "agentId": "Codex" }),
    );
    assert!(!locked_resp.ok);
    assert_eq!(locked_resp.error.unwrap().code, ErrorCode::VaultLocked);
    svc.on_vault_unlocked();

    let drain = svc.on_plugin_disable_or_upgrade("mail", now_ms()).unwrap();
    assert!(drain.data_preserved);
}

#[test]
fn plan_scope_can_only_shrink_at_approval() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "r6").unwrap();
    let h = human();
    let plan = exec(
        &svc,
        &h,
        "p",
        "run.plan",
        json!({
            "projectId":"fixture", "baseRef":"main", "objective":"Audit",
            "leadAgent":"Codex", "requestedScope":["worktree:read"]
        }),
    )
    .result
    .unwrap();
    for (id, scope) in [
        ("e", json!(["worktree:read", "worktree:exec"])),
        ("w", json!(["worktree:read", "worktree:write"])),
        ("redis", json!(["worktree:read", "redis.info_readonly"])),
        ("duplicate", json!(["worktree:read", "worktree:read"])),
        ("malformed", json!(true)),
    ] {
        assert!(
            !exec(
                &svc,
                &h,
                id,
                "run.approve",
                json!({"runId":plan["runId"],"approvedScope":scope})
            )
            .ok
        );
    }
    assert!(svc.commit(|s| s.claim_next(now_ms())).unwrap().is_none());
    assert!(
        exec(
            &svc,
            &h,
            "ok",
            "run.approve",
            json!({"runId":plan["runId"],"approvedScope":["worktree:read"]})
        )
        .ok
    );
    let snap = svc.subscribe("main").unwrap();
    assert_eq!(
        snap.tasks
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["requestedScope"] == json!(["worktree:read"]))
            .count(),
        3
    );
}

#[test]
fn session_reads_require_the_desktop_and_matching_live_handles() {
    let svc = OrchestrationService::open_in_memory("live-reads").unwrap();
    let h = human();
    for action in [
        "db.list_tables",
        "redis.info_readonly",
        "sftp.read",
        "lsp.symbols",
        "storage.list_objects",
    ] {
        let mut params = json!({"action":action,"engine":"postgres","targetSessionId":"pending"});
        assert_eq!(
            exec(&svc, &h, "unconfirmed", "domain.execute", params.clone())
                .error
                .unwrap()
                .code,
            ErrorCode::ScopeDenied
        );
        params["humanConfirmed"] = json!(true);
        assert_eq!(
            exec(&svc, &h, "unbound", "domain.execute", params.clone())
                .error
                .unwrap()
                .code,
            ErrorCode::ToolUnavailable
        );
        params["boundSessionId"] = json!("pending");
        assert_eq!(
            exec(&svc, &h, "forged", "domain.execute", params)
                .error
                .unwrap()
                .code,
            ErrorCode::ScopeDenied
        );
    }
}

#[test]
fn scheduled_work_and_pr_watches_are_bound_to_their_owner_and_target() {
    let svc = OrchestrationService::open_in_memory("schedule").unwrap();
    let h = human();
    let schedule = json!({"id":"nightly","projectId":"demo","kind":"cron","timezone":"UTC",
        "owner":"untrusted","schedule":"30 1 * * *","templateObjective":"Audit",
        "leadAgent":"Claude Code","baseRef":"main"});
    assert!(exec(&svc, &h, "reg", "trigger.register", schedule.clone()).ok);
    let mut different = schedule;
    different["projectId"] = json!("elsewhere");
    assert!(!exec(&svc, &h, "other", "trigger.register", different).ok);
    let disable = json!({"id":"nightly","enabled":false});
    assert!(exec(&svc, &h, "disable", "trigger.register", disable).ok);
    svc.with_store(|s| {
        let data: (String, bool) = s
            .conn
            .query_row(
                "SELECT owner,enabled FROM automation_triggers WHERE id='nightly'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|e| e.to_string())?;
        assert_eq!(data, (h.subject.clone(), false));
        Ok(())
    })
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap();
    init_git_repo(&repo);
    assert!(
        Command::new("git")
            .current_dir(&repo)
            .args(["remote", "add", "origin", "https://github.com/org/repo.git"])
            .status()
            .unwrap()
            .success()
    );
    let head =
        super::worktree_mgr::WorktreeManager::run_safe_git(&repo, &["rev-parse", "HEAD"]).unwrap();
    let plan = exec(
        &svc,
        &h,
        "plan",
        "run.plan",
        json!({
            "projectId":repo.to_string_lossy(),"objective":"Watch","baseRef":"main","leadAgent":"Codex"
        }),
    )
    .result
    .unwrap();
    let mut watch = json!({"prKey":"org/repo#1","repoId":"org/repo","prNumber":1,
        "runId":plan["runId"],"taskId":plan["taskId"],"headOid":"abc","host":"https://example.invalid"});
    assert!(!exec(&svc, &h, "foreign", "pr.watch", watch.clone()).ok);
    watch["host"] = json!("github.com");
    assert!(!exec(&svc, &h, "unknown-head", "pr.watch", watch.clone()).ok);
    watch["headOid"] = json!(head);
    let mut wrong_repo = watch.clone();
    wrong_repo["repoId"] = json!("org/other");
    wrong_repo["prKey"] = json!("org/other#1");
    assert!(!exec(&svc, &h, "wrong-repo", "pr.watch", wrong_repo).ok);
    assert!(exec(&svc, &h, "open", "pr.watch", watch.clone()).ok);
    for mode in ["pause", "resume"] {
        watch["mode"] = json!(mode);
        assert_eq!(
            exec(&svc, &h, mode, "pr.watch", watch.clone())
                .result
                .unwrap()["watching"],
            mode == "resume"
        );
    }
    watch["runId"] = json!("other");
    assert!(!exec(&svc, &h, "cross", "pr.watch", watch).ok);
}

#[path = "lifecycle_tests.rs"]
mod lifecycle_tests;
