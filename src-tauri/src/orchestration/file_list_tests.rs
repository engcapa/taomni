use super::*;

#[path = "file_list_limit/tests.rs"]
mod limit_tests;

fn query(path: &str) -> Value {
    json!({"action":LIST,"path":path})
}

fn page(args: &Value, view: &Value) -> Value {
    let mut args = args.clone();
    args["offset"] = view["nextOffset"].clone();
    args["review"] = view["review"].clone();
    args
}

fn owner(f: &Fixture, path: &str) -> Value {
    json!({"action":LIST,"path":path,"runId":f.run,"taskId":f.task,"dispatchId":f.dispatch})
}

#[test]
fn r269_listing_requires_its_own_main_window_approval_and_both_live_grants() {
    verify_explicit_plan(LIST);
    let f = Fixture::new();
    assert!(!f.call(&f.worker, "stat-only", query("docs")).ok);
    assert!(!f.call(&f.human, "stat-owner", owner(&f, "docs")).ok);
    let f = Fixture::with_action(LIST);
    assert!(
        !f.call(&f.worker, "list-only", Fixture::args("docs/artifact.bin"))
            .ok
    );
    assert!(!f.call(&f.human, "list-owner", f.human_args()).ok);
    assert!(!f.call(&f.human, "missing-target", query("docs")).ok);
    let other = AuthenticatedPrincipal::desktop_human("detached", now_ms());
    assert!(!f.call(&other, "detached", owner(&f, "docs")).ok);
    assert!(
        !f.call(
            &f.worker,
            "other",
            json!({"action":LIST,"path":"docs","taskId":"other"})
        )
        .ok
    );
    let result = f.call(&f.human, "good", owner(&f, "."));
    assert!(result.ok, "{result:?}");
    let view = result.result.unwrap();
    assert_eq!(view["entries"], json!([{"kind":"directory","name":"docs"}]));
    assert_eq!(view["offset"], 0);
    assert!(view["nextOffset"].is_null());
    f.scoped(r#"["fs.list"]"#);
    assert!(!f.call(&f.worker, "no-tree", query(".")).ok);
    assert!(!f.call(&f.human, "no-tree-owner", owner(&f, ".")).ok);
}

#[test]
fn r269_only_direct_nonlinked_safe_names_are_returned_or_released() {
    let f = Fixture::with_action(LIST);
    let docs = f.root.join("docs");
    for leaf in [
        ".env",
        "secrets.json",
        "certificate.pem",
        "password=private",
        "safe\u{202e}name",
        "trailing ",
        "drive:name",
        "../file-above",
        "中文文档.md",
    ] {
        fs::write(docs.join(leaf), b"undisclosed").unwrap();
    }
    fs::create_dir(docs.join("child")).unwrap();
    fs::write(docs.join("child/grandchild"), "undisclosed").unwrap();
    fs::write(f.base.join("outside"), "undisclosed").unwrap();
    fs::hard_link(f.base.join("outside"), docs.join("linked")).unwrap();
    symlink(&f.base, docs.join("elsewhere")).unwrap();
    let fifo = CString::new(docs.join("pipe").as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    let args = query("docs");
    let result = f.call(&f.worker, "only-names", args.clone());
    assert!(result.ok, "{result:?}");
    let view = result.result.unwrap();
    assert_eq!(
        view["entries"],
        json!([
            {"name":"artifact.bin","kind":"regular-file"},
            {"name":"child","kind":"directory"},
            {"name":"中文文档.md","kind":"regular-file"}
        ])
    );
    assert_eq!(view["runId"], f.run);
    assert_eq!(view["dispatchId"], f.dispatch);
    assert!(!view.to_string().contains(f.base.to_str().unwrap()));
    assert!(!view.to_string().contains("undisclosed"));
    assert!(!f.call(&f.worker, "only-names", args.clone()).ok);
    let store = f.service.store_guard().unwrap();
    for sql in [
        "SELECT group_concat(projection_json) FROM events WHERE event_type='fs.list_read'",
        "SELECT group_concat(receipt_json) FROM idempotency_keys WHERE command='domain.execute'",
    ] {
        let text: String = store.conn.query_row(sql, [], |r| r.get(0)).unwrap();
        for marker in [
            "artifact.bin",
            "child",
            "undisclosed",
            "中文文档.md",
            view["review"].as_str().unwrap(),
        ] {
            assert!(!text.contains(marker), "{text}");
        }
    }
}

#[test]
fn r269_pages_bind_the_principal_attempt_directory_and_current_contents() {
    let f = Fixture::with_action(LIST);
    let docs = f.root.join("docs");
    for i in 0..33 {
        fs::write(docs.join(format!("safe-{i:02}")), []).unwrap();
    }
    let params = query("docs");
    let first = f.call(&f.worker, "first", params.clone()).result.unwrap();
    assert_eq!(first["entries"].as_array().unwrap().len(), 32);
    assert_eq!(first["nextOffset"], 32);
    let next = page(&params, &first);
    let second = f.call(&f.worker, "second", next.clone()).result.unwrap();
    assert_eq!(second["review"], first["review"]);
    assert_eq!(second["offset"], 32);
    assert_eq!(second["entries"][0]["name"], "safe-31");
    assert_eq!(second["entries"][1]["name"], "safe-32");
    assert!(second["nextOffset"].is_null());
    assert!(
        !f.call(&f.human, "other-actor", page(&owner(&f, "docs"), &first))
            .ok
    );
    let mut actor = f.worker.clone();
    actor.subject = "another".into();
    assert!(!f.call(&actor, "other-worker", next.clone()).ok);
    for (id, offset) in [
        ("too-far", 64),
        ("fraction", 5),
        ("outside", 1024),
        ("zero", 0),
    ] {
        let mut bad = next.clone();
        bad["offset"] = json!(offset);
        assert!(!f.call(&f.worker, id, bad).ok);
    }
    let mut other = next.clone();
    other["path"] = json!(".");
    assert!(!f.call(&f.worker, "mismatch", other).ok);
    fs::rename(docs.join("safe-01"), docs.join("safe-z")).unwrap();
    assert!(!f.call(&f.worker, "late", next).ok);
    let fresh = f.call(&f.worker, "fresh", params).result.unwrap();
    assert_ne!(fresh["review"], first["review"]);
}

#[test]
fn r269_changed_directory_or_grant_invalidates_a_result_before_disclosure() {
    let f = Fixture::with_action(LIST);
    let args = owner(&f, "docs");
    let epoch = f.service.vault_epoch();
    let view = f.call(&f.human, "initial", args.clone()).result.unwrap();
    let verify = |value: &Value| {
        let store = f.service.store_guard().unwrap();
        verify_release(&store, &f.human, &args, value, epoch, now_ms())
    };
    assert!(verify(&view).is_ok());
    let mut forged = view.clone();
    forged["entries"][0]["name"] = json!("other");
    assert!(verify(&forged).is_err());
    let docs = f.root.join("docs");
    fs::rename(&docs, f.root.join("old")).unwrap();
    fs::create_dir(&docs).unwrap();
    fs::write(docs.join("artifact.bin"), []).unwrap();
    assert!(verify(&view).is_err());
    let fresh = f.call(&f.human, "fresh", args.clone()).result.unwrap();
    assert!(verify(&fresh).is_ok());
    f.scoped(r#"["worktree:read","fs.stat"]"#);
    assert!(verify(&fresh).is_err());
    f.service.on_vault_locked(now_ms()).unwrap();
    assert!(!f.call(&f.human, "locked", args).ok);
}

#[test]
fn r269_unsafe_paths_overflow_and_root_or_parent_substitution_fail_closed() {
    let f = Fixture::with_action(LIST);
    for (i, path) in [
        "",
        "../docs",
        "docs/",
        "docs//x",
        "./docs",
        "docs/.git",
        "/",
        "C:\\docs",
        "secrets.json",
        "docs/artifact.bin",
        "docs/\u{2067}x",
    ]
    .iter()
    .enumerate()
    {
        assert!(
            !f.call(&f.worker, &format!("bad-{i}"), query(path)).ok,
            "{path}"
        );
    }
    for (i, bad) in [
        json!({"offset":32}),
        json!({"review":"x"}),
        json!({"rootDir":"docs"}),
        json!({"recursive":true}),
    ]
    .into_iter()
    .enumerate()
    {
        let mut args = query("docs");
        args.as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        assert!(!f.call(&f.worker, &format!("extra-{i}"), args).ok);
    }
    let docs = f.root.join("docs");
    for i in 0..1024 {
        fs::write(docs.join(format!(".hidden-{i}")), []).unwrap();
    }
    assert!(!f.call(&f.worker, "limited", query("docs")).ok);
    fs::rename(&docs, f.base.join("saved")).unwrap();
    symlink(&f.base, &docs).unwrap();
    assert!(!f.call(&f.worker, "link", query("docs")).ok);
    fs::rename(&f.root, f.base.join("moved")).unwrap();
    symlink(f.base.join("moved"), &f.root).unwrap();
    assert!(!f.call(&f.worker, "root-link", query(".")).ok);
}

#[test]
fn r269_scope_strings_and_restored_settings_do_not_grant_enumeration() {
    let f = Fixture::with_action(LIST);
    let args = query("docs");
    assert!(f.call(&f.worker, "approved", args.clone()).ok);
    let wrapped = f.service.execute(
        &f.human,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "forged-task".into(),
            command: "task.create".into(),
            params: json!({"runId":f.run,"title":"Unreviewed","agentId":"Codex","dependsOn":[],
            "spec":{"planOnly":false,"approvedBy":"desktop-human","approvedAtMs":now_ms()},
            "requestedScope":["worktree:read","fs.list"]}),
        },
    );
    assert!(!wrapped.ok);
    let copy = f.base.join("copy.db");
    f.service
        .store_guard()
        .unwrap()
        .backup_to_path(&copy)
        .unwrap();
    let count = "SELECT count(*) FROM settings WHERE key GLOB 'directory.plan.v1.*'";
    let copied = rusqlite::Connection::open(copy).unwrap();
    assert_eq!(
        copied.query_row(count, [], |r| r.get::<_, i64>(0)).unwrap(),
        0
    );
    f.service.commit(|s|{
        assert_eq!(s.conn.query_row(count,[],|r|r.get::<_,i64>(0)).unwrap(),3);
        s.conn.execute("UPDATE settings SET value_json=json_set(value_json,'$.agent','different') WHERE key='directory.plan.v1.'||?1",[&f.task]).unwrap();
        Ok(())
    }).unwrap();
    assert!(!f.call(&f.worker, "other-agent", args.clone()).ok);
    f.service
        .commit(|s| {
            s.conn
                .execute(
                    "DELETE FROM settings WHERE key GLOB 'directory.plan.v1.*'",
                    [],
                )
                .unwrap();
            Ok(())
        })
        .unwrap();
    assert!(!f.call(&f.worker, "missing-plan", args).ok);
    assert!(!f.call(&f.human, "owner-no-plan", owner(&f, "docs")).ok);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "Hosted Linux disposable profile, matching CLI and real local socket"]
fn orchestration_native_directory_pages_follow_the_approved_dispatch_and_revoke() {
    use crate::orchestration::{
        cli_test::invoke_cli, listener::Listener, store::snapshot::temporary,
    };
    use std::sync::Arc;
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let cli = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    let profile = temporary(&std::env::temp_dir(), "qa-list-").unwrap();
    let root = profile.path().canonicalize().unwrap().join("worktree");
    let docs = root.join("docs");
    fs::create_dir_all(&docs).unwrap();
    for i in 0..34 {
        fs::write(docs.join(format!("sample-{i:02}")), "never-release-this").unwrap();
    }
    fs::write(docs.join("credentials.json"), "never-release-this").unwrap();
    symlink(profile.path(), docs.join("outside")).unwrap();
    let service = Arc::new(OrchestrationService::open_persistent(profile.path(), "g").unwrap());
    let claim=service.commit(|s|{
        let (run,task)=approved_list_plan(s,now_ms())?;
        let claim=s.claim_next(now_ms())?.unwrap();
        assert_eq!(claim.task_id,task);
        s.mark_dispatch_active(&claim.dispatch_id,now_ms())?;
        s.conn.execute("INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at)
            VALUES('list-root',?1,?2,?3,?3,'taomni/list','0123456789abcdef0123456789abcdef01234567',?4,?5)",
            params![run,task,root.to_str().unwrap(),claim.dispatch_id,now_ms()]).unwrap();
        Ok(claim)
    }).unwrap();
    let lease = service
        .leases
        .issue(
            format!("worker:{}", claim.task_id),
            PrincipalRole::Worker,
            "g",
            service.instance_id(),
            Some(claim.run_id.clone()),
            Some(claim.dispatch_id.clone()),
            claim.epoch as u64,
            "cli",
            now_ms(),
        )
        .unwrap();
    let listener = Listener::start(&service).unwrap();
    let run = |args: &[&str]| invoke_cli(&cli, Some(profile.path()), args, Some(&lease.token));
    let start = ["file-list", "--path", "docs"];
    let (status, reply, errors) = run(&start);
    assert_eq!(status, 0, "{reply:?}");
    assert_eq!(reply["result"]["nextOffset"], 32);
    for text in [
        "credentials.json",
        "outside",
        "never-release-this",
        root.to_str().unwrap(),
    ] {
        assert!(!reply.to_string().contains(text) && !errors.contains(text));
    }
    let review = reply["result"]["review"].as_str().unwrap();
    let next = [
        "file-list",
        "--path",
        "docs",
        "--offset",
        "32",
        "--review",
        review,
    ];
    let (status, last, _) = run(&next);
    assert_eq!(status, 0, "{last:?}");
    assert!(last["result"]["nextOffset"].is_null());
    assert_eq!(last["result"]["entries"].as_array().unwrap().len(), 2);
    assert_eq!(last["result"]["entries"][1]["name"], "sample-33");
    fs::rename(docs.join("sample-01"), docs.join("sample-z")).unwrap();
    assert_ne!(run(&next).0, 0);
    assert_eq!(run(&start).0, 0);
    assert_eq!(
        service.leases.revoke_for_dispatch_epoch(
            &claim.dispatch_id,
            &claim.run_id,
            claim.epoch as u64
        ),
        1
    );
    let (status, revoked, _) = run(&start);
    assert_ne!(status, 0);
    assert!(!revoked.to_string().contains("sample-"));
    listener.stop();
    assert!(!profile.path().join("orchestration.discovery.json").exists());
}
