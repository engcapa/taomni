use super::*;
use crate::{
    orchestration::{
        contract::{
            CreateRunParams, CreateTaskParams, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
            OrchestrationResponse, PrincipalRole,
        },
        scheduler::store_err,
        service::OrchestrationService,
        store::now_ms,
    },
    viewer::ScopedRoot,
};
use rusqlite::params;
use serde_json::json;
use std::{
    ffi::CString,
    fs,
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, symlink},
    },
    path::PathBuf,
};

struct Fixture {
    _dir: tempfile::TempDir,
    base: PathBuf,
    root: PathBuf,
    service: OrchestrationService,
    human: AuthenticatedPrincipal,
    worker: AuthenticatedPrincipal,
    run: String,
    task: String,
    dispatch: String,
}

fn approved_list_plan(
    store: &mut OrchestrationStore,
    now: i64,
) -> Result<(String, String), OrchestrationError> {
    let scope = ["worktree:read".into(), LIST.into()];
    let (run, task, _) = store.create_scoped_plan(
        "desktop-human",
        &CreateRunParams {
            project_id: "directory-fixture".into(),
            base_ref: "main".into(),
            objective: "List sample names".into(),
            lead_agent: "Claude Code".into(),
            policy_ref: None,
        },
        &scope[1..],
        now,
    )?;
    store.approve_or_cancel_plan(
        &run,
        "desktop-human",
        "approve",
        None,
        None,
        Some(&scope),
        now,
    )?;
    Ok((run, task))
}

impl Fixture {
    fn new() -> Self {
        Self::with_action(ACTION)
    }
    fn with_action(action: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let root = base.join("worktree");
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::write(root.join("docs/artifact.bin"), b"fixture-sensitive-body").unwrap();
        let service = OrchestrationService::open_in_memory("fs-stat").unwrap();
        let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let (run,task,dispatch,epoch)=service.commit(|s|{
            let (run,task) = if action == LIST {
                approved_list_plan(s,now_ms())?
            } else {
                let (run,_)=s.create_run("human",&CreateRunParams {
                    project_id:root.to_string_lossy().into_owned(),
                    base_ref:"main".into(),objective:"Inspect one file".into(),lead_agent:"Claude Code".into(),policy_ref:None,
                },now_ms())?;
                let (task,_,_)=s.create_task(&CreateTaskParams {
                    run_id:run.clone(),title:"File metadata".into(),agent_id:"Claude Code".into(),
                    parent_task_id:None,depends_on:vec![],spec:json!({}),requested_scope:vec!["worktree:read".into(),action.into()],branch:None,
                },now_ms())?;
                (run,task)
            };
            let claim=s.claim_next(now_ms())?.unwrap();
            s.mark_dispatch_active(&claim.dispatch_id,now_ms())?;
            s.conn.execute("INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at) VALUES('fs-wt',?1,?2,?3,?3,'taomni/file-stat','0123456789abcdef0123456789abcdef01234567',?4,?5)",
                params![run,task,root.to_str().unwrap(),claim.dispatch_id,now_ms()]).map_err(|e|store_err("file stat fixture",e))?;
            Ok((run,task,claim.dispatch_id,claim.epoch))
        }).unwrap();
        let worker = AuthenticatedPrincipal {
            subject: "worker-fs-stat".into(),
            role: PrincipalRole::Worker,
            channel: "local-ipc".into(),
            device_id: None,
            run_id: Some(run.clone()),
            dispatch_id: Some(dispatch.clone()),
            epoch: Some(u64::try_from(epoch).unwrap()),
            audience: "cli".into(),
            authenticated_at_ms: now_ms(),
        };
        Self {
            _dir: dir,
            base,
            root,
            service,
            human,
            worker,
            run,
            task,
            dispatch,
        }
    }
    fn call(&self, actor: &AuthenticatedPrincipal, id: &str, args: Value) -> OrchestrationResponse {
        self.service.execute(
            actor,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: id.into(),
                command: "domain.execute".into(),
                params: args,
            },
        )
    }
    fn args(path: &str) -> Value {
        json!({"action":ACTION,"path":path})
    }
    fn human_args(&self) -> Value {
        json!({"action":ACTION,"path":"docs/artifact.bin","runId":self.run,"taskId":self.task,"dispatchId":self.dispatch})
    }
    fn scoped(&self, scopes: &str) {
        self.service
            .commit(|s| {
                s.conn
                    .execute(
                        "UPDATE grants SET actions_json=?1 WHERE dispatch_id=?2",
                        params![scopes, self.dispatch],
                    )
                    .map_err(|e| store_err("narrow fixture scope", e))?;
                Ok(())
            })
            .unwrap()
    }
}

