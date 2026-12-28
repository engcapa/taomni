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
