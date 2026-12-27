//! Round 4 P1 usage/budget & multi-model race regression tests (R4-09 & R4-10):
//! - R4-09: Real actor `UsageObserved` + real JSONL `scan_authorized_directory` in BOTH arrival orders
//!   (provisional->confirmed and confirmed->provisional), multi-turn reservation links, mixed untagged
//!   usage, restart reopen, late correction converging every budget scope to exact ledger total,
//!   and unknown/unpriced model staying `unknown` (never settled as 0).
//! - R4-10: Unknown model rejected before Git mutations, same-provider different-model race &
//!   3-model race passing explicit provider/model to adapters, and mid-way 2nd-contestant failure
//!   rolling back ONLY newly created Git worktree/branch while preserving pre-existing repo state.

use super::contract::{
    CreateRunParams, CreateTaskParams, ErrorCode, OrchestrationError, WorkerDoneParams,
    WorkerOutcome,
};
use super::races::{create_multi_model_race_in_store, create_multi_model_race_in_store_with_hook};
use super::service::OrchestrationService;
use super::store::now_ms;
use super::supervisor::{OrchestrationSupervisor, SupervisorConfig};
use super::usage_ledger::CanonicalUsageInput;
use super::usage_scanner::scan_authorized_directory;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

fn run_git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn init_repo(repo: &Path) {
    std::fs::create_dir_all(repo).unwrap();
    run_git(repo, &["init", "-q", "-b", "main"]);
    run_git(repo, &["config", "user.name", "QA"]);
    run_git(repo, &["config", "user.email", "qa@example.invalid"]);
    std::fs::write(repo.join("app.txt"), "baseline\n").unwrap();
    run_git(repo, &["add", "."]);
    run_git(repo, &["commit", "-qm", "initial"]);
}

