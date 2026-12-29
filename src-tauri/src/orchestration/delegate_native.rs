//! Hosted only. Exercise the packaged CLI boundary over a real private UDS.
use crate::orchestration::{
    contract::{
        AuthenticatedPrincipal, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest, PrincipalRole,
    },
    listener::Listener,
    service::OrchestrationService,
    store::now_ms,
    supervisor_lease::PublishedLease,
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    sync::Arc,
};

#[test]
#[ignore = "hosted Linux CLI + native listener"]
fn orchestration_native_delegate_stdio_rotation_replay_and_cancel() {
    exercise(false);
}

#[test]
#[ignore = "hosted Linux paired CLI and local coordinator"]
fn orchestration_native_delegate_status_rechecks_the_child_key_and_original_pair() {
    exercise(true);
}

fn exercise(with_status: bool) {
    let dir = tempfile::tempdir().unwrap();
    let svc =
        Arc::new(OrchestrationService::open_persistent(dir.path(), "delegate-native").unwrap());
    let listener = Listener::start(&svc).unwrap();
    let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let submit = |command: &str, params: Value| {
        let response = svc.execute(
            &human,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: uuid::Uuid::new_v4().to_string(),
                command: command.to_owned(),
                params,
            },
        );
        assert!(response.ok, "{command}: {:?}", response.error);
        response.result.unwrap()
    };
    let (run, root) = if with_status {
        let scope = json!(["worktree:read", "delegate.task", "delegate.status"]);
        let p = submit(
            "run.plan",
            json!({"projectId":"repo","baseRef":"main","objective":"delegate","leadAgent":"Claude Code",
            "requestedScope":scope,"delegateBudget":{"limitNano":"200","turnNano":"80","childStatus":true}}),
        );
        let run = p["runId"].as_str().unwrap().to_owned();
        let task = p["taskId"].as_str().unwrap().to_owned();
        let snapshot = svc.subscribe("main").unwrap();
        let review = &snapshot.tasks[0]["delegatePlan"]["review"];
        assert_eq!(snapshot.tasks[0]["id"], task);
        submit(
            "run.approve",
            json!({"runId":run,"decision":"approve","expectedBaseRef":"main","expectedProjectId":"repo",
            "approvedScope":scope,"delegateReview":review}),
        );
        (run, task)
    } else {
        let run=submit("run.create",json!({"projectId":"repo","baseRef":"main","objective":"delegate","leadAgent":"Claude Code"}))["runId"].as_str().unwrap().to_owned();
        let scope = format!("run:{run}");
        svc.commit(|s| s.set_budget_policy(&scope, 200, None, now_ms()).map(|_| ()))
            .unwrap();
        let root=submit("task.create",json!({"runId":run,"title":"coordinator","agentId":"Claude Code",
        "spec":{"role":"coordinator","estimatedTurnNano":"80","strictBudget":true,"turnMode":"reserve"},
        "requestedScope":["delegate.task","worktree:read"]}))["taskId"].as_str().unwrap().to_owned();
        (run, root)
    };
    let scope = format!("run:{run}");
    let claim = svc
        .commit(|s| {
            if with_status {
                Ok(crate::orchestration::billing_admission::claim(s, true, now_ms())?.map(|v| v.0))
            } else {
                s.claim_next(now_ms())
            }
        })
        .unwrap()
        .unwrap();
    let dispatch = &claim.dispatch_id;
    svc.commit(|s| s.mark_dispatch_active(dispatch, now_ms()))
        .unwrap();
    let issue = || {
        let lease = svc
            .leases
            .issue(
                format!("coordinator:{root}"),
                PrincipalRole::Coordinator,
                svc.generation(),
                svc.instance_id(),
                Some(run.clone()),
                Some(dispatch.clone()),
                claim.epoch as u64,
                "cli",
                now_ms(),
            )
            .unwrap();
        let delegate = svc.leases.issue_delegate(&lease, now_ms()).unwrap();
        PublishedLease::publish_pair(dir.path(), dispatch, &lease.token, Some(&delegate.token))
            .unwrap()
            .with_extension("delegate.lease")
    };
    let mut command = Command::new(std::env::var_os("TAOMNI_QA_CLI").expect("built CLI"));
    command.env_clear();
    if with_status {
        command.env("TAOMNI_DELEGATE_STATUS", "1");
    }
    let mut cli = command
        .env("TAOMNI_RUN_ID", &run)
        .env("TAOMNI_TASK_ID", &root)
        .env("TAOMNI_DISPATCH_ID", dispatch)
        .env("TAOMNI_AGENT_ID", "Claude Code")
        .env("TAOMNI_PROFILE_DIR", dir.path())
        .env("TAOMNI_LEASE_FILE", issue())
        .args(["orchestration", "delegate-mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = cli.stdin.take().unwrap();
    let mut output = BufReader::new(cli.stdout.take().unwrap());
    {
        let mut rpc = |frame: Value| {
            writeln!(stdin, "{frame}").unwrap();
            stdin.flush().unwrap();
            if frame.get("id").is_none() {
                return Value::Null;
            }
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            assert!(!line.contains("lease-") && !line.contains("leaseToken"));
            let reply: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(frame["id"], reply["id"]);
            reply
        };
        assert_eq!(
            rpc(
                json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}})
            )["result"]["protocolVersion"],
            "2025-06-18"
        );
        rpc(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        let call = |id: u64, key: &str, title: &str| {
            json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"delegate_task",
            "arguments":{"idempotencyKey":key,"title":title}}})
        };
        let first = rpc(call(2, "step-1", "inspect"))["result"].clone();
        assert_eq!(first["isError"], false);
        assert_eq!(rpc(call(3, "step-1", "inspect"))["result"], first);
        assert_eq!(rpc(call(4, "step-1", "changed"))["result"]["isError"], true);
        assert_eq!(
            rpc(call(5, "step-2", "over budget"))["result"]["isError"],
            true
        );
        svc.with_store(|s| {
            assert_eq!(s.query_budget_status(&scope).unwrap().reserved_nano, "160");
            Ok(())
        })
        .unwrap();
        let body: Value =
            serde_json::from_str(first["content"][0]["text"].as_str().unwrap()).unwrap();
        let child = body["taskId"].as_str().unwrap();
        let status = |id, key: &str| {
            json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{
                "name":"delegate_status","arguments":{"taskId":child,"idempotencyKey":key}}})
        };
        let tools = rpc(json!({"jsonrpc":"2.0","id":6,"method":"tools/list"}));
        if with_status {
            assert_eq!(tools["result"]["tools"][1]["name"], "delegate_status");
            let reply = rpc(status(7, "step-1"));
            let result = &reply["result"];
            assert_eq!(result["isError"], false);
            let expected = json!({"taskId":child,"state":"queued","attempt":0,"outcome":"pending"});
            assert_eq!(result["structuredContent"], expected);
            assert_eq!(result["content"][0]["text"], expected.to_string());
            assert!(!reply.to_string().contains("inspect"));
            assert_eq!(rpc(status(8, "other-key"))["result"]["isError"], true);
            assert_eq!(
                rpc(status(9, "step-1"))["result"]["structuredContent"],
                expected
            );
            assert_eq!(rpc(status(7, "step-1"))["error"]["code"], -32600);
            svc.with_store(|s| {
                assert_eq!(s.query_budget_status(&scope).unwrap().reserved_nano, "160");
                let children: i64 = s
                    .conn
                    .query_row(
                        "SELECT COUNT(*) FROM tasks WHERE parent_task_id=?1",
                        [&root],
                        |row| row.get(0),
                    )
                    .unwrap();
                assert_eq!(children, 1);
                Ok(())
            })
            .unwrap();
        } else {
            assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 1);
            assert_eq!(rpc(status(7, "step-1"))["error"]["code"], -32602);
        }
        issue();
        assert_eq!(
            rpc(call(10, "step-1", "inspect"))["result"]["isError"],
            true
        );
        if with_status {
            assert_eq!(rpc(status(11, "step-1"))["result"]["isError"], true);
        }
    }
    drop(stdin);
    let status = cli.wait_with_output().unwrap();
    assert!(status.status.success() && status.stderr.is_empty());
    submit("worker.stop", json!({"taskId":root}));
    svc.with_store(|s|{
        let rows:(i64,i64)=s.conn.query_row("SELECT count(*),sum(state='cancelled' AND role='worker' AND requested_scope_json='[\"worktree:read\"]')
            FROM tasks WHERE parent_task_id=?1",[root],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert_eq!(rows,(1,1));
        Ok(())
    }).unwrap();
    listener.stop();
}