#[test]
fn file_stat_returns_live_metadata_not_contents_and_requires_current_exact_scope() {
    let f = Fixture::new();
    let file = f.root.join("docs/artifact.bin");
    let metadata = fs::metadata(&file).unwrap();
    let args = Fixture::args("docs/artifact.bin");
    let result = f.call(&f.worker, "worker", args.clone());
    assert!(result.ok, "{result:?}");
    assert_eq!(
        result.result.unwrap(),
        json!({
            "action":ACTION,"runId":f.run,"taskId":f.task,"dispatchId":f.dispatch,
            "kind":"regular-file","sizeBytes":metadata.len().to_string(),
            "modifiedAtUnixMs":(i128::from(metadata.mtime())*1000+i128::from(metadata.mtime_nsec())/1_000_000).to_string(),
        })
    );
    assert!(
        !f.call(&f.worker, "worker", args.clone()).ok,
        "data-bearing read is not replayable"
    );
    let human = f.call(&f.human, "human", f.human_args());
    assert!(human.ok, "{human:?}");
    assert!(!f.call(&f.human, "missing-target", args.clone()).ok);
    let mut other = f.human.clone();
    other.channel = "desktop:detached".into();
    assert!(!f.call(&other, "detached", f.human_args()).ok);
    assert!(
        !f.call(
            &f.worker,
            "wrong-target",
            json!({"action":ACTION,"path":"docs/artifact.bin","dispatchId":"other"})
        )
        .ok
    );
    assert!(
        !f.call(
            &f.worker,
            "root-override",
            json!({"action":ACTION,"path":"docs/artifact.bin","repoRoot":f.root})
        )
        .ok
    );

    // A real on-disk update requires a fresh read and returns new size.
    fs::write(&file, b"replacement content longer than original").unwrap();
    let read = f.call(&f.worker, "fresh", args.clone());
    assert!(read.ok, "{read:?}");
    assert_eq!(
        read.result.unwrap()["sizeBytes"],
        fs::metadata(file).unwrap().len().to_string()
    );

    for (index, scope) in [r#"["fs.stat"]"#, r#"["worktree:read"]"#]
        .into_iter()
        .enumerate()
    {
        f.scoped(scope);
        assert!(
            !f.call(&f.worker, &format!("missing-worker-{index}"), args.clone())
                .ok
        );
        assert!(
            !f.call(&f.human, &format!("missing-human-{index}"), f.human_args())
                .ok
        );
    }
    f.scoped(r#"["fs.stat","worktree:read"]"#);

    f.service.commit(|s| {
        let payload: String=s.conn.query_row("SELECT projection_json FROM events WHERE event_type='fs.stat_read' ORDER BY seq DESC LIMIT 1",[],|r|r.get(0))
            .map_err(|e|store_err("inspect fs.stat audit",e))?;
        assert!(!payload.contains("artifact.bin") && !payload.contains("sizeBytes") && !payload.contains("fixture-sensitive-body"));
        let receipt:String=s.conn.query_row("SELECT receipt_json FROM idempotency_keys WHERE request_id='worker' AND command='domain.execute'",[],|r|r.get(0))
            .map_err(|e|store_err("inspect fs.stat replay fence",e))?;
        let receipt:Value=serde_json::from_str(&receipt).unwrap();
        assert!(receipt["result"].is_null());
        assert!(receipt["domainReplayBinding"].is_string());
        s.conn.execute("UPDATE worktrees SET quarantined=1 WHERE owner_dispatch_id=?1",[&f.dispatch]).unwrap();
        Ok(())
    }).unwrap();
    assert!(!f.call(&f.worker, "quarantine", args.clone()).ok);
    assert!(!f.call(&f.human, "human-quarantine", f.human_args()).ok);

    f.service
        .commit(|s| {
            s.conn
                .execute(
                    "UPDATE worktrees SET quarantined=0 WHERE owner_dispatch_id=?1",
                    [&f.dispatch],
                )
                .unwrap();
            s.conn
                .execute("UPDATE runs SET state='frozen' WHERE id=?1", [&f.run])
                .unwrap();
            Ok(())
        })
        .unwrap();
    assert!(!f.call(&f.worker, "frozen", args.clone()).ok);
    assert!(!f.call(&f.human, "human-frozen", f.human_args()).ok);
    let expiry = f
        .service
        .commit(|s| {
            s.conn
                .execute("UPDATE runs SET state='active' WHERE id=?1", [&f.run])
                .unwrap();
            let expiry: i64 = s
                .conn
                .query_row(
                    "SELECT expires_at FROM grants WHERE dispatch_id=?1",
                    [&f.dispatch],
                    |r| r.get(0),
                )
                .unwrap();
            s.conn
                .execute(
                    "UPDATE grants SET expires_at=?1 WHERE dispatch_id=?2",
                    params![now_ms() - 1, f.dispatch],
                )
                .unwrap();
            Ok(expiry)
        })
        .unwrap();
    assert!(!f.call(&f.worker, "expired", args.clone()).ok);
    assert!(!f.call(&f.human, "human-expired", f.human_args()).ok);
    f.service
        .commit(|s| {
            s.conn
                .execute(
                    "UPDATE grants SET expires_at=?1 WHERE dispatch_id=?2",
                    params![expiry, f.dispatch],
                )
                .unwrap();
            s.conn
                .execute(
                    "UPDATE grants SET revoked_at=?1 WHERE dispatch_id=?2",
                    params![now_ms(), f.dispatch],
                )
                .unwrap();
            Ok(())
        })
        .unwrap();
    assert!(!f.call(&f.worker, "revoked", args).ok);
    assert!(!f.call(&f.human, "human-revoked", f.human_args()).ok);

    let locked = Fixture::new();
    locked.service.on_vault_locked(now_ms()).unwrap();
    assert!(
        !locked
            .call(&locked.worker, "locked", Fixture::args("docs/artifact.bin"))
            .ok
    );
    assert!(
        !locked
            .call(&locked.human, "human-locked", locked.human_args())
            .ok
    );
}

#[test]
fn file_stat_rejects_escape_hidden_linked_and_nonregular_leaf_and_root_replacement() {
    let f = Fixture::new();
    let outside = f.base.join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("private.bin"), b"outside bytes").unwrap();
    fs::create_dir_all(f.root.join(".private")).unwrap();
    fs::write(f.root.join(".private/key.bin"), b"excluded").unwrap();
    symlink(outside.join("private.bin"), f.root.join("link")).unwrap();
    symlink(&outside, f.root.join("linked-dir")).unwrap();
    fs::hard_link(outside.join("private.bin"), f.root.join("hard")).unwrap();
    let fifo = CString::new(f.root.join("pipe").as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    for (index, path) in [
        "",
        "/etc/passwd",
        "../outside/private.bin",
        "docs/../hard",
        "docs//artifact.bin",
        "./docs/artifact.bin",
        "docs/artifact.bin/",
        "docs\\artifact.bin",
        "docs/artifact.bin\0",
        ".private/key.bin",
        ".git",
        "link",
        "linked-dir/private.bin",
        "hard",
        "pipe",
        "docs",
        "missing.bin",
    ]
    .into_iter()
    .enumerate()
    {
        let result = f.call(&f.worker, &format!("denied-{index}"), Fixture::args(path));
        assert!(!result.ok, "unexpected read for {path:?}: {result:?}");
        assert!(!result.error.unwrap().message_key.contains("private.bin"));
    }
    fs::rename(&f.root, f.base.join("old-root")).unwrap();
    symlink(&outside, &f.root).unwrap();
    assert!(
        !f.call(&f.worker, "root-link", Fixture::args("private.bin"))
            .ok
    );
}

#[test]
fn file_stat_named_source_recheck_rejects_replaced_leaf_or_parent() {
    let f = Fixture::new();
    let root = ScopedRoot::new_exact_unix(&f.root).unwrap();
    let (parent, leaf) = root.pin_parent_exact_unix("docs/artifact.bin").unwrap();
    let stat = parent.stat_regular_leaf_exact_unix(&leaf).unwrap();
    assert!(super::unix::verify_named(&root, &parent, &leaf, &stat).is_ok());
    fs::rename(
        f.root.join("docs/artifact.bin"),
        f.root.join("docs/original.bin"),
    )
    .unwrap();
    fs::write(f.root.join("docs/artifact.bin"), b"replacement").unwrap();
    assert!(super::unix::verify_named(&root, &parent, &leaf, &stat).is_err());
    let fresh = parent.stat_regular_leaf_exact_unix(&leaf).unwrap();
    fs::rename(f.root.join("docs"), f.root.join("old-docs")).unwrap();
    fs::create_dir(f.root.join("docs")).unwrap();
    fs::write(f.root.join("docs/artifact.bin"), b"replacement").unwrap();
    assert!(super::unix::verify_named(&root, &parent, &leaf, &fresh).is_err());
}

#[path = "file_list_tests.rs"]
mod listing;

#[test]
fn file_stat_plan_scope_requires_explicit_main_request_and_approval() {
    verify_explicit_plan(ACTION);
}

fn verify_explicit_plan(action: &str) {
    let svc = OrchestrationService::open_in_memory("fs-stat-plan").unwrap();
    let main = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let detached = AuthenticatedPrincipal::desktop_human("detached", now_ms());
    let execute = |actor: &AuthenticatedPrincipal, id: &str, command: &str, params: Value| {
        svc.execute(
            actor,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: id.to_owned(),
                command: command.to_owned(),
                params,
            },
        )
    };
    let input = json!({"projectId":"fs-stat-fixture","baseRef":"main","objective":"Inspect metadata","leadAgent":"Codex","requestedScope":["worktree:read",action]});
    assert!(!execute(&detached, "detached-request", "run.plan", input.clone()).ok);
    let plan = execute(&main, "plan", "run.plan", input);
    assert!(plan.ok, "{plan:?}");
    let run = plan.result.unwrap()["runId"].as_str().unwrap().to_owned();
    assert!(!execute(&main, "implicit", "run.approve", json!({"runId":run})).ok);
    let approved = json!({"runId":run,"approvedScope":["worktree:read",action]});
    assert!(
        !execute(
            &detached,
            "detached-approval",
            "run.approve",
            approved.clone()
        )
        .ok
    );
    assert!(svc.commit(|s| s.claim_next(now_ms())).unwrap().is_none());
    let response = execute(&main, "approval", "run.approve", approved);
    assert!(response.ok, "{response:?}");
    let receipt = response.result.unwrap();
    assert_eq!(receipt["affectedTasks"], 3);
    assert_eq!(receipt.get("directoryApproved").is_some(), action == LIST);
    if action == LIST {
        assert_eq!(receipt["directoryApproved"], true);
    }
    let claimed = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| {
        let granted: String = s
            .conn
            .query_row(
                "SELECT actions_json FROM grants WHERE dispatch_id=?1",
                [&claimed.dispatch_id],
                |r| r.get(0),
            )
            .unwrap();
        let granted: Vec<String> = serde_json::from_str(&granted).unwrap();
        assert!(granted.contains(&action.to_owned()));
        let other = if action == ACTION { LIST } else { ACTION };
        assert!(!granted.contains(&other.to_owned()));
        assert!(granted.contains(&"worktree:read".to_owned()));
        assert!(!granted.contains(&"worktree:write".to_owned()));
        Ok(())
    })
    .unwrap();
}

