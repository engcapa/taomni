use super::*;

fn state(f: &Fixture, id: &str) -> String {
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT r.state FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
           WHERE r.operation_id=?1 AND a.policy=?2 AND a.result=r.state AND r.action=?3
             AND a.actor='desktop:main' AND a.decision='confirmed' AND r.generation='g'
             AND r.task_id=?4 AND r.dispatch_id=?5 AND a.created_at=r.started_at",
            params![id, KIND, INCLUDE_GRAPH, f.task, f.lease.dispatch_id],
            |r| r.get(0),
        )
        .unwrap()
}

async fn retired(f: &Fixture, id: &str) -> String {
    tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            let value = state(f, id);
            if !matches!(value.as_str(), "ready" | "reading" | "cancelling") {
                return value;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn r1266_include_graph_ready_worker_gets_topology_and_exact_impact_only_once() {
    let (f, sub) = fresh();
    let id = admit(&f, &sub).await;
    let list = f.invoke(json!({"action":"session.list"})).result.unwrap();
    let get = f
        .invoke(json!({"action":"session.get","operationId":id}))
        .result
        .unwrap();
    assert_eq!(get["state"], "ready");
    assert_eq!(get["action"], INCLUDE_GRAPH);
    assert_eq!(get.as_object().unwrap().len(), 4);
    assert_eq!(list["items"], json!([get]));
    assert!(submit(&f, &sub, begin()).is_err());
    assert_eq!(f.invoke(claim(&id)).result.unwrap(), result(&id));
    assert_eq!(state(&f, &id), "consumed");
    fail(&f, &id);
    assert!(submit(&f, &sub, cancel(&id)).is_err());
    assert_eq!(history(&f, &sub)[0]["state"], "consumed");
    assert_eq!(
        f.invoke(json!({"action":"session.list"})).result.unwrap(),
        json!({"items":[]})
    );
}

#[tokio::test]
async fn r1266_include_graph_rebinds_each_new_file_to_original_snapshot_head_and_window() {
    for change in [
        "replace",
        "content",
        "head",
        "parent",
        "plan",
        "owner",
        "revision",
        "quarantine",
    ] {
        let (f, sub) = fresh();
        let first = submit(&f, &sub, begin()).unwrap();
        let other = f.owner.subscribe("main").unwrap().subscription_id;
        assert!(submit(&f, &other, read(&first)).is_err());
        match change {
            "replace" => {
                let original = fs::read_to_string(f.tree.join(ENTRY)).unwrap();
                fs::rename(f.tree.join(ENTRY), f.tree.join("prior")).unwrap();
                write(&f, ENTRY, &original);
            }
            "content" => write(
                &f,
                SECOND,
                "#include \"common/types.hpp\"\nint check(){return 3;}\n",
            ),
            "head" => fs::write(&f.head, format!("{}\n", "b".repeat(40))).unwrap(),
            "parent" => {
                fs::rename(f.tree.join("src"), f.tree.join("prior")).unwrap();
                symlink(f.tree.join("prior"), f.tree.join("src")).unwrap();
            }
            "owner" => assert!(f.owner.unsubscribe_window(&sub, "main")),
            "plan" => assert_eq!(
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "DELETE FROM settings WHERE key GLOB 'worker.session.plan.v1.*'",
                        []
                    )
                    .unwrap(),
                1
            ),
            "quarantine" => assert_eq!(
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute("UPDATE worktrees SET quarantined=1 WHERE id='wt'", [])
                    .unwrap(),
                1
            ),
            _ => {
                let mut cmd = graph(&f, &sub, read(&first));
                cmd["graph"]["revision"] = json!("999");
                assert!(f.command(cmd).is_err());
                assert_eq!(
                    submit(&f, &sub, dismiss(&first)).unwrap()["status"],
                    "dismissed"
                );
                continue;
            }
        }
        assert!(submit(&f, &sub, read(&first)).is_err(), "{change}");
        assert!(submit(&f, &other, read(&first)).is_err(), "{change}");
    }
}

#[tokio::test]
async fn r1266_include_graph_rejects_symlink_hard_link_nonfile_and_oversized_headers() {
    {
        // Linking a pending header to an entry changes the entry's own
        // link count. It must be refused before a review can be issued.
        let (f, sub) = fresh();
        fs::remove_file(f.tree.join(LEAF)).unwrap();
        fs::hard_link(f.tree.join(ENTRY), f.tree.join(LEAF)).unwrap();
        assert!(submit(&f, &sub, begin()).is_err());
        assert!(history(&f, &sub).as_array().unwrap().is_empty());
    }

    for cause in ["file", "parent", "hard", "directory", "size", "line"] {
        let (f, sub) = fresh();
        fs::remove_file(f.tree.join(LEAF)).unwrap();
        match cause {
            "file" => symlink(f.tree.join(WRAPPER), f.tree.join(LEAF)).unwrap(),
            "parent" => {
                fs::rename(f.tree.join("src/common"), f.tree.join("prior")).unwrap();
                write(&f, "prior/types.hpp", TYPE);
                symlink(f.tree.join("prior"), f.tree.join("src/common")).unwrap();
            }
            "hard" => {
                // Keep both entry points valid until the separate header read.
                write(&f, "another.hpp", TYPE);
                fs::hard_link(f.tree.join("another.hpp"), f.tree.join(LEAF)).unwrap();
            }
            "directory" => directory(&f, LEAF),
            "size" => write(&f, LEAF, &"a".repeat(128 * 1024 + 1)),
            "line" => write(&f, LEAF, &"a".repeat(8193)),
            _ => unreachable!(),
        }
        let first = submit(&f, &sub, begin()).unwrap();
        let second = submit(&f, &sub, read(&first)).unwrap();
        assert!(submit(&f, &sub, read(&second)).is_err(), "{cause}");
        assert!(history(&f, &sub).as_array().unwrap().is_empty());
    }
}

#[tokio::test]
async fn r1266_include_graph_aggregate_counts_shared_member_once_and_rejects_a_byte_over_budget() {
    for over in [false, true] {
        let (f, sub) = fresh();
        let names = ["a.cpp", "b.cpp", "c.cpp", "d.cpp"];
        for (i, name) in names.iter().enumerate() {
            let mut text = format!("#include \"common.hpp\"\nint item{i}();\n");
            let size = 128 * 1024 - 8;
            while text.len() + 128 <= size {
                text.push_str(&" ".repeat(127));
                text.push('\n');
            }
            text.push_str(&" ".repeat(size - text.len()));
            write(&f, name, &text);
        }
        let mut leaf = "int common();".to_owned();
        leaf.push_str(&" ".repeat(32 + usize::from(over) - leaf.len()));
        write(&f, "common.hpp", &leaf);
        let first = submit(
            &f,
            &sub,
            json!({"type":"begin","entries":names,"maximum":1,"inspectEntries":true}),
        )
        .unwrap();
        assert_eq!(first["graph"]["pending"], json!(["common.hpp"]));
        let last = submit(&f, &sub, read(&first));
        if over {
            assert!(last.is_err())
        } else {
            assert_eq!(last.unwrap()["graph"]["impacts"], json!([[1, 2, 3, 4]]));
        }
    }
}

#[tokio::test]
async fn r1266_include_graph_start_compares_every_member_edge_decision_and_impact() {
    let (f, sub) = fresh();
    for cause in [
        "path", "digest", "edge", "impact", "maximum", "inspect", "share", "pending",
    ] {
        let view = preview(&f, &sub);
        let mut step = accept(&view);
        match cause {
            "path" => step["graph"]["files"][0]["relative"] = json!(SECOND),
            "digest" => step["graph"]["files"][2]["sha256"] = json!("0".repeat(64)),
            "edge" => step["graph"]["links"][0] = json!([4, 3]),
            "impact" => step["graph"]["impacts"][1] = json!([2]),
            "maximum" => step["graph"]["maximum"] = json!(8),
            "inspect" => step["publicGraph"] = json!(false),
            "share" => step["shareOnce"] = json!(false),
            "pending" => step["graph"]["pending"] = json!(["another.hpp"]),
            _ => unreachable!(),
        }
        assert!(submit(&f, &sub, step).is_err(), "{cause}");
        if matches!(cause, "inspect" | "share") {
            submit(&f, &sub, dismiss(&view)).unwrap();
        } else {
            assert!(submit(&f, &sub, accept(&view)).is_err());
        }
        assert!(history(&f, &sub).as_array().unwrap().is_empty());
    }
}

#[tokio::test]
async fn r1266_include_graph_worker_ids_and_actions_are_not_interchangeable() {
    let (f, sub) = fresh();
    let (other, other_sub) = fresh();
    let id = admit(&f, &sub).await;
    let foreign = admit(&other, &other_sub).await;
    fail(&other, &id);
    fail(&f, &foreign);
    for (field, value) in [
        ("action", json!("fs.list_selected")),
        ("action", json!("lsp.definition")),
        ("view", json!("publicHeaders")),
        ("entry", json!(ENTRY)),
        ("path", json!(".")),
        ("offset", json!(0)),
        ("digest", json!("0".repeat(64))),
        ("taskId", json!(f.task)),
        ("runId", json!(f.lease.run_id)),
    ] {
        let mut p = claim(&id);
        p[field] = value;
        let response = f.invoke(p);
        assert!(!response.ok && response.result.is_none());
    }
    assert_eq!(f.invoke(claim(&id)).result.unwrap(), result(&id));
    assert_eq!(
        other.invoke(claim(&foreign)).result.unwrap(),
        result(&foreign)
    );
}

#[tokio::test]
async fn r1266_include_graph_replaces_neither_file_nor_directory_and_never_reuses_a_changed_offer()
{
    for cause in ["file", "parent", "mutation", "branch", "link"] {
        let (f, sub) = fresh();
        let id = admit(&f, &sub).await;
        match cause {
            "file" => {
                fs::rename(f.tree.join(LEAF), f.tree.join("prior")).unwrap();
                write(&f, LEAF, TYPE);
            }
            "parent" => {
                fs::rename(f.tree.join("src/common"), f.tree.join("prior")).unwrap();
                directory(&f, "src/common");
                fs::rename(f.tree.join("prior/types.hpp"), f.tree.join(LEAF)).unwrap();
            }
            "mutation" => write(&f, LEAF, "#pragma once\nint other();\n"),
            "branch" => fs::write(&f.head, format!("{}\n", "f".repeat(40))).unwrap(),
            "link" => fs::hard_link(f.tree.join(LEAF), f.tree.join("duplicate")).unwrap(),
            _ => unreachable!(),
        }
        fail(&f, &id);
        if cause == "branch" {
            fs::write(&f.head, format!("{BASE}\n")).unwrap();
        }
        if cause == "mutation" {
            write(&f, LEAF, TYPE);
        }
        fail(&f, &id);
        assert_eq!(retired(&f, &id).await, "revoked");
    }
}

#[tokio::test]
async fn r1266_include_graph_losing_owner_retires_both_pending_and_ready_material() {
    let (f, sub) = fresh();
    let old = submit(&f, &sub, begin()).unwrap();
    assert!(f.owner.unsubscribe_window(&sub, "main"));
    let next = f.owner.subscribe("main").unwrap().subscription_id;
    assert!(submit(&f, &next, read(&old)).is_err());
    assert!(f.owner.worker_sessions.reviews.lock().unwrap().is_empty());
    let id = admit(&f, &next).await;
    let replacement = f.owner.subscribe("main").unwrap().subscription_id;
    assert!(submit(&f, &replacement, cancel(&id)).is_err());
    assert!(f.owner.unsubscribe(&next));
    fail(&f, &id);
    assert_eq!(retired(&f, &id).await, "revoked");
}

#[tokio::test]
async fn r1266_include_graph_vault_epoch_and_reduced_authority_do_not_reactivate_after_unlock() {
    for cause in ["lock", "plan", "quarantine"] {
        let (f, sub) = fresh();
        let id = admit(&f, &sub).await;
        match cause {
            "lock" => {
                let old = f.owner.vault_epoch();
                f.owner.on_vault_locked(now_ms()).unwrap();
                fail(&f, &id);
                f.owner.on_vault_unlocked();
                assert_ne!(old, f.owner.vault_epoch());
            }
            "plan" => assert_eq!(
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "DELETE FROM settings WHERE key GLOB 'worker.session.plan.v1.*'",
                        []
                    )
                    .unwrap(),
                1
            ),
            _ => assert_eq!(
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute("UPDATE worktrees SET quarantined=1 WHERE id='wt'", [])
                    .unwrap(),
                1
            ),
        }
        fail(&f, &id);
    }
}

