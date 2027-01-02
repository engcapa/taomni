//! First-contact routing, protocol-only message kinds and replay across legacy rows.
use super::*;

struct Worker {
    run: String,
    task: String,
    principal: AuthenticatedPrincipal,
}

fn worker(svc: &OrchestrationService, name: &str) -> Worker {
    let run = exec(
        svc,
        &human(),
        &format!("run-{name}"),
        "run.create",
        json!({"projectId":format!("mail-{name}"), "baseRef":"main","objective":"Review the build","leadAgent":"Claude Code"}),
    );
    assert!(run.ok, "{run:?}");
    let run = run.result.unwrap()["runId"].as_str().unwrap().to_owned();
    let task = exec(
        svc,
        &human(),
        &format!("task-{name}"),
        "task.create",
        json!({"runId":run,"title":"Worker","agentId":"Claude Code","requestedScope":["worktree:read"]}),
    );
    assert!(task.ok, "{task:?}");
    let task = task.result.unwrap()["taskId"].as_str().unwrap().to_owned();
    // The run-specific claim is reserved for built-in plans. This fixture
    // needs an ordinary worker with a real dispatch and grant in its own run.
    assert!(
        svc.commit(|s| s.claim_in_run(now_ms(), Some(&run)))
            .unwrap()
            .is_none()
    );
    let c = svc
        .commit(|s| s.claim_next(now_ms()))
        .unwrap()
        .expect("the only ready task is this run's worker");
    assert_eq!(c.run_id, run);
    assert_eq!(c.task_id, task);
    assert!(!c.resumed);
    svc.commit(|s| s.mark_dispatch_active(&c.dispatch_id, now_ms()))
        .unwrap();
    Worker {
        principal: bound_principal(PrincipalRole::Worker, &run, &c.dispatch_id, c.epoch as u64),
        run,
        task,
    }
}

fn pair(test: impl FnOnce(&OrchestrationService, Worker, Worker)) {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "gen-mail-authority").unwrap();
    test(&svc, worker(&svc, "a"), worker(&svc, "b"));
}

fn message(w: &Worker) -> Value {
    json!({"runId":w.run,"mailboxId":w.task,"recipients":[], "messageType":"directive","body":"Review the build"})
}

fn counters(svc: &OrchestrationService) -> [i64; 5] {
    svc.with_store(|s| {
        s.conn
            .query_row(
                "SELECT (SELECT count(*) FROM mailboxes),(SELECT count(*) FROM messages),
        count(*),coalesce(sum(attempt),0),count(acked_at) FROM deliveries",
                [],
                |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?]),
            )
            .map_err(|e| e.to_string())
    })
    .unwrap()
}