#[test]
fn file_stat_release_rechecks_selected_authority_after_result_generation() {
    let f = Fixture::new();
    let human_args = f.human_args();
    let worker_args = Fixture::args("docs/artifact.bin");
    let human_result = f
        .call(&f.human, "human-release", human_args.clone())
        .result
        .unwrap();
    let worker_result = f
        .call(&f.worker, "worker-release", worker_args.clone())
        .result
        .unwrap();
    let epoch = f.service.vault_epoch();
    // This is the real service's post-commit release guard, exercised with the
    // previously generated response and a deterministic authorization change.
    f.service
        .commit(|store| {
            verify_release(store, &f.human, &human_args, &human_result, epoch, now_ms())?;
            verify_release(
                store,
                &f.worker,
                &worker_args,
                &worker_result,
                epoch,
                now_ms(),
            )?;
            let mut wrong = human_result.clone();
            wrong["dispatchId"] = json!("foreign");
            assert!(verify_release(store, &f.human, &human_args, &wrong, epoch, now_ms()).is_err());
            store
                .conn
                .execute(
                    "UPDATE grants SET actions_json='[\"fs.stat\"]' WHERE dispatch_id=?1",
                    [&f.dispatch],
                )
                .unwrap();
            assert!(
                verify_release(store, &f.human, &human_args, &human_result, epoch, now_ms())
                    .is_err()
            );
            assert!(
                verify_release(
                    store,
                    &f.worker,
                    &worker_args,
                    &worker_result,
                    epoch,
                    now_ms()
                )
                .is_err()
            );
            Ok(())
        })
        .unwrap();
}