#[tokio::test]
async fn r1266_include_graph_successor_worker_on_the_same_dispatch_cannot_collect() {
    let (mut f, sub) = fresh();
    let id = admit(&f, &sub).await;
    let lease = &f.lease;
    assert_eq!(
        f.owner
            .leases
            .revoke_for_dispatch(lease.dispatch_id.as_deref().unwrap()),
        1
    );
    let replacement = f
        .owner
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
        .unwrap();
    fail(&f, &id);
    f.lease = replacement;
    fail(&f, &id);
    assert_eq!(retired(&f, &id).await, "revoked");
}

#[tokio::test(flavor = "current_thread")]
async fn r1266_include_graph_cancel_before_publication_holds_slot_until_exit() {
    let (f, sub) = fresh();
    let id = start(&f, &sub, &preview(&f, &sub));
    assert_eq!(state(&f, &id), "reading");
    assert_eq!(
        submit(&f, &sub, cancel(&id)).unwrap()["status"],
        "cancelling"
    );
    assert!(submit(&f, &sub, begin()).is_err());
    fail(&f, &id);
    assert_eq!(retired(&f, &id).await, "cancelled");
}

#[tokio::test]
async fn r1266_include_graph_pending_result_revocation_is_explicit_and_frees_occupancy() {
    let (f, sub) = fresh();
    let id = admit(&f, &sub).await;
    assert!(f.command(cancel(&id)).is_err());
    assert_eq!(submit(&f, &sub, cancel(&id)).unwrap()["status"], "revoked");
    fail(&f, &id);
    assert_eq!(state(&f, &id), "revoked");
    assert!(submit(&f, &sub, begin()).is_ok());
}