fn write_exec_script(path: &Path, body: &str) -> PathBuf {
    std::fs::write(path, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path.to_path_buf()
}

/// R4-09: Bidirectional out-of-order reconciliation (provisional->confirmed AND confirmed->provisional)
/// using REAL actor events + REAL scanner, multi-turn reservation links + mixed untagged usage,
/// restart + late correction, exact budget-scope == ledger parity, and unknown cost NEVER zeroed!
#[tokio::test]
async fn r4_09_bidirectional_actor_and_scanner_reconcile_multiturn_late_correction_and_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    init_repo(&repo);
    let profile = dir.path().join("profile");
    let wt_base = dir.path().join("wt");
    let log_dir = dir.path().join("logs");
    std::fs::create_dir_all(&log_dir).unwrap();
    let cancel = AtomicBool::new(false);

    // Fake Claude & Codex scripts emitting real usage frames!
    let fake_claude = write_exec_script(
        &dir.path().join("r409-claude.py"),
        r#"#!/usr/bin/env python3
import json, sys
for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    msg = json.loads(line)
    if msg.get("type") != "user":
        continue
    print(json.dumps({"type": "system", "subtype": "init", "session_id": "sess-cc-r409"}), flush=True)
    print(json.dumps({"type": "result", "subtype": "success", "session_id": "sess-cc-r409", "is_error": False,
                      "usage": {"input_tokens": 1000, "output_tokens": 500}}), flush=True)
    break
"#,
    );
    let fake_codex = write_exec_script(
        &dir.path().join("r409-codex.py"),
        r#"#!/usr/bin/env python3
import json, sys
for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    msg = json.loads(line)
    m = msg.get("method")
    rid = msg.get("id")
    if m == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"userAgent": "codex-r409"}}), flush=True)
    elif m == "thread/start":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"thread": {"id": "sess-cx-r409"}}}), flush=True)
    elif m == "turn/start":
        print(json.dumps({"jsonrpc": "2.0", "id": rid, "result": {"turn": {"id": "turn-cx-native-1"}}}), flush=True)
        print(json.dumps({"jsonrpc": "2.0", "method": "thread/tokenUsage/updated",
                          "params": {"threadId":"sess-cx-r409","turnId":"turn-cx-native-1","model":"gpt-5-codex","usage": {"inputTokens": 2000, "cachedInputTokens": 0, "outputTokens": 400}}}), flush=True)
        print(json.dumps({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId":"sess-cx-r409","turn": {"id": "turn-cx-native-1", "status": "completed"}}}), flush=True)
        break
"#,
    );

    let run_id: String;
    let disp_cc: String;
    let disp_cx: String;
    {
        let svc = Arc::new(OrchestrationService::open_persistent(&profile, "gen-r4-09").unwrap());
        svc.commit(|s| {
            s.save_pricing_table(
                super::pricing_table::TEST_REFERENCE_VERSION,
                &super::pricing_table::test_reference_rates(),
                now_ms(),
            )
        })
        .unwrap();
        let sup = OrchestrationSupervisor::fixture(
            svc.clone(),
            SupervisorConfig {
                claude_binary: fake_claude.to_string_lossy().into_owned(),
                cli_binary: None,
                worktree_base_dir: wt_base.clone(),
                default_repo_root: Some(repo.clone()),
                proxy_url: None,
            },
        )
        .with_provider_binaries(Some(fake_codex.to_string_lossy().into_owned()), None);

        // Pre-scan Codex JSONL BEFORE Codex actor emits provisional usage (Confirmed -> Provisional order!)
        let codex_dir = log_dir.join("codex");
        std::fs::create_dir_all(&codex_dir).unwrap();
        std::fs::write(
            codex_dir.join("codex-sess.jsonl"),
            json!({
                "session_id": "sess-cx-r409",
                "turn_id": "turn-cx-native-1",
                "response_id": "turn-cx-native-1",
                "model": "gpt-5-codex",
                "timestamp_ms": now_ms(),
                "usage": { "input_tokens": 2000, "cached_input_tokens": 0, "output_tokens": 400 }
            })
            .to_string()
                + "\n",
        )
        .unwrap();
        let scan_cx = svc
            .commit(|s| {
                scan_authorized_directory(s, &codex_dir, "team-a", "codex", &cancel, now_ms())
            })
            .unwrap();
        assert_eq!(scan_cx.records_upserted, 1);

        let (rid, t_cc, t_cx, t_unpriced) = svc
            .commit(|s| {
                let (rid, _) = s.create_run(
                    "human",
                    &CreateRunParams {
                        project_id: repo.to_string_lossy().into_owned(),
                        base_ref: "main".into(),
                        objective: "R4-09 usage + budget".into(),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    now_ms(),
                )?;
                s.set_budget_policy(&format!("run:{rid}"), 100_000_000_000, None, now_ms())?;
                s.set_budget_policy("account:team-a", 100_000_000_000, None, now_ms())?;
                let (t1, _, _) = s.create_task(
                    &CreateTaskParams {
                        run_id: rid.clone(),
                        title: "Claude metered".into(),
                        agent_id: "Claude Code".into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        spec: json!({
                            "modelId": "claude-sonnet-4-5",
                            "accountScope": "team-a",
                            "estimatedTurnNano": "500000000"
                        }),
                        requested_scope: vec!["worktree:read".into()],
                        branch: Some("task/u-cc".into()),
                    },
                    now_ms(),
                )?;
                let (t2, _, _) = s.create_task(
                    &CreateTaskParams {
                        run_id: rid.clone(),
                        title: "Codex metered".into(),
                        agent_id: "Codex".into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        spec: json!({
                            "modelId": "gpt-5-codex",
                            "accountScope": "team-a",
                            "estimatedTurnNano": "500000000"
                        }),
                        requested_scope: vec!["worktree:read".into()],
                        branch: Some("task/u-cx".into()),
                    },
                    now_ms(),
                )?;
                let (t3, _, _) = s.create_task(
                    &CreateTaskParams {
                        run_id: rid.clone(),
                        title: "Unpriced model".into(),
                        agent_id: "Claude Code".into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        spec: json!({
                            "modelId": "claude-unpriced-mystery-99",
                            "accountScope": "team-a",
                            "estimatedTurnNano": "200000000"
                        }),
                        requested_scope: vec!["worktree:read".into()],
                        branch: Some("task/u-unk".into()),
                    },
                    now_ms(),
                )?;
                Ok((rid, t1, t2, t3))
            })
            .unwrap();
        run_id = rid;

        // 1. Run Claude actor (Provisional FIRST -> then Claude JSONL scan!)
        let c1 = sup.tick_claim_and_launch().await.unwrap().unwrap();
        assert_eq!(c1.task_id, t_cc);
        disp_cc = c1.dispatch_id.clone();
        let _ = sup.finish_or_idle_dispatch(&c1.dispatch_id).await.unwrap();

        // Scan Claude JSONL AFTER provisional realtime event!
        let claude_dir = log_dir.join("claude");
        std::fs::create_dir_all(&claude_dir).unwrap();
        std::fs::write(
            claude_dir.join("cc-sess.jsonl"),
            json!({
                "sessionId": "sess-cc-r409",
                "requestId": "turn-1-1",
                "timestampMs": now_ms(),
                "message": {
                    "id": "msg-cc-1",
                    "model": "claude-sonnet-4-5",
                    "usage": { "input_tokens": 1000, "output_tokens": 500 }
                }
            })
            .to_string()
                + "\n",
        )
        .unwrap();
        let scan_cc = svc
            .commit(|s| {
                scan_authorized_directory(s, &claude_dir, "team-a", "claude", &cancel, now_ms())
            })
            .unwrap();
        assert_eq!(scan_cc.records_upserted, 1);

        // Add a second turn reservation (`resume-2`) + mixed untagged usage on disp_cc, then settle!
        svc.commit(|s| {
            s.reserve_budget_turn(
                &format!("run:{run_id}"),
                &disp_cc,
                "resume-2",
                Some(500_000_000),
                true,
                now_ms(),
            )?;
            s.reserve_budget_turn(
                "account:team-a",
                &disp_cc,
                "resume-2",
                Some(500_000_000),
                true,
                now_ms(),
            )?;
            s.upsert_canonical_usage(
                &CanonicalUsageInput {
                    record_key: "claude-code:team-a:sess-cc-r409:untagged-turn2".into(),
                    source_kind: "claude_jsonl".into(),
                    provider_instance: "claude-code".into(),
                    account_scope: "team-a".into(),
                    model: "claude-sonnet-4-5".into(),
                    session_id: "sess-cc-r409".into(),
                    turn_id: None,
                    request_id: None,
                    dispatch_id: Some(disp_cc.clone()),
                    category: "primary".into(),
                    non_cached_input: 500,
                    cache_read: 0,
                    cache_write_5m: 0,
                    cache_write_1h: 0,
                    output: 250,
                    reasoning: 0,
                    usage_quality: "confirmed".into(),
                    reported_cost_nano: Some(7_000_000),
                    observed_at_ms: now_ms(),
                    correction_reason: None,
                },
                now_ms(),
            )?;
            s.worker_done(
                &WorkerDoneParams {
                    task_id: t_cc.clone(),
                    dispatch_id: disp_cc.clone(),
                    revision: "2".into(),
                    outcome: WorkerOutcome::Succeeded,
                    evidence_refs: vec![],
                },
                now_ms(),
            )?;
            Ok(())
        })
        .unwrap();
        let _ = sup.stop_and_settle(&disp_cc).await.unwrap();

        // 2. Run Codex actor (Confirmed ALREADY scanned -> Provisional arrives second!)
        let c2 = sup.tick_claim_and_launch().await.unwrap().unwrap();
        assert_eq!(c2.task_id, t_cx);
        disp_cx = c2.dispatch_id.clone();
        let _ = sup.finish_or_idle_dispatch(&c2.dispatch_id).await.unwrap();
        svc.commit(|s| {
            s.worker_done(
                &WorkerDoneParams {
                    task_id: t_cx.clone(),
                    dispatch_id: disp_cx.clone(),
                    revision: "2".into(),
                    outcome: WorkerOutcome::Succeeded,
                    evidence_refs: vec![],
                },
                now_ms(),
            )
            .map(|_| ())
        })
        .unwrap();
        let _ = sup.stop_and_settle(&disp_cx).await.unwrap();

        // Verify ZERO duplicates across BOTH arrival orders: 2 rows for disp_cc (turn1 + untagged) + 1 row for disp_cx = 3!
        let (cc_rows, cx_rows): (i64, i64) = svc
            .with_store(|s| {
                let a: i64 = s
                    .conn
                    .query_row(
                        "SELECT COUNT(*) FROM usage_records WHERE session_id = 'sess-cc-r409'",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap();
                let b: i64 = s
                    .conn
                    .query_row(
                        "SELECT COUNT(*) FROM usage_records WHERE session_id = 'sess-cx-r409'",
                        [],
                        |r| r.get(0),
                    )
                    .unwrap();
                Ok((a, b))
            })
            .unwrap();
        assert_eq!(
            cc_rows, 2,
            "R4-09: Provisional->Confirmed must reconcile to 1 row (+1 untagged)!"
        );
        assert_eq!(
            cx_rows, 1,
            "R4-09: Confirmed->Provisional must reconcile to 1 row!"
        );

        // 3. Unpriced model usage MUST stay `unknown` (NEVER settled as 0)!
        let c3 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
        assert_eq!(c3.task_id, t_unpriced);
        svc.commit(|s| {
            s.upsert_canonical_usage(
                &CanonicalUsageInput {
                    record_key: "claude-code:team-a:sess-unk:req-u1".into(),
                    source_kind: "claude_jsonl".into(),
                    provider_instance: "claude-code".into(),
                    account_scope: "team-a".into(),
                    model: "claude-unpriced-mystery-99".into(),
                    session_id: "sess-unk".into(),
                    turn_id: Some("turn-1".into()),
                    request_id: Some("req-u1".into()),
                    dispatch_id: Some(c3.dispatch_id.clone()),
                    category: "primary".into(),
                    non_cached_input: 5000,
                    cache_read: 0,
                    cache_write_5m: 0,
                    cache_write_1h: 0,
                    output: 2000,
                    reasoning: 0,
                    usage_quality: "confirmed".into(),
                    reported_cost_nano: None,
                    observed_at_ms: now_ms(),
                    correction_reason: None,
                },
                now_ms(),
            )?;
            s.settle_dispatch_budgets(&c3.dispatch_id, "settled", now_ms())
        })
        .unwrap();
        let (unk_state, unk_settled): (String, Option<String>) = svc
            .with_store(|s| {
                s.conn
                    .query_row(
                        "SELECT state, settled_nano FROM budget_reservations WHERE dispatch_id = ?1 AND scope_key = ?2",
                        rusqlite::params![c3.dispatch_id, format!("run:{run_id}")],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(unk_state, "unknown");
        assert!(unk_settled.is_none());
    }

    // 4. Restart reopen + late reported cost correction -> BOTH budget scopes MUST converge to exact ledger total!
    let svc2 = OrchestrationService::open_persistent(&profile, "gen-r4-09-restart").unwrap();
    svc2.commit(|s| {
        s.upsert_canonical_usage(
            &CanonicalUsageInput {
                record_key: "claude:team-a:sess-cc-r409:msg-cc-1:turn-1-1".into(),
                source_kind: "claude_jsonl".into(),
                provider_instance: "claude-code".into(),
                account_scope: "team-a".into(),
                model: "claude-sonnet-4-5".into(),
                session_id: "sess-cc-r409".into(),
                turn_id: Some("turn-1-1".into()),
                request_id: Some("turn-1-1".into()),
                dispatch_id: Some(disp_cc.clone()),
                category: "primary".into(),
                non_cached_input: 1000,
                cache_read: 0,
                cache_write_5m: 0,
                cache_write_1h: 0,
                output: 500,
                reasoning: 0,
                usage_quality: "confirmed".into(),
                reported_cost_nano: Some(12_345_678),
                observed_at_ms: now_ms(),
                correction_reason: Some("provider_invoice_correction".into()),
            },
            now_ms(),
        )
    })
    .unwrap();

    let (link_cnt, ledger_total, run_settled, acct_settled): (i64, u128, u128, u128) = svc2
        .with_store(|s| {
            let links: i64 = s
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM reservation_turn_links WHERE dispatch_id IN (?1, ?2)",
                    rusqlite::params![disp_cc, disp_cx],
                    |r| r.get(0),
                )
                .unwrap();
            let mut stmt = s
                .conn
                .prepare(
                    "SELECT COALESCE(reported_cost_nano, estimated_cost_nano)
                     FROM usage_records
                     WHERE dispatch_id IN (?1, ?2)
                       AND (reported_cost_nano IS NOT NULL OR price_quality != 'missing_price')",
                )
                .unwrap();
            let ledger: u128 = stmt
                .query_map(rusqlite::params![disp_cc, disp_cx], |r| {
                    r.get::<_, String>(0)
                })
                .unwrap()
                .filter_map(Result::ok)
                .map(|v| v.parse::<u128>().unwrap_or(0))
                .sum();
            let run_st = s.query_budget_status(&format!("run:{run_id}")).unwrap();
            let acct_st = s.query_budget_status("account:team-a").unwrap();
            Ok((
                links,
                ledger,
                run_st.settled_nano.parse::<u128>().unwrap(),
                acct_st.settled_nano.parse::<u128>().unwrap(),
            ))
        })
        .unwrap();
    assert_eq!(
        link_cnt, 2,
        "R4-09: Both Claude & Codex dispatches MUST persist reservation_turn_links!"
    );
    assert!(
        ledger_total > 19_345_678,
        "R4-09: Ledger total MUST include BOTH Claude (19345678) and Codex confirmed usage! got {ledger_total}"
    );
    assert_eq!(
        run_settled, ledger_total,
        "R4-09: Run scope settled total MUST equal ledger!"
    );
    assert_eq!(
        acct_settled, ledger_total,
        "R4-09: Account scope settled total MUST equal ledger!"
    );
}

/// R4-10: Reject unknown models before Git mutations; verify same-provider different-model race
/// and 3-model race passing explicit models; verify mid-way 2nd-contestant failure rolls back
/// ONLY newly created Git worktrees/branches while preserving pre-existing artifacts!
#[tokio::test]
async fn r4_10_race_explicit_models_three_models_and_midway_git_rollback() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    init_repo(&repo);
    let wt_base = dir.path().join("wt");
    let existing_wt = dir.path().join("existing-wt");
    run_git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "existing/keep-me",
            existing_wt.to_str().unwrap(),
            "main",
        ],
    );

    let svc = Arc::new(OrchestrationService::open_persistent(dir.path(), "gen-r4-10").unwrap());
    let (run_id, _) = svc
        .commit(|s| {
            s.create_run(
                "human",
                &CreateRunParams {
                    project_id: repo.to_string_lossy().into_owned(),
                    base_ref: "main".into(),
                    objective: "Race rollback & explicit models".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                now_ms(),
            )
        })
        .unwrap();

    // 1. Unknown model rejected BEFORE creating any Git branch or worktree!
    let bad = svc.commit(|s| {
        create_multi_model_race_in_store(
            s,
            &wt_base,
            &repo,
            &run_id,
            "main",
            "Solve X",
            &[
                "claude-sonnet-4-5".to_string(),
                "nonexistent-model-xyz".to_string(),
            ],
            1_000_000_000,
            now_ms(),
        )
    });
    assert!(bad.is_err());
    assert!(
        run_git(&repo, &["branch", "--list", "race/*"])
            .trim()
            .is_empty()
    );

    // 2. Mid-way failure on contestant #2 rolls back contestant #1's newly created Git worktree/branch
    //    AND leaves pre-existing branch & worktree 100% untouched!
    let partial = svc.commit(|s| {
        create_multi_model_race_in_store_with_hook(
            s,
            &wt_base,
            &repo,
            &run_id,
            "main",
            "Midway failure",
            &[
                "claude-sonnet-4-5".to_string(),
                "claude-opus-4-1".to_string(),
            ],
            1_000_000_000,
            now_ms(),
            &|idx| {
                if idx == 1 {
                    Err(OrchestrationError::new(
                        ErrorCode::RuntimeUnavailable,
                        false,
                        "orch.error.injectedSecondContestantFailure",
                    ))
                } else {
                    Ok(())
                }
            },
        )
    });
    assert!(partial.is_err());
    assert!(
        run_git(&repo, &["branch", "--list", "race/*"])
            .trim()
            .is_empty(),
        "R4-10: Mid-way failure MUST roll back 1st contestant's race branch!"
    );
    let wt_entries = std::fs::read_dir(&wt_base)
        .map(|it| it.flatten().count())
        .unwrap_or(0);
    assert_eq!(
        wt_entries, 0,
        "R4-10: Mid-way failure MUST clean up 1st contestant's worktree!"
    );
    assert!(existing_wt.exists());
    assert!(run_git(&repo, &["branch", "--list", "existing/keep-me"]).contains("existing/keep-me"));

    let dirty = svc.commit(|s| {
        create_multi_model_race_in_store_with_hook(
            s,
            &wt_base,
            &repo,
            &run_id,
            "main",
            "Dirty rollback",
            &["claude-sonnet-4-5".into(), "claude-opus-4-1".into()],
            1_000_000_000,
            now_ms(),
            &|idx| {
                if idx == 1 {
                    let path = std::fs::read_dir(&wt_base)
                        .unwrap()
                        .next()
                        .unwrap()
                        .unwrap()
                        .path();
                    std::fs::write(path.join("precious.txt"), "keep").unwrap();
                    return Err(OrchestrationError::new(
                        ErrorCode::RuntimeUnavailable,
                        false,
                        "orch.error.injectedSecondContestantFailure",
                    ));
                }
                Ok(())
            },
        )
    });
    assert!(dirty.is_err());
    let retained = std::fs::read_dir(&wt_base)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(
        std::fs::read_to_string(retained.join("precious.txt")).unwrap(),
        "keep"
    );
    assert!(
        run_git(&repo, &["worktree", "list", "--porcelain"])
            .contains("locked Taomni race rollback")
    );
    assert!(run_git(&repo, &["branch", "--list", "race/*"]).contains("race/"));

    // 3. Same-provider different-model race + 3-model race pass explicit models to adapters!
    let argv_log = dir.path().join("race-models.log");
    let fake_cli = write_exec_script(
        &dir.path().join("r410-adapter.py"),
        &format!(
            r#"#!/usr/bin/env python3
import json, sys
with open({log:?}, "a") as lf:
    lf.write("ARGV:" + " ".join(sys.argv[1:]) + "\n")
for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    msg = json.loads(line)
    if msg.get("jsonrpc") == "2.0" and "method" in msg:
        m = msg["method"]
        rid = msg.get("id")
        if m == "initialize":
            print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"protocolVersion": 1, "userAgent": "r410"}}}}), flush=True)
        elif m == "thread/start":
            with open({log:?}, "a") as lf:
                lf.write("CODEX_MODEL:" + str(msg.get("params", {{}}).get("model")) + "\n")
            print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"thread": {{"id": "thr-r410"}}}}}}), flush=True)
        elif m == "turn/start":
            print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"turn": {{"id": "turn-1"}}}}}}), flush=True)
            print(json.dumps({{"jsonrpc": "2.0", "method": "turn/completed", "params": {{"threadId":"thr-r410","turn": {{"id": "turn-1", "status": "completed"}}}}}}), flush=True)
            break
        elif m == "session/new":
            print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"sessionId": "acp-r410"}}}}), flush=True)
        elif m == "session/prompt":
            print(json.dumps({{"jsonrpc": "2.0", "id": rid, "result": {{"stopReason": "end_turn"}}}}), flush=True)
            break
        continue
    if msg.get("type") == "user":
        print(json.dumps({{"type": "system", "subtype": "init", "session_id": "cc-r410"}}), flush=True)
        print(json.dumps({{"type": "result", "subtype": "success", "session_id": "cc-r410", "is_error": False}}), flush=True)
        break