fn change_run(svc: &OrchestrationService, sql: &str, run: &str) {
    svc.commit(|s| {
        assert_eq!(s.conn.execute(sql, [run]).unwrap(), 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn r2501_reserved_addresses_deny_first_contact_before_any_fanout_write() {
    pair(|svc, a, b| {
        let mut single = message(&a);
        single["mailboxId"] = json!(b.task);
        let mut batch = message(&a);
        batch["recipients"] = json!([a.task, "project-inbox", b.principal.dispatch_id]);
        let before = counters(svc);
        for (id, p) in [("single", single), ("fanout", batch)] {
            let r = exec(svc, &a.principal, id, "mail.send", p);
            assert_eq!(r.error.unwrap().code, ErrorCode::ScopeDenied);
            assert_eq!(counters(svc), before);
        }
        let mut valid = message(&a);
        valid["recipients"] = json!([a.task, a.principal.dispatch_id, "project-inbox"]);
        assert!(exec(svc, &a.principal, "own", "mail.send", valid).ok);
        assert_eq!(counters(svc), [3, 1, 3, 0, 0]);
    });
}

#[test]
fn r2502_generic_writers_cannot_issue_protocol_receipts() {
    pair(|svc, a, _| {
        for (i, kind) in [
            "plan.review",
            "handoff.summary",
            " HandOff.summary ",
            "Ｐlan.review",
            "\u{feff}plan.review",
        ]
        .into_iter()
        .enumerate()
        {
            let mut p = message(&a);
            p["messageType"] = json!(kind);
            let r = exec(svc, &a.principal, &format!("reserved-{i}"), "mail.send", p);
            assert_eq!(r.error.unwrap().code, ErrorCode::Unauthorized);
        }
        assert_eq!(counters(svc), [0; 5]);
    });
}

#[test]
fn r2503_original_recipient_and_reply_are_rechecked_on_replay() {
    pair(|svc, a, b| {
        let p = message(&a);
        let receipt = exec(svc, &a.principal, "send", "mail.send", p.clone());
        assert!(receipt.ok, "{receipt:?}");
        assert_eq!(
            exec(svc, &a.principal, "send", "mail.send", p.clone()).result,
            receipt.result
        );
        let mut reply = message(&b);
        reply["replyTo"] = receipt.result.unwrap()["messageId"].clone();
        assert_eq!(
            exec(svc, &b.principal, "reply", "mail.send", reply)
                .error
                .unwrap()
                .code,
            ErrorCode::ScopeDenied
        );
        change_run(svc, "UPDATE mailboxes SET run_id=?1", &b.run);
        assert_eq!(
            exec(svc, &a.principal, "send", "mail.send", p)
                .error
                .unwrap()
                .code,
            ErrorCode::ScopeDenied
        );
        assert_eq!(counters(svc), [1, 1, 1, 0, 0]);
    });
}

#[test]
fn r2504_foreign_mailbox_cannot_be_leased_or_acknowledged() {
    pair(|svc, a, b| {
        assert!(exec(svc, &a.principal, "send", "mail.send", message(&a)).ok);
        let inbox = json!({"mailboxId":a.task});
        let lease = exec(svc, &a.principal, "lease", "mail.check", inbox.clone());
        assert!(lease.ok, "{lease:?}");
        let d = &lease.result.unwrap()["deliveries"][0];
        change_run(svc, "UPDATE mailboxes SET run_id=?1", &b.run);
        for id in ["lease", "other-lease"] {
            assert_eq!(
                exec(svc, &a.principal, id, "mail.check", inbox.clone())
                    .error
                    .unwrap()
                    .code,
                ErrorCode::ScopeDenied
            );
        }
        let ack = json!({"mailboxId":a.task,"consumerGeneration":d["consumerGeneration"],"deliveryId":d["deliveryId"]});
        assert_eq!(
            exec(svc, &a.principal, "ack", "mail.ack", ack)
                .error
                .unwrap()
                .code,
            ErrorCode::ScopeDenied
        );
        assert_eq!(counters(svc), [1, 1, 1, 1, 0]);
    });
}

#[test]
fn r2505_misrouted_body_never_escapes_through_an_old_acknowledged_read() {
    pair(|svc, a, b| {
        assert!(exec(svc, &a.principal, "send", "mail.send", message(&a)).ok);
        let inbox = json!({"mailboxId":a.task});
        change_run(svc, "UPDATE messages SET run_id=?1", &b.run);
        assert_eq!(
            exec(svc, &a.principal, "misrouted", "mail.check", inbox.clone())
                .error
                .unwrap()
                .code,
            ErrorCode::ScopeDenied
        );
        assert_eq!(counters(svc), [1, 1, 1, 0, 0]);
        change_run(svc, "UPDATE messages SET run_id=?1", &a.run);
        let lease = exec(svc, &a.principal, "safe", "mail.check", inbox.clone());
        assert!(lease.ok, "{lease:?}");
        let d = &lease.result.unwrap()["deliveries"][0];
        assert_eq!(d["payload"], "Review the build");
        let ack = json!({"mailboxId":a.task,"consumerGeneration":d["consumerGeneration"],"deliveryId":d["deliveryId"]});
        assert!(exec(svc, &a.principal, "ack", "mail.ack", ack).ok);
        change_run(svc, "UPDATE messages SET run_id=?1", &b.run);
        assert_eq!(
            exec(svc, &a.principal, "safe", "mail.check", inbox)
                .error
                .unwrap()
                .code,
            ErrorCode::ScopeDenied
        );
        assert_eq!(counters(svc), [1, 1, 1, 1, 1]);
    });
}