#[tokio::test]
async fn r1266_include_graph_tampered_audit_cannot_release_even_an_intact_graph() {
    let (f, sub) = fresh();
    let id = admit(&f, &sub).await;
    {
        let store = f.owner.store_guard().unwrap();
        assert!(
            store
                .conn
                .execute(
                    "UPDATE worker_session_receipts SET target_digest=?1 WHERE operation_id=?2",
                    params!["0".repeat(64), id]
                )
                .is_err()
        );
        assert_eq!(
            store
                .conn
                .execute(
                    "UPDATE audit_log SET result='invalid' WHERE operation_id=?1 AND policy=?2",
                    params![id, KIND]
                )
                .unwrap(),
            1
        );
    }
    fail(&f, &id);
    assert!(
        !f.invoke(json!({"action":"session.get","operationId":id}))
            .ok
    );
}

#[tokio::test(flavor = "current_thread")]
async fn r1266_include_graph_restart_retires_unfinished_or_ready_without_reconstructing_authority()
{
    for published in [false, true] {
        let (f, sub) = fresh();
        let id = start(&f, &sub, &preview(&f, &sub));
        if published {
            ready(&f, &sub, &id).await;
        }
        {
            let store = f.owner.store_guard().unwrap();
            sessions::recover(&store.conn, now_ms()).unwrap();
        }
        let expected = if published { "revoked" } else { "interrupted" };
        assert_eq!(state(&f, &id), expected);
        fail(&f, &id);
        assert_eq!(history(&f, &sub)[0]["state"], expected);
    }
}