"#,
            log = argv_log.to_string_lossy().into_owned()
        ),
    );
    let sup = OrchestrationSupervisor::fixture(
        svc.clone(),
        SupervisorConfig {
            claude_binary: fake_cli.to_string_lossy().into_owned(),
            cli_binary: None,
            worktree_base_dir: wt_base.clone(),
            default_repo_root: Some(repo.clone()),
            proxy_url: None,
        },
    )
    .with_provider_binaries(
        Some(fake_cli.to_string_lossy().into_owned()),
        Some(fake_cli.to_string_lossy().into_owned()),
    );

    let same_prov = svc
        .commit(|s| {
            create_multi_model_race_in_store(
                s,
                &wt_base,
                &repo,
                &run_id,
                "main",
                "Same provider race",
                &[
                    "claude-sonnet-4-5".to_string(),
                    "claude-opus-4-1".to_string(),
                ],
                1_000_000_000,
                now_ms(),
            )
        })
        .unwrap();
    assert_eq!(same_prov.contestants.len(), 2);
    assert_eq!(same_prov.contestants[0].provider_instance, "claude-code");
    assert_eq!(same_prov.contestants[1].provider_instance, "claude-code");
    assert_ne!(
        same_prov.contestants[0].budget_scope_key,
        same_prov.contestants[1].budget_scope_key
    );

    let three_way = svc
        .commit(|s| {
            create_multi_model_race_in_store(
                s,
                &wt_base,
                &repo,
                &run_id,
                "main",
                "Three model race",
                &[
                    "claude-code:claude-haiku-4-5".to_string(),
                    "codex:gpt-5-codex".to_string(),
                    "acp:gemini-2.5-pro".to_string(),
                ],
                1_000_000_000,
                now_ms(),
            )
        })
        .unwrap();
    assert_eq!(three_way.contestants.len(), 3);
    let _ = svc.commit(|s| Ok(s.set_max_concurrent_slots(8)));

    // Launch all 5 race tasks and verify every explicit model reached its adapter!
    for _ in 0..5 {
        let claim = sup.tick_claim_and_launch().await.unwrap().unwrap();
        let _ = sup.finish_or_idle_dispatch(&claim.dispatch_id).await;
    }
    let log_text = std::fs::read_to_string(&argv_log).unwrap();
    assert!(log_text.contains("--model claude-sonnet-4-5"), "{log_text}");
    assert!(log_text.contains("--model claude-opus-4-1"), "{log_text}");
    assert!(log_text.contains("--model claude-haiku-4-5"), "{log_text}");
    assert!(log_text.contains("CODEX_MODEL:gpt-5-codex"), "{log_text}");
    assert!(log_text.contains("--model gemini-2.5-pro"), "{log_text}");
}
