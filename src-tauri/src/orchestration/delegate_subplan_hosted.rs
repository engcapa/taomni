//! Paired CLI acceptance only in a disposable hosted Linux job.
use super::*;
use crate::orchestration::{listener::Listener, supervisor_lease::PublishedLease};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

#[test]
#[ignore = "requires the paired Linux CLI, real UDS and isolated desktop profile"]
fn orchestration_native_subcoordinator_gets_one_readonly_leaf_and_loses_access_with_its_parent() {
    let f = setup("Codex", "640");
    let listener = Listener::start(&f.owner).unwrap();
    let branch = f.accept();
    let child = claim(&f.owner);
    assert_eq!(child.task_id, branch);
    use_pair(&f, &child, |leaf| {
        assert_eq!(f.count(), 3);
        assert_eq!(f.reserve(), "240");
        stop(&f);
        cancelled(&f, leaf, &branch);
    });
    listener.stop();
}

#[test]
#[ignore = "requires two independently paired CLI transports and an isolated Linux profile"]
fn orchestration_native_sibling_coordinators_keep_their_own_leaves_until_the_root_is_stopped() {
    let f = setup("Codex", "640");
    let listener = Listener::start(&f.owner).unwrap();
    let first = f.accept();
    let second = super::siblings::appoint(&f);
    let a = claim(&f.owner);
    let b = claim(&f.owner);
    assert_ne!(a.task_id, b.task_id);
    assert!([&first, &second].contains(&&a.task_id));
    assert!([&first, &second].contains(&&b.task_id));
    use_pair(&f, &a, |one| {
        assert_eq!(f.count(), 4);
        assert_eq!(f.reserve(), "320");
        use_pair(&f, &b, |two| {
            assert_ne!(one, two);
            assert_eq!(f.count(), 5);
            assert_eq!(f.reserve(), "400");
            stop(&f);
            cancelled(&f, one, &a.task_id);
            cancelled(&f, two, &b.task_id);
        });
    });
    listener.stop();
}

#[test]
#[ignore = "requires the paired delegate CLI for each local Linux adapter and an isolated profile"]
fn orchestration_native_alternate_coordinator_can_only_delegate_to_its_own_adapter() {
    for (source, target) in [("Codex", "Claude Code"), ("Claude Code", "Codex")] {
        let f = setup(source, "640");
        let listener = Listener::start(&f.owner).unwrap();
        let branch = super::alternate::appoint(&f);
        let child = claim(&f.owner);
        assert_eq!(child.task_id, branch);
        use_pair_for(&f, &child, target, |leaf| {
            let worker = claim(&f.owner);
            assert_eq!(worker.task_id, leaf);
            assert_eq!(f.count(), 3);
            assert_eq!(f.reserve(), "240");
            let matching: u32 = f
                .owner
                .store_guard()
                .unwrap()
                .conn
                .query_row(
                    "SELECT count(*) FROM tasks t JOIN dispatches d ON d.task_id=t.id
                WHERE t.id IN (?1,?2) AND t.agent_id=?3 AND d.agent_id=t.agent_id",
                    params![branch, leaf, target],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(matching, 2);
            stop(&f);
            let stopping: u32 = f
                .owner
                .store_guard()
                .unwrap()
                .conn
                .query_row(
                    "SELECT count(*) FROM dispatches WHERE id IN (?1,?2,?3)
                 AND state='stopping' AND outcome='cancelled' AND slot_held=1",
                    params![worker.dispatch_id, child.dispatch_id, f.root.dispatch_id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(stopping, 3);
        });
        listener.stop();
    }
}

fn stop(f: &Fixture) {
    assert!(
        call(
            &f.owner,
            "main",
            "worker.stop",
            json!({"taskId":f.root.task_id})
        )
        .ok
    );
}

fn cancelled(f: &Fixture, leaf: &str, branch: &str) {
    let state: String = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT state FROM tasks WHERE id=?1 AND role='worker' AND parent_task_id=?2
                AND depth=2 AND requested_scope_json='[\"worktree:read\"]'",
            params![leaf, branch],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(state, "cancelled");
}

fn use_pair(f: &Fixture, child: &ClaimedDispatch, after: impl FnOnce(&str)) {
    use_pair_for(f, child, "Codex", after)
}

fn use_pair_for(f: &Fixture, child: &ClaimedDispatch, agent: &str, after: impl FnOnce(&str)) {
    let (regular, token) = f.tokens(child);
    let pair =
        PublishedLease::publish_pair(f.dir.path(), &child.dispatch_id, &regular, Some(&token))
            .unwrap();
    let mut cli = Command::new(std::env::var_os("TAOMNI_QA_CLI").expect("paired CLI"))
        .env_clear()
        .env("TAOMNI_RUN_ID", &child.run_id)
        .env("TAOMNI_TASK_ID", &child.task_id)
        .env("TAOMNI_DISPATCH_ID", &child.dispatch_id)
        .env("TAOMNI_AGENT_ID", agent)
        .env("TAOMNI_PROFILE_DIR", f.dir.path())
        .env("TAOMNI_LEASE_FILE", pair.with_extension("delegate.lease"))
        .args(["orchestration", "delegate-mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = cli.stdin.take().unwrap();
    let mut output = BufReader::new(cli.stdout.take().unwrap());
    {
        let mut rpc = |frame: Value| {
            writeln!(input, "{frame}").unwrap();
            input.flush().unwrap();
            if frame.get("id").is_none() {
                return Value::Null;
            }
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            assert!(
                !line.contains(&token) && !line.contains(&regular) && !line.contains("leaseToken")
            );
            let reply: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(reply["id"], frame["id"]);
            reply
        };
        assert_eq!(
            rpc(json!({"jsonrpc":"2.0","method":"initialize","id":1,
            "params":{"protocolVersion":"2025-06-18"}}))["result"]["protocolVersion"],
            "2025-06-18"
        );
        rpc(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
        let list = rpc(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["name"], "delegate_task");
        let request = |id: u64, key: &str| {
            json!({
            "jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"delegate_task",
              "arguments":{"idempotencyKey":key,"title":"Compare public labels"}}})
        };
        let first = rpc(request(3, "child"))["result"].clone();
        assert_eq!(first["isError"], false);
        assert_eq!(rpc(request(4, "child"))["result"], first);
        assert_eq!(rpc(request(5, "second"))["result"]["isError"], true);
        let report: Value =
            serde_json::from_str(first["content"][0]["text"].as_str().unwrap()).unwrap();
        let leaf = report["taskId"].as_str().unwrap();
        after(leaf);
        assert_eq!(rpc(request(6, "child"))["result"]["isError"], true);
    }
    drop(input);
    let status = cli.wait_with_output().unwrap();
    assert!(status.status.success() && status.stderr.is_empty());
}