#[tokio::test]
async fn r1266_include_graph_audits_local_reads_without_persisting_graph_names_or_source() {
    let (f, sub) = fresh();
    let id = admit(&f, &sub).await;
    assert_eq!(f.invoke(claim(&id)).result.unwrap(), result(&id));
    let store = f.owner.store_guard().unwrap();
    let count: i64 = store
        .conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE actor='desktop:main'
        AND decision='confirmed' AND result='checked' AND policy IN
        ('worker.workspace.include-graph.entries.v1','worker.workspace.include-graph.header.v1')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 3);
    let events:String=store.conn.query_row("SELECT group_concat(projection_json) FROM events
         WHERE event_type='domain.session.operation' AND json_extract(projection_json,'$.operationId')=?1",
        [&id],|r|r.get(0)).unwrap();
    for step in ["reading", "ready", "consumed"] {
        assert!(events.contains(step));
    }
    for private in [
        ENTRY,
        SECOND,
        WRAPPER,
        LEAF,
        "links",
        "impacts",
        "ResultType",
        "digest",
        "/tmp/",
    ] {
        assert!(!events.contains(private), "{private}");
    }
    let jobs: i64 = store
        .conn
        .query_row(
            "SELECT count(*) FROM workspace_jobs WHERE operation_id=?1",
            [&id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(jobs, 0);
}
