//! Pure decisions and SQLite state. No Git invocation in the local filter.
use super::*;
use crate::orchestration::worktrees::CheckpointCompleteness;
use journal::{Outcome, classify};

fn repo() -> Repo {
    Repo {
        root: PathBuf::from("repo"),
        common: PathBuf::from("repo/.git"),
        location: "worktree".into(),
        identity: "common".into(),
    }
}

fn cp(turn: &str, digit: char) -> CapturedCheckpoint {
    CapturedCheckpoint {
        ref_name: name("thread", turn).unwrap(),
        thread_id: "thread".into(),
        turn_id: turn.into(),
        tree_oid: digit.to_string().repeat(40),
        completeness: CheckpointCompleteness::Complete,
        included_files: 1,
        skipped_files: vec![],
        pruned_refs: vec![],
    }
}
fn seed(s: &OrchestrationStore, refs: &mut Inventory, cp: &CapturedCheckpoint, at: i64) {
    s.conn.execute("INSERT INTO checkpoints(ref_name,thread_id,turn_id,tree_oid,repo_root,completeness,created_at)
        VALUES(?1,?2,?3,?4,'repo','complete',?5)",params![cp.ref_name,cp.thread_id,cp.turn_id,cp.tree_oid,at]).unwrap();
    refs.insert(cp.ref_name.clone(), cp.tree_oid.clone());
    inventory::attest(s, &repo(), cp, at).unwrap();
}

#[test]
fn r150_reference_input_and_inventory_reject_ambiguous_or_nested_names() {
    for part in [
        "",
        "/",
        "..",
        ".bad",
        "a/alt",
        "a\\b",
        "--branch",
        "a..b",
        "test.lock",
        "a.LOCK",
        "abc.",
        "a@{",
        "thread\nprepare",
        "a b",
        &"z".repeat(129),
    ] {
        assert!(name(part, "a").is_err());
        assert!(name("a", part).is_err());
    }
    assert!(name("artifacts-task", "turn").is_err());
    let cp = cp("turn-27", 'a');
    let row = format!("{}\t{}\ttree\t\n", cp.ref_name, cp.tree_oid);
    assert_eq!(
        refs::parse_inventory(&row).unwrap().get(&cp.ref_name),
        Some(&cp.tree_oid)
    );
    for bad in [
        row.repeat(2),
        row.replace("tree", "commit"),
        row.replace("tree\t", "tree\trefs/heads/other"),
        row.replace(&cp.tree_oid, &"0".repeat(40)),
        row.replace("thread/", "thread/other/"),
        row.replace("taomni/checkpoints", "heads"),
        row.replace(&cp.tree_oid, "HEAD"),
    ] {
        assert!(refs::parse_inventory(&bad).is_err());
    }
    assert!(refs::oid(&"f".repeat(64)));
    assert!(refs::oid(&"b".repeat(40)));
    assert_eq!(DEFAULT_CHECKPOINT_QUOTA, 50);
    for bad in [
        json!({"quota":0}),
        json!({"quota":501}),
        json!({"confirmed":true}),
        json!({"quotaReview":Uuid::new_v4()}),
        json!({"extra":true}),
    ] {
        let mut raw = json!({"repoRoot":std::env::temp_dir(),"threadId":"a","turnId":"b"});
        raw.as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        assert!(Input::parse(&raw).is_err());
    }
}

#[test]
fn r150_quota_uses_recorded_age_and_preserves_unknown_and_changed_refs() {
    let s = OrchestrationStore::open_in_memory("g").unwrap();
    let mut refs = Inventory::new();
    let oldest = cp("z-old", '1');
    let next = cp("a-later", '2');
    let fresh = cp("b-new", '3');
    refs.insert(name("thread", "a-unrecognized").unwrap(), "4".repeat(40));
    seed(&s, &mut refs, &oldest, 10);
    seed(&s, &mut refs, &next, 11);
    let pick = |refs: &Inventory| {
        inventory::select(&s, &repo(), refs, &fresh, 3)
            .unwrap()
            .remove(0)
    };
    assert_eq!(pick(&refs).reference, oldest.ref_name);
    refs.insert(oldest.ref_name.clone(), "b".repeat(40));
    assert_eq!(pick(&refs).reference, next.ref_name);
    refs.insert(oldest.ref_name.clone(), oldest.tree_oid.clone());
    s.conn
        .execute(
            "UPDATE checkpoints SET created_at=1 WHERE ref_name=?1",
            [&oldest.ref_name],
        )
        .unwrap();
    assert_eq!(pick(&refs).reference, next.ref_name);
    let mut replaced = repo();
    replaced.identity.push('x');
    assert!(inventory::select(&s, &replaced, &refs, &fresh, 3).is_err());
    assert!(inventory::select(&s, &repo(), &refs, &fresh, 2).is_err());
    assert!(inventory::select(&s, &repo(), &refs, &oldest, 50).is_err());
}

#[test]
fn r150_nested_references_current_reviews_and_live_attempts_protect_the_checkpoint() {
    let s = OrchestrationStore::open_in_memory("g").unwrap();
    let mut map = Inventory::new();
    let old = cp("first", 'a');
    let new = cp("second", 'b');
    seed(&s, &mut map, &old, 1);
    let pick = || inventory::select(&s, &repo(), &map, &new, 1);
    assert_eq!(pick().unwrap().len(), 1);
    s.conn.execute("INSERT INTO review_snapshots(snapshot_id,task_id,revision,repo_root,base_commit,file_path,base_blob,
        reviewed_blob,diff_lines_json,created_at) VALUES('id','thread',1,'repo','base','code','x',?1,'[]',1)",
        [&old.tree_oid]).unwrap();
    assert!(pick().is_err());
    s.conn.execute("DELETE FROM review_snapshots", []).unwrap();
    s.conn.execute("INSERT INTO handoffs(id,source_task_id,source_revision,target_thread,allowed_item_ids_json,omitted_ranges_json,
        budget_bytes,delivery_state,created_at,updated_at) VALUES('h','elsewhere',1,'recipient',?1,'[]',1,'injected',2,2)",
        [json!({"nested":[{"ref":old.ref_name}]}).to_string()]).unwrap();
    assert!(pick().is_err());
    s.conn.execute("DELETE FROM handoffs", []).unwrap();
    s.conn.execute("INSERT INTO runs(id,project_id,base_ref,objective,lead_agent,coordinator_principal,state,policy_version,created_at)
        VALUES('r','repo','main','capture','Codex','desktop-human','active','v1',1)",[]).unwrap();
    s.conn.execute("INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
        VALUES('thread','r','work','Codex','main','{}','[]','running',1,1)",[]).unwrap();
    s.conn.execute("INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,slot_held,created_at)
        VALUES('d','thread',1,'Codex','env','w','grant','active',1,1)",[]).unwrap();
    assert!(pick().is_err());
    s.conn
        .execute(
            "UPDATE dispatches SET state='settled',slot_held=0,settled_at=5",
            [],
        )
        .unwrap();
    assert!(pick().is_ok());
    s.conn
        .execute(
            "UPDATE tasks SET spec_json=?1",
            [json!({"history":{"base":old.tree_oid}}).to_string()],
        )
        .unwrap();
    assert!(pick().is_err());
}

#[test]
fn r150_repository_limits_never_take_from_another_thread() {
    let mut refs = Inventory::new();
    for n in 0..REPO_QUOTA {
        refs.insert(name("neighbor", &n.to_string()).unwrap(), "a".repeat(40));
    }
    assert!(inventory::excess(&refs, "thread", 50).is_err());
    assert!(inventory::excess(&refs, "neighbor", 1).is_err());
    assert_eq!(inventory::excess(&refs, "neighbor", REPO_QUOTA).unwrap(), 1);
}

#[test]
fn r150_recovery_requires_every_ref_to_match_and_never_adopts_an_unrelated_new_head() {
    let s = OrchestrationStore::open_in_memory("g").unwrap();
    let mut before = Inventory::new();
    let old = cp("first", 'a');
    let new = cp("second", 'b');
    seed(&s, &mut before, &old, 10);
    let mut after = Inventory::new();
    after.insert(new.ref_name.clone(), new.tree_oid.clone());
    let plan = Plan {
        repo: repo(),
        quota: 1,
        before: digest(&before).unwrap(),
        after: digest(&after).unwrap(),
        retire: inventory::select(&s, &repo(), &before, &new, 1).unwrap(),
        cp: new,
    };
    assert_eq!(classify(&plan, &before).unwrap(), Outcome::NotPublished);
    assert_eq!(classify(&plan, &after).unwrap(), Outcome::Published);
    assert_eq!(
        classify(&plan, &Inventory::new()).unwrap(),
        Outcome::Uncertain
    );
    after.extend(before);
    assert_eq!(classify(&plan, &after).unwrap(), Outcome::Uncertain);
    after.insert(old.ref_name, "c".repeat(40));
    assert_eq!(classify(&plan, &after).unwrap(), Outcome::Uncertain);
    let owner = AuthenticatedPrincipal::desktop_human("main", 1);
    assert!(authorize(&owner).is_ok());
    assert!(authorize(&AuthenticatedPrincipal::desktop_human("detached", 1)).is_err());
}

#[test]
fn r150_cancel_consumes_only_the_exact_snapshot_without_touching_git() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let actor = AuthenticatedPrincipal::desktop_human("main", 1);
    let path = std::env::temp_dir().join("not-a-checkout");
    let token = Uuid::new_v4().to_string();
    let target = digest(&(
        "g",
        4u64,
        &actor.subject,
        &path,
        "thread",
        "turn",
        None::<usize>,
    ))
    .unwrap();
    write(&s, PENDING, &json!({"id":token,"target":target}), 1).unwrap();
    let mut req = OrchestrationRequest {
        command: COMMAND.into(),
        protocol: crate::orchestration::contract::ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: "dismiss".into(),
        params: json!({"repoRoot":path,"threadId":"thread","turnId":"turn","quotaReview":token,"confirmed":false}),
    };
    assert!(prepare(&mut s, &actor, &req, 5, 5).is_err());
    req.params["turnId"] = json!("other");
    assert!(prepare(&mut s, &actor, &req, 5, 4).is_err());
    req.params["turnId"] = json!("turn");
    let (_, result, _, _) = prepare(&mut s, &actor, &req, 5, 4).unwrap();
    assert_eq!(result["status"], "dismissed");
    assert_eq!(result["review"], token);
    assert!(read(&s, PENDING).unwrap().is_none());
    assert!(prepare(&mut s, &actor, &req, 5, 4).is_err());
}

#[test]
fn r1796_checkpoint_events_keep_private_trees_and_aborted_intents_in_the_main_window() {
    use crate::orchestration::contract::ORCHESTRATION_PROTOCOL_V1;

    let service = OrchestrationService::open_in_memory("checkpoint-history").unwrap();
    let mut capture = cp("private-turn", 'c');
    capture.skipped_files = vec!["operator/hidden.txt".into()];
    capture.completeness = CheckpointCompleteness::Partial;
    capture.pruned_refs = vec![name("thread", "retired").unwrap()];
    let published = json!(capture);
    let abandoned = json!({"intent":"private-transaction"});
    let ordinary = json!({"phase":"running"});
    service
        .commit(|store| {
            for (event, entity, payload) in [
                ("checkpoint.captured", "thread", &published),
                ("task.updated", "another-task", &ordinary),
                ("checkpoint.publication_aborted", "thread", &abandoned),
            ] {
                store
                    .append_event(None, entity, 1, event, payload, now_ms())
                    .unwrap();
            }
            Ok(())
        })
        .unwrap();

    let read = |actor: &AuthenticatedPrincipal, request: &str| {
        let reply = service.execute(
            actor,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: request.into(),
                command: "events.since".into(),
                params: json!({"generation":"checkpoint-history","afterSeq":"0"}),
            },
        );
        assert!(reply.ok, "{reply:?}");
        reply.result.unwrap()["events"].as_array().unwrap().clone()
    };
    let main = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let events = read(&main, "original");
    assert_eq!(events.len(), 3);
    assert_eq!(events[0]["projection"], published);
    assert_eq!(events[1]["projection"], ordinary);
    assert_eq!(events[2]["projection"], abandoned);
    let check_private = |rows: Vec<Value>| {
        for index in [0, 2] {
            let event = &rows[index];
            assert_eq!(event["seq"], events[index]["seq"]);
            assert_eq!(event["generation"], events[index]["generation"]);
            assert_eq!(event["eventType"], "projection.invalidated");
            assert_eq!(event["entityId"], "");
            assert_eq!(event["revision"], "0");
            assert!(event["runId"].is_null());
            assert!(event["projection"].is_null());
        }
        assert_eq!(rows[1], events[1]);
    };
    let detached = AuthenticatedPrincipal::desktop_human("detached-1", now_ms());
    check_private(read(&detached, "secondary"));
    let mut changed = main.clone();
    changed.audience = "different".into();
    check_private(read(&changed, "changed-audience"));
    let mut mobile = main.clone();
    mobile.subject = "mobile:paired".into();
    mobile.channel = "mobile:paired".into();
    mobile.device_id = Some("paired".into());
    mobile.audience = "mobile".into();
    check_private(read(&mobile, "paired"));
    service.on_vault_locked(now_ms()).unwrap();
    check_private(read(&main, "locked"));
    service.on_vault_unlocked();
    let restored = read(&main, "unlocked");
    assert_eq!(&restored[..3], events.as_slice());
}

