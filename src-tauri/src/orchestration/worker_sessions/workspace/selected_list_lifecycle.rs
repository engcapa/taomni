use super::*;

fn read_state(f: &Fixture, id: &str) -> String {
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT r.state FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
           WHERE r.operation_id=?1 AND a.policy=?2 AND a.result=r.state AND r.action=?3
           AND a.actor='desktop:main' AND a.decision='confirmed' AND r.generation='g'
           AND r.task_id=?4 AND r.dispatch_id=?5 AND a.created_at=r.started_at",
            params![id, POLICY, SELECTED_LIST, f.task, f.lease.dispatch_id],
            |r| r.get(0),
        )
        .unwrap()
}

async fn settled(f: &Fixture, id: &str) -> String {
    tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            let state = read_state(f, id);
            if !matches!(state.as_str(), "reading" | "ready" | "cancelling") {
                return state;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap()
}

fn rotate(f: &Fixture) -> ProxyLease {
    let lease = &f.lease;
    assert_eq!(
        f.owner
            .leases
            .revoke_for_dispatch(lease.dispatch_id.as_deref().unwrap()),
        1
    );
    f.owner
        .leases
        .issue(
            lease.principal.clone(),
            lease.role,
            "g",
            f.owner.instance_id(),
            lease.run_id.clone(),
            lease.dispatch_id.clone(),
            lease.epoch,
            "cli",
            now_ms(),
        )
        .unwrap()
}

#[tokio::test]
async fn r1236_directory_claim_only_releases_sorted_names_once_with_no_path_or_replay() {
    let (f, sub) = fresh();
    let id = admit(&f, &sub).await;
    let current = f.invoke(json!({"action":"session.list"})).result.unwrap();
    let status = f
        .invoke(json!({"action":"session.get","operationId":id}))
        .result
        .unwrap();
    assert_eq!(status["action"], SELECTED_LIST);
    assert_eq!(status["state"], "ready");
    assert_eq!(status["operationId"], id);
    assert_eq!(status.as_object().unwrap().len(), 4);
    assert_eq!(current["items"], json!([status]));
    assert!(!current.to_string().contains("Alpha.c"));
    assert!(inspect(&f, &sub, folder(".", FILE, 2)).is_err());
    assert_eq!(read_state(&f, &id), "ready");
    let answer = f.invoke(claim(&id));
    assert!(answer.ok);
    assert_eq!(answer.result.unwrap(), result(&id));
    assert_eq!(read_state(&f, &id), "consumed");
    fail(&f, &id);
    assert!(inspect(&f, &sub, stop(&id)).is_err());
    assert_eq!(history(&f, &sub)[0]["state"], "consumed");
    assert_eq!(
        f.invoke(json!({"action":"session.list"})).result.unwrap(),
        json!({"items":[]})
    );
}

#[tokio::test]
async fn r1236_directory_does_not_claim_from_a_path_cursor_view_or_an_unrelated_dispatch() {
    let (f, sub) = fresh();
    let id = admit(&f, &sub).await;
    let (other, other_sub) = fresh();
    let other_id = admit(&other, &other_sub).await;
    fail(&other, &id);
    fail(&f, &other_id);
    for (key, extra) in [
        ("action", json!("archive.list_public")),
        ("action", json!("fs.list")),
        ("view", json!("publicDevelopment")),
        ("path", json!(DIR)),
        ("taskId", json!(f.task)),
        ("dispatchId", json!(f.lease.dispatch_id)),
        ("offset", json!(0)),
        ("maximum", json!(1)),
        ("runId", json!(f.lease.run_id)),
        ("kind", json!("directory")),
    ] {
        let mut requested = claim(&id);
        requested[key] = extra;
        let denied = f.invoke(requested);
        assert!(!denied.ok && denied.result.is_none(), "{key}");
    }
    assert_eq!(f.invoke(claim(&id)).result.unwrap(), result(&id));
    assert_eq!(
        other.invoke(claim(&other_id)).result.unwrap(),
        result(&other_id)
    );
}

#[tokio::test]
async fn r1236_directory_unread_cancellation_keeps_the_worker_and_frees_its_slot() {
    let (f, sub) = fresh();
    let first = admit(&f, &sub).await;
    assert!(f.command(stop(&first)).is_err());
    assert!(inspect(&f, &sub, stop("unknown")).is_err());
    let another = f.owner.subscribe("main").unwrap().subscription_id;
    assert!(inspect(&f, &another, stop(&first)).is_err());
    assert_eq!(
        inspect(&f, &sub, stop(&first)).unwrap()["status"],
        "revoked"
    );
    assert_eq!(read_state(&f, &first), "revoked");
    fail(&f, &first);
    let second = admit(&f, &sub).await;
    assert_ne!(first, second);
    assert!(inspect(&f, &sub, stop(&first)).is_err());
    assert_eq!(f.invoke(claim(&second)).result.unwrap(), result(&second));
    let items = history(&f, &sub);
    assert_eq!(items.as_array().unwrap().len(), 2);
    assert_eq!(items[1]["state"], "revoked");
}

#[tokio::test(flavor = "current_thread")]
async fn r1236_directory_cancel_while_reading_retains_occupancy_until_retirement() {
    let (f, sub) = fresh();
    let id = start(&f, &sub, &preview(&f, &sub));
    assert_eq!(read_state(&f, &id), "reading");
    assert_eq!(
        inspect(&f, &sub, stop(&id)).unwrap()["status"],
        "cancelling"
    );
    assert!(inspect(&f, &sub, folder(".", FILE, 1)).is_err());
    fail(&f, &id);
    assert_eq!(settled(&f, &id).await, "cancelled");
    fail(&f, &id);
}

#[tokio::test]
async fn r1236_directory_losing_the_owner_clears_previews_and_unread_names_immediately() {
    let (f, sub) = fresh();
    let details = preview(&f, &sub);
    assert!(f.owner.unsubscribe_window(&sub, "main"));
    assert!(f.owner.worker_sessions.reviews.lock().unwrap().is_empty());
    let next = f.owner.subscribe("main").unwrap().subscription_id;
    assert!(inspect(&f, &next, consent(&details)).is_err());
    let id = admit(&f, &next).await;
    let active = f
        .owner
        .worker_sessions
        .find(f.lease.dispatch_id.as_deref().unwrap())
        .unwrap()
        .unwrap();
    assert!(active.data.lock().unwrap().is_some());
    let extra = f.owner.subscribe("main").unwrap().subscription_id;
    assert!(f.owner.unsubscribe(&extra));
    assert!(active.data.lock().unwrap().is_some());
    assert!(f.owner.unsubscribe(&next));
    assert!(active.stop.is_cancelled());
    assert!(active.data.lock().unwrap().is_none());
    let replacement = f.owner.subscribe("main").unwrap().subscription_id;
    fail(&f, &id);
    assert!(inspect(&f, &replacement, stop(&id)).is_err());
    assert_eq!(settled(&f, &id).await, "revoked");
}

#[tokio::test]
async fn r1236_directory_another_lease_on_the_same_dispatch_cannot_take_a_ready_share() {
    let (mut f, sub) = fresh();
    let id = admit(&f, &sub).await;
    let next = rotate(&f);
    fail(&f, &id);
    f.lease = next;
    fail(&f, &id);
    assert_eq!(settled(&f, &id).await, "revoked");
}

#[tokio::test]
async fn r1236_directory_changed_or_replaced_selected_folder_invalidates_the_entire_offer() {
    for cause in ["replace", "head", "rename", "extra", "link", "root"] {
        let (f, sub) = fresh();
        let id = admit(&f, &sub).await;
        match cause {
            "link" => {
                let earlier = f.tree.join("prior");
                fs::rename(f.tree.join(DIR), &earlier).unwrap();
                symlink(earlier, f.tree.join(DIR)).unwrap();
            }
            "root" => {
                let old = f.tree.with_extension("retained");
                fs::rename(&f.tree, &old).unwrap();
                directory(&f.tree);
                directory(&f.tree.join(DIR));
                file(&f.tree.join(DIR).join("Alpha.c"));
                file(&f.tree.join(DIR).join("z.txt"));
                fs::copy(old.join(".git"), f.tree.join(".git")).unwrap();
            }
            "replace" => {
                let root = f.tree.join(DIR);
                fs::rename(&root, f.tree.join("prior")).unwrap();
                directory(&root);
                file(&root.join("Alpha.c"));
                file(&root.join("z.txt"));
            }
            "head" => fs::write(&f.head, format!("{}\n", "b".repeat(40))).unwrap(),
            "rename" => fs::rename(
                f.tree.join(DIR).join("z.txt"),
                f.tree.join(DIR).join("new.txt"),
            )
            .unwrap(),
            _ => directory(&f.tree.join(DIR).join("other")),
        }
        fail(&f, &id);
        // Return the original branch bytes or directory between requests,
        // before the periodic observer can retire the failed operation.
        match cause {
            "head" => fs::write(&f.head, format!("{BASE}\n")).unwrap(),
            "replace" | "link" => {
                fs::rename(f.tree.join(DIR), f.tree.join("different")).unwrap();
                fs::rename(f.tree.join("prior"), f.tree.join(DIR)).unwrap();
            }
            "root" => {
                fs::rename(&f.tree, f.tree.with_extension("different")).unwrap();
                fs::rename(f.tree.with_extension("retained"), &f.tree).unwrap();
            }
            _ => {}
        }
        fail(&f, &id);
        assert_eq!(settled(&f, &id).await, "revoked", "{cause}");
        fail(&f, &id);
    }
}

#[tokio::test]
async fn r1236_directory_a_vault_epoch_change_retires_even_an_identical_selection() {
    let (f, sub) = fresh();
    let id = admit(&f, &sub).await;
    let epoch = f.owner.vault_epoch();
    f.owner.on_vault_locked(now_ms()).unwrap();
    fail(&f, &id);
    f.owner.on_vault_unlocked();
    assert_ne!(f.owner.vault_epoch(), epoch);
    fail(&f, &id);
}

#[tokio::test]
async fn r1236_directory_approval_and_audit_must_match_before_release() {
    let (f, sub) = fresh();
    let id = admit(&f, &sub).await;
    {
        let s = f.owner.store_guard().unwrap();
        assert!(
            s.conn
                .execute(
                    "UPDATE worker_session_receipts SET target_digest=?1 WHERE operation_id=?2",
                    params!["0".repeat(64), id]
                )
                .is_err()
        );
        assert_eq!(
            s.conn
                .execute(
                    "UPDATE audit_log SET result='invalid' WHERE operation_id=?1 AND policy=?2",
                    params![id, POLICY]
                )
                .unwrap(),
            1
        );
    }
    fail(&f, &id);
    let active = f
        .owner
        .worker_sessions
        .find(f.lease.dispatch_id.as_deref().unwrap())
        .unwrap()
        .unwrap();
    assert!(active.ensure_current().is_err());
    assert!(
        !f.invoke(json!({"action":"session.get","operationId":id}))
            .ok
    );
}

#[tokio::test]
async fn r1236_directory_changed_original_plan_or_quarantine_blocks_access_without_a_fallback() {
    for sql in [
        "DELETE FROM settings WHERE key GLOB 'worker.session.plan.v1.*'",
        "UPDATE worktrees SET quarantined=1 WHERE id='wt'",
    ] {
        let (f, sub) = fresh();
        let id = admit(&f, &sub).await;
        assert_eq!(
            f.owner
                .store_guard()
                .unwrap()
                .conn
                .execute(sql, [])
                .unwrap(),
            1
        );
        fail(&f, &id);
        assert!(!f.invoke(json!({"action":"fs.list","path":DIR})).ok);
        assert_eq!(settled(&f, &id).await, "revoked");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn r1236_directory_recovery_distinguishes_read_interruption_from_ready_revocation() {
    for submitted in [false, true] {
        let (f, sub) = fresh();
        let id = start(&f, &sub, &preview(&f, &sub));
        if submitted {
            ready(&f, &sub, &id).await;
        }
        {
            let store = f.owner.store_guard().unwrap();
            sessions::recover(&store.conn, now_ms()).unwrap();
        }
        let state = if submitted { "revoked" } else { "interrupted" };
        assert_eq!(read_state(&f, &id), state);
        fail(&f, &id);
        assert_eq!(history(&f, &sub)[0]["state"], state);
    }
}

#[tokio::test]
async fn r1236_directory_persistent_receipts_and_events_do_not_include_directory_or_names() {
    let (f, sub) = fresh();
    let id = admit(&f, &sub).await;
    assert_eq!(f.invoke(claim(&id)).result.unwrap(), result(&id));
    let store = f.owner.store_guard().unwrap();
    let evidence:String=store.conn.query_row(
        "SELECT json_array(r.action,r.target_digest,r.state,a.policy,a.result,a.actor,a.decision)
           FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
           WHERE r.operation_id=?1",[&id],|r|r.get(0)
    ).unwrap();
    let (count, events): (i64,String) = store.conn.query_row(
        "SELECT count(*),group_concat(projection_json) FROM events
            WHERE event_type='domain.session.operation' AND json_extract(projection_json,'$.operationId')=?1",
        [&id],|r| Ok((r.get(0)?,r.get(1)?))
    ).unwrap();
    assert_eq!(count, 3);
    for state in ["reading", "ready", "consumed"] {
        assert!(events.contains(state));
    }
    for hidden in [
        DIR,
        "examples",
        "Alpha.c",
        "z.txt",
        "/tmp/",
        BODY,
        "credentials.json",
    ] {
        assert!(!evidence.contains(hidden));
        assert!(!events.contains(hidden));
    }
    assert!(evidence.contains("consumed") && evidence.contains(POLICY));
    let rows: i64 = store
        .conn
        .query_row(
            "SELECT count(*) FROM workspace_jobs WHERE operation_id=?1",
            [&id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 0);
}
