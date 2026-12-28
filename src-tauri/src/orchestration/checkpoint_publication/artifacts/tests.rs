use super::*;
use crate::orchestration::contract::CreateRunParams;

const REF: &str = "refs/taomni/artifacts/T-1/d-1";
const ID: &str = "wt-d-1";

fn seed(s: &mut OrchestrationStore, root: &Path, tree: &str) -> String {
    let (run, _) = s
        .create_run(
            "desktop-human",
            &CreateRunParams {
                project_id: "repo".into(),
                base_ref: "main".into(),
                objective: "Review".into(),
                lead_agent: "Codex".into(),
                policy_ref: None,
            },
            1,
        )
        .unwrap();
    s.conn.execute("INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
        VALUES('T-1',?1,'title','Codex','main','{}','[]','completed',1,3)",[&run]).unwrap();
    s.conn.execute_batch("INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at,settled_at)
        VALUES('d-1','T-1',1,'Codex','local','wt-d-1','grants','settled',2,4)").unwrap();
    s.conn.execute("INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at)
        VALUES('wt-d-1',?1,'T-1',?2,?3,'taomni/d-1',?4,'d-1',3)",
        params![run,root.to_str().unwrap(),root.join("previous-checkout").to_str().unwrap(),"1".repeat(tree.len())]).unwrap();
    let fp = "c".repeat(64);
    s.conn.execute("INSERT INTO worktree_artifacts(worktree_id,task_id,dispatch_id,artifact_ref,tree_oid,dirty_preserved,
               preserved_at_ms,completeness,skipped_json,status_fingerprint)
               VALUES('wt-d-1','T-1','d-1',?1,?2,1,5,'complete','[]',?3)",params![REF,tree,fp]).unwrap();
    write(s,"worktree.cleanup.v1.wt-d-1",&json!({
        "state":"removed","dispatch":"d-1","generation":s.generation(),"id":Uuid::new_v4().to_string(),
        "fingerprint":fp,
    }),6).unwrap();
    s.archive_run(&run, 7).unwrap();
    run
}

fn fixture() -> (OrchestrationStore, String, Repo) {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let root = std::env::temp_dir().join("unused-sqlite-fixture");
    let repo = Repo {
        common: root.join(".git"),
        location: "location".into(),
        identity: "repo".into(),
        root,
    };
    let run = seed(&mut s, &repo.root, &"a".repeat(40));
    (s, run, repo)
}

fn window() -> Window {
    Window {
        archived: 7,
        days: 30,
        revision: None,
    }
}

#[test]
fn r174_no_retirement_before_archive_age_or_without_exact_closed_checkout() {
    let (s, run, _) = fixture();
    let row = Entry::read(&s, ID).unwrap();
    assert!(row.check(&s, &window(), &run, 30 * DAY + 6).is_err());
    row.check(&s, &window(), &run, 30 * DAY + 7).unwrap();
    assert!(row.check(&s, &window(), "other", now_ms()).is_err());
    for sql in [
        "UPDATE worktrees SET owner_dispatch_id='elsewhere'",
        "UPDATE worktrees SET quarantined=1",
        "UPDATE tasks SET active_dispatch_id='d-1'",
        "UPDATE worktree_artifacts SET artifact_ref='refs/heads/main'",
        "UPDATE worktree_artifacts SET completeness='partial'",
        "UPDATE worktree_artifacts SET skipped_json='[1]'",
        "UPDATE worktree_artifacts SET status_fingerprint='unverified'",
        "UPDATE dispatches SET slot_held=1",
        "UPDATE settings SET value_json=json_set(value_json,'$.state','pending') WHERE key LIKE 'worktree.cleanup.%'",
        "UPDATE settings SET value_json=json_set(value_json,'$.generation','old') WHERE key LIKE 'worktree.cleanup.%'",
        "UPDATE runs SET pinned_repo_root='elsewhere'",
    ] {
        s.conn.execute_batch("SAVEPOINT mismatch").unwrap();
        s.conn.execute_batch(sql).unwrap();
        assert!(
            Entry::read(&s, ID)
                .and_then(|r| r.check(&s, &window(), &run, now_ms()))
                .is_err(),
            "{sql}"
        );
        s.conn
            .execute_batch("ROLLBACK TO mismatch; RELEASE mismatch")
            .unwrap();
    }
}

#[test]
fn r174_existing_consumers_pin_artifacts_and_clear_only_when_they_no_longer_reference_them() {
    let (s, run, _) = fixture();
    let row = Entry::read(&s, ID).unwrap();
    let check = || row.check(&s, &window(), &run, now_ms());
    check().unwrap();
    for sql in [
        "UPDATE dispatches SET evidence_refs_json=json_array(json_object('ref',?1))",
        "UPDATE tasks SET spec_json=json_object('source',json_object('ref',?1))",
        "INSERT INTO messages(id,run_id,sender_principal,message_type,payload_ref,created_at)
             SELECT 'm',id,'human','update',?1,3 FROM runs",
        "INSERT INTO effects(operation_id,run_id,task_id,dispatch_id,request_id,kind,target_ref,state,created_at,updated_at)
             SELECT 'op',id,'T-1','d-1','req','read',?1,'confirmed',4,5 FROM runs",
        "INSERT INTO reviews(id,task_id,snapshot_id,revision,base_blob,reviewed_blob,file_path,side,start_line,end_line,hunk_hash,body,state,created_at)
             VALUES('review','T-1','s',1,'a','b','file','right',1,2,'h',?1,'resolved',2)",
    ]{
        for key in [&row.tree,&row.reference]{
            s.conn.execute_batch("SAVEPOINT consumer").unwrap();
            s.conn.execute(sql,[key]).unwrap();
            assert_eq!(check().unwrap_err().message_key,"orch.error.checkpointProtected");
            s.conn.execute_batch("ROLLBACK TO consumer; RELEASE consumer").unwrap();
            check().unwrap();
        }
    }
    s.conn.execute_batch("INSERT INTO reviews(id,task_id,snapshot_id,revision,base_blob,reviewed_blob,file_path,side,start_line,end_line,hunk_hash,body,state,created_at)
            VALUES('review','T-1','s',1,'a','b','file','right',1,2,'h','question','open',2)").unwrap();
    assert!(check().is_err());
}

#[test]
fn r174_registration_and_interrupted_retirement_are_separate_and_repository_bound() {
    let (s, run, mut repo) = fixture();
    let row = Entry::read(&s, ID).unwrap();
    let binding = row.check(&s, &window(), &run, now_ms()).unwrap();
    let assess = |repo: &Repo, present| retirement::assess(&s, &row, repo, &binding, present);
    assert_eq!(assess(&repo, true).unwrap().decision, Decision::Register);
    assert!(assess(&repo, false).is_err());
    let seal = row.seal(&s, &repo).unwrap();
    write(&s, &row.owned_key(), &seal, 8).unwrap();
    assert_eq!(assess(&repo, true).unwrap().decision, Decision::Remove);
    assert!(assess(&repo, false).is_err());
    let token = Uuid::new_v4().to_string();
    write(
        &s,
        &row.intent_key(),
        &json!({"id":token,"provenance":digest(&(&binding,seal)).unwrap()}),
        9,
    )
    .unwrap();
    let interrupted = assess(&repo, true).unwrap();
    assert_eq!(interrupted.decision, Decision::Remove);
    assert_eq!(interrupted.intent.as_deref(), Some(token.as_str()));
    assert_eq!(
        assess(&repo, false).unwrap().decision,
        Decision::RecordAbsence
    );
    repo.identity = "new".into();
    assert!(assess(&repo, true).is_err());
    assert!(assess(&repo, false).is_err());
}

#[test]
fn r174_symbolic_nested_and_ambiguous_refs_never_count_as_direct_or_absent() {
    let parse = |v: &str| entry::classify(v, REF);
    assert!(!parse("refs/heads/main\t\n").unwrap());
    assert!(parse(&format!("{REF}\t\n")).unwrap());
    for raw in [
        format!("{REF}\tother\n"),
        format!("refs/user/pin\t{REF}\n"),
        format!("{REF}/child\t\n"),
        format!("{REF}\t\n{REF}\t\n"),
        "refs/heads/branch\t\n".repeat(8193),
    ] {
        assert!(parse(&raw).is_err());
    }
}

#[test]
fn r174_backup_drops_local_provenance_and_cannot_register_the_copied_cleanup() {
    let (s, run, repo) = fixture();
    let row = Entry::read(&s, ID).unwrap();
    write(&s, &row.owned_key(), &row.seal(&s, &repo).unwrap(), 8).unwrap();
    write(&s, &row.intent_key(), &json!({"pending":true}), 8).unwrap();
    write(&s, PREVIEW, &json!({"pending":true}), 8).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("copy.sqlite");
    s.backup_to_path(&path).unwrap();
    let copy = OrchestrationStore::open(&path, "g").unwrap();
    assert!(read(&copy, &row.owned_key()).unwrap().is_none());
    assert!(read(&copy, &row.intent_key()).unwrap().is_none());
    assert!(read(&copy, PREVIEW).unwrap().is_none());
    assert!(row.check(&copy, &window(), &run, now_ms()).is_err());
    row.check(&s, &window(), &run, now_ms()).unwrap();
}

#[test]
fn r174_archived_pages_require_the_live_owner_and_never_accept_paths_from_ipc() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "g").unwrap();
    let run = svc
        .commit(|s| Ok(seed(s, &std::env::temp_dir(), &"a".repeat(40))))
        .unwrap();
    let epoch = svc.vault_epoch();
    let call = |label: &str, action: Value| {
        execute(
            &svc,
            &AuthenticatedPrincipal::desktop_human(label, now_ms()),
            epoch,
            json!({"generation":"g","runId":run,"command":action}),
        )
    };
    let list = json!({"type":"list"});
    let view = call("main", list.clone()).unwrap();
    assert_eq!(view["items"][0]["worktreeId"], ID);
    assert!(!view.to_string().contains("previous-checkout"));
    assert!(call("detached", list.clone()).is_err());
    assert!(call("main", json!({"type":"list","after":"foreign"})).is_err());
    assert!(
        call(
            "main",
            json!({"type":"inspect","worktreeId":ID,"repoRoot":"other"})
        )
        .is_err()
    );
    assert!(call("main",json!({"type":"apply","worktreeId":ID,"review":"other","decision":"remove","confirmed":false})).is_err());
    svc.on_vault_locked(now_ms()).unwrap();
    svc.on_vault_unlocked();
    assert!(call("main", list).is_err());
}

#[path = "hosted.rs"]
mod hosted;
