use super::*;

#[test]
fn r636_managed_claim_rechecks_the_parent_receipt_and_explicit_ceiling() {
    for sql in [
        "DELETE FROM settings WHERE key GLOB 'delegate.plan.v1.branch.*'",
        "DELETE FROM audit_log WHERE policy='delegate.subCoordinator.v1'",
        "UPDATE audit_log SET decision='approved-elsewhere' WHERE policy='delegate.subCoordinator.v1'",
        "UPDATE settings SET updated_at=0 WHERE key GLOB 'delegate.plan.v1.branch.*'",
        "UPDATE tasks SET title='another title' WHERE depth=1",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.objective','unexpected') WHERE depth=1",
        "UPDATE tasks SET requested_scope_json='[\"worktree:read\",\"delegate.task\",\"delegate.status\"]' WHERE depth=1",
        "UPDATE grants SET revoked_at=1",
        "UPDATE grants SET resource_version='replaced'",
        "UPDATE dispatches SET submission='sent_unobserved'",
        "DELETE FROM delegated_tasks",
    ] {
        let f = setup("Codex", "640");
        let child = f.accept();
        f.mutate(sql);
        let s = f.owner.store_guard().unwrap();
        assert!(
            super::super::subplan::verify(&s, &child, now_ms()).is_err(),
            "{sql}"
        );
        drop(s);
        let result = f
            .owner
            .commit(|s| billing_admission::claim(s, true, now_ms()));
        assert!(!matches!(result, Ok(Some(_))), "{sql}");
        assert_eq!(f.count(), 2);
    }
}

#[test]
fn r636_neither_the_root_nor_the_child_can_mint_a_coordinator_or_move_the_leaf() {
    let f = setup("Codex", "640");
    let branch = f.accept();
    let child = claim(&f.owner);
    let (_, root_token) = f.tokens(&f.root);
    let (_, token) = f.tokens(&child);
    let mut forged = leaf(&f.root);
    forged["spec"]["role"] = json!("coordinator");
    forged["requestedScope"] = json!(["worktree:read", "delegate.task"]);
    assert!(!f.invoke(&root_token, true, '1', forged).ok);
    for (field, value) in [
        ("requestedScope", json!(["worktree:read", "delegate.task"])),
        ("requestedScope", json!(["worktree:write"])),
        ("agentId", json!("Claude Code")),
        ("parentTaskId", json!(f.root.task_id)),
        ("runId", json!("other")),
        (
            "spec",
            json!({"role":"coordinator","objective":"Compare public labels"}),
        ),
        ("spec", json!({"delegateUnder":{}})),
        ("spec", json!({"subCoordinator":1})),
        ("action", json!("delegate.status")),
        ("strictBudget", json!(false)),
    ] {
        let mut p = leaf(&child);
        p[field] = value;
        assert!(!f.invoke(&token, true, 'c', p).ok);
    }
    let mut secret = leaf(&child);
    secret["title"] = json!("ghp_onlyanexample");
    secret["spec"]["objective"] = secret["title"].clone();
    assert!(!f.invoke(&token, true, 'c', secret).ok);
    assert!(
        !call(
            &f.owner,
            "main",
            "task.create",
            json!({
                "runId":child.run_id,"parentTaskId":branch,"title":"Extra","agentId":"Codex",
                "requestedScope":["worktree:read"],"spec":{"objective":"Extra"}
            })
        )
        .ok
    );
    assert_eq!(f.count(), 2);
    assert_eq!(f.reserve(), "160");
    let result = f.invoke(&token, true, 'd', leaf(&child));
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(f.count(), 3);
}

#[test]
fn r636_cancel_and_revoked_ancestor_fence_the_branch_and_block_cached_success() {
    for mode in ["cancel", "revoke", "lock"] {
        let f = setup("Codex", "640");
        f.accept();
        let child = claim(&f.owner);
        let (_, token) = f.tokens(&child);
        let created = f.invoke(&token, true, '7', leaf(&child));
        assert!(created.ok, "{:?}", created.error);
        let id = created.result.unwrap()["taskId"]
            .as_str()
            .unwrap()
            .to_string();
        match mode {
            "cancel" => {
                f.owner
                    .commit(|s| s.cancel_task(&f.root.task_id, now_ms()))
                    .unwrap();
                let s = f.owner.store_guard().unwrap();
                let state: String = s
                    .conn
                    .query_row("SELECT state FROM tasks WHERE id=?1", [&id], |r| r.get(0))
                    .unwrap();
                assert_eq!(state, "cancelled");
                let held: i64 = s
                    .conn
                    .query_row(
                        "SELECT COUNT(*) FROM budget_reservations
                 WHERE dispatch_id=?1 AND turn_id='delegate-init' AND state='reserved'",
                        [&id],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(held, 0);
            }
            "lock" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            _ => f.mutate("UPDATE grants SET revoked_at=1 WHERE parent_grant_id IS NULL"),
        }
        assert!(!f.invoke(&token, true, '7', leaf(&child)).ok, "{mode}");
        assert!(!f.invoke(&token, true, '8', leaf(&child)).ok, "{mode}");
        assert_eq!(f.count(), 3);
    }
}

#[test]
fn r636_backup_removes_branch_permission_and_changed_budget_refuses_the_original_offer() {
    let f = setup("Codex", "640");
    let request = f.request();
    let scope = format!("run:{}", f.root.run_id);
    f.owner
        .commit(|s| s.set_budget_policy(&scope, 800, None, now_ms()).map(|_| ()))
        .unwrap();
    assert!(!call(&f.owner, "main", "task.create", request).ok);
    assert!(f.projection("main").is_null());
    let f = setup("Codex", "640");
    let child = f.accept();
    let copy = f.dir.path().join("export.db");
    let db = f.owner.store_guard().unwrap();
    db.backup_to_path(&copy).unwrap();
    let backup = rusqlite::Connection::open(&copy).unwrap();
    assert_eq!(
        backup
            .query_row(
                "SELECT COUNT(*) FROM settings WHERE key GLOB 'delegate.plan.v1.*'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    assert!(super::super::subplan::verify(&db, &child, now_ms()).is_ok());
    assert!(super::super::check(&db, &child, false).is_err());
}

#[test]
fn r636_unaccepted_turn_cannot_delegate_and_revocation_between_receipt_and_request_closes_access() {
    let f = setup("Codex", "640");
    f.accept();
    let child = claim(&f.owner);
    let (_, token) = f.tokens(&child);
    f.owner
        .commit(|s| {
            s.record_submission(
                &child.dispatch_id,
                SubmissionState::SentUnobserved,
                now_ms(),
            )
        })
        .unwrap();
    assert!(!f.invoke(&token, true, 'a', leaf(&child)).ok);
    assert_eq!(f.count(), 2);
    f.owner
        .commit(|s| s.record_submission(&child.dispatch_id, SubmissionState::Accepted, now_ms()))
        .unwrap();
    f.mutate("UPDATE grants SET revoked_at=1 WHERE parent_grant_id IS NULL");
    assert!(!f.invoke(&token, true, 'b', leaf(&child)).ok);
    assert_eq!(f.reserve(), "160");
}