#[test]
fn r1797_checkpoint_restore_rechecks_main_identity_before_returning_a_prior_path() {
    use crate::orchestration::contract::ORCHESTRATION_PROTOCOL_V1;

    let service = OrchestrationService::open_in_memory("checkpoint-owner").unwrap();
    let main = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let detached = AuthenticatedPrincipal::desktop_human("detached-1", now_ms());
    let restore = OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: "retained-receipt".into(),
        command: "checkpoint.restore".into(),
        params: json!({"treeOid":"a".repeat(40),"mode":"new_worktree"}),
    };
    // Seed the two pre-upgrade cache entries. No repository or Git process
    // is needed to verify who may read a durable receipt.
    let receipt = json!({"restoredPath":"private/worktree"});
    service
        .commit(|store| {
            for actor in [&main, &detached] {
                let key = format!("{}:{}", actor.channel, actor.subject);
                store.idempotency_check(
                    &key,
                    &restore.command,
                    &restore.request_id,
                    &restore.params,
                    now_ms(),
                )?;
                store.idempotency_commit(
                    &key,
                    &restore.command,
                    &restore.request_id,
                    "tree",
                    &receipt,
                )?;
            }
            Ok(())
        })
        .unwrap();
    let mut other_device = main.clone();
    other_device.device_id = Some("another-device".into());
    let mut changed_role = main.clone();
    changed_role.run_id = Some("other-run".into());
    for actor in [&detached, &other_device, &changed_role] {
        let cached = service.execute(actor, restore.clone());
        assert!(cached.result.is_none());
        assert_eq!(cached.error.unwrap().code, ErrorCode::Unauthorized);
        for command in ["checkpoint.capture", "checkpoint.restore"] {
            let denied = service.execute(
                actor,
                OrchestrationRequest {
                    command: command.into(),
                    request_id: "unissued".into(),
                    params: json!({"dryRun":true}),
                    ..restore.clone()
                },
            );
            assert!(denied.result.is_none());
            assert_eq!(denied.error.unwrap().code, ErrorCode::Unauthorized);
        }
    }
    let valid = service.execute(&main, restore);
    assert_eq!(valid.next.as_deref(), Some("idempotent_replay"));
    assert_eq!(valid.result, Some(receipt));
}
