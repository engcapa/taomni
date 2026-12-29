//! The setup uses disposable metadata and the production plan-scope and
//! dispatch authorizers. No executable, checkout, network or provider.
use super::*;
use crate::orchestration::contract::OrchestrationResponse;
use listing::ACTION;

struct Pending {
    dir: tempfile::TempDir,
    repo: PathBuf,
    tree: PathBuf,
    service: Arc<OrchestrationService>,
    run: String,
    task: String,
}

impl Pending {
    fn new() -> Self {
        let (dir, repo, tree) = Fixture::metadata();
        let service = Arc::new(OrchestrationService::open_in_memory("g").unwrap());
        let (run,task)=service.commit(|s|{
            let input=CreateRunParams {
                project_id:repo.to_str().unwrap().to_string(),base_ref:"main".into(),
                objective:"branch names".into(),lead_agent:"Claude Code".into(),policy_ref:None,
            };
            let (run,_)=s.create_run("desktop-human",&input,now_ms())?;
            // Preexisting immutable host pin. Never invoke Git to manufacture it.
            s.conn.execute("UPDATE runs SET pinned_repo_root=?2,pinned_base_commit=?3 WHERE id=?1",
                params![run,input.project_id,BASE]).unwrap();
            let (task,_,_)=s.create_task(&CreateTaskParams{
                run_id:run.clone(),title:"read names".into(),agent_id:input.lead_agent.clone(),
                parent_task_id:None,depends_on:vec![],branch:None,
                requested_scope:vec!["worktree:read".into(), ACTION.into()],
                spec:json!({"planOnly":true,"projectId":input.project_id,"baseRef":"main","pinnedBaseCommit":BASE})
            },now_ms())?;
            listing::pin_plan(s,"desktop-human",&input,&[ACTION.into()],&run,&task)?;
            Ok((run,task))
        }).unwrap();
        Self {
            dir,
            repo,
            tree,
            service,
            run,
            task,
        }
    }

    fn allow(&self, actions: Option<&[String]>) -> Result<(), OrchestrationError> {
        self.service.commit(|s| {
            let now = now_ms();
            s.approve_requested_scope(&self.run, std::slice::from_ref(&self.task), actions, now)?;
            s.conn
                .execute(
                    "UPDATE tasks SET spec_json=json_set(spec_json,'$.planOnly',json('false'),
                '$.approvedBy','desktop-human','$.approvedAtMs',?2) WHERE id=?1",
                    params![self.task, now],
                )
                .unwrap();
            Ok(())
        })
    }

    fn activate(self) -> Fixture {
        self.allow(Some(&["worktree:read".into(), ACTION.into()]))
            .unwrap();
        let claim = self
            .service
            .commit(|s| {
                let claim = s.claim_next(now_ms())?.unwrap();
                s.mark_dispatch_active(&claim.dispatch_id, now_ms())?;
                Ok(claim)
            })
            .unwrap();
        let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let worker = AuthenticatedPrincipal {
            subject: "worker".to_owned(),
            role: PrincipalRole::Worker,
            channel: "local-ipc".into(),
            device_id: None,
            run_id: Some(self.run.clone()),
            dispatch_id: Some(claim.dispatch_id.clone()),
            epoch: Some(claim.epoch as u64),
            audience: "cli".into(),
            authenticated_at_ms: now_ms(),
        };
        let f = Fixture {
            _dir: self.dir,
            service: self.service,
            human,
            worker,
            run: self.run,
            task: self.task,
            dispatch: claim.dispatch_id,
            repo: self.repo,
            tree: self.tree,
        };
        f.register(BRANCH, BASE);
        f
    }
}

fn params(f: &Fixture) -> Value {
    json!({"action":ACTION,"runId":f.run,"taskId":f.task,"dispatchId":f.dispatch,"confirmed":true})
}

fn send(f: &Fixture, request: Value) -> OrchestrationResponse {
    f.call(&f.human, &uuid::Uuid::new_v4().to_string(), request)
}

fn read(f: &Fixture) -> Value {
    let response = send(f, params(f));
    assert!(response.ok, "{response:?}");
    response.result.unwrap()
}

fn branch(f: &Fixture, name: &str, oid: &str) {
    let path = f.repo.join(".git/refs/heads").join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("{oid}\n")).unwrap();
}

fn pack(f: &Fixture, data: &str) {
    fs::write(f.repo.join(".git/packed-refs"), data).unwrap();
}

fn many(f: &Fixture) {
    pack(
        f,
        &(0..18)
            .map(|n| format!("{HEAD} refs/heads/z-{n:02}\n"))
            .collect::<String>(),
    );
}

#[test]
fn r371_existing_branch_authority_cannot_disclose_siblings_without_exact_personal_approval() {
    let f = Fixture::fake_metadata();
    assert!(
        f.call(&f.worker, "current", json!({"action":"git.branch"}))
            .ok
    );
    assert!(!send(&f, params(&f)).ok);
    let pending = Pending::new();
    assert!(pending.allow(None).is_err());
    assert!(pending.allow(Some(&["worktree:read".into()])).is_err());
    assert!(
        pending
            .allow(Some(&[
                "worktree:read".into(),
                "worktree:write".into(),
                ACTION.into()
            ]))
            .is_err()
    );
    let f = pending.activate();
    let req = params(&f);
    assert!(!f.call(&f.worker, "worker", req.clone()).ok);
    let detached = AuthenticatedPrincipal::desktop_human("detached", now_ms());
    assert!(!f.call(&detached, "detached", req.clone()).ok);
    let mut wrong = f.human.clone();
    wrong.audience = "cli".into();
    assert!(!f.call(&wrong, "audience", req.clone()).ok);
    for (name, value) in [
        ("confirmed", json!(false)),
        ("dispatchId", json!("other")),
        ("taskId", json!("other")),
        ("runId", json!("other")),
        ("ref", json!("refs/heads/main")),
        ("rootDir", json!("/")),
        ("repoRoot", json!(f.repo)),
        ("branch", json!("other")),
        ("output", json!("raw")),
    ] {
        let mut bad = req.clone();
        bad[name] = value;
        assert!(!send(&f, bad).ok, "{name}");
    }
    assert_eq!(read(&f)["entries"], json!([{"name":BRANCH,"current":true}]));
}

#[test]
fn r371_loose_overrides_packed_without_exposing_remote_tags_other_attempts_or_secrets() {
    let f = Pending::new().activate();
    branch(&f, "feature/quality.v1", HEAD);
    branch(&f, "stable", HEAD);
    branch(&f, "taomni/attempt/private-work", HEAD);
    branch(&f, "credentials", HEAD);
    branch(&f, "feature/api.key", HEAD);
    branch(&f, "preview/ghp_123456789abc", HEAD);
    branch(&f, "中文名称", HEAD);
    pack(
        &f,
        &format!(
            "# pack-refs with: peeled fully-peeled sorted \n{BASE} refs/heads/main\n{BASE} refs/heads/stable\n{HEAD} refs/heads/{BRANCH}\n{BASE} refs/heads/secret/login\n{BASE} refs/remotes/remote-private/main\n{BASE} refs/tags/hidden\n^{HEAD}\n"
        ),
    );
    let req = params(&f);
    let response = f.call(&f.human, "first", req.clone());
    assert!(response.ok, "{response:?}");
    let view = response.result.unwrap();
    assert_eq!(
        view["entries"],
        json!([
            {"name":"feature/quality.v1","current":false},{"name":"main","current":false},
            {"name":"stable","current":false},{"name":BRANCH,"current":true}
        ])
    );
    assert_eq!(view["total"], 4);
    assert!(view["next"].is_null());
    for hidden in [
        BASE,
        HEAD,
        "private-work",
        "secret",
        "ghp",
        "credentials",
        "hidden",
        "remote-private",
        "repoRoot",
        "common",
    ] {
        assert!(!view.to_string().contains(hidden), "{hidden}");
    }
    assert!(!f.call(&f.human, "first", req).ok);
    let s = f.service.store_guard().unwrap();
    let event: String = s
        .conn
        .query_row(
            "SELECT projection_json FROM events WHERE event_type='git.local_branches_read'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let stored: String = s
        .conn
        .query_row(
            "SELECT receipt_json FROM idempotency_keys WHERE request_id='first'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    for text in [event, stored] {
        for hidden in [
            "quality.v1",
            "stable",
            "private-work",
            "refs/heads",
            BRANCH,
            BASE,
            HEAD,
        ] {
            assert!(!text.contains(hidden));
        }
    }
}

#[test]
fn r371_signed_page_positions_reject_skips_cross_attempts_and_identical_file_replacement() {
    let f = Pending::new().activate();
    many(&f);
    let initial = read(&f);
    assert_eq!(initial["entries"].as_array().unwrap().len(), 16);
    assert_eq!(initial["total"], 19);
    let mut next = params(&f);
    next["cursor"] = initial["next"].clone();
    let page = send(&f, next.clone()).result.unwrap();
    assert_eq!(page["review"], initial["review"]);
    assert_eq!(page["offset"], 16);
    assert_eq!(page["entries"].as_array().unwrap().len(), 3);
    assert!(page["next"].is_null());
    for (name, value) in [
        ("offset", json!(0)),
        ("offset", json!(15)),
        ("offset", json!(32)),
        ("proof", initial["review"].clone()),
    ] {
        let mut bad = next.clone();
        bad["cursor"][name] = value;
        assert!(!send(&f, bad).ok);
    }
    let other = Pending::new().activate();
    many(&other);
    let mut foreign = params(&other);
    foreign["cursor"] = initial["next"].clone();
    assert!(!send(&other, foreign).ok);
    let packed = f.repo.join(".git/packed-refs");
    let replacement = f.repo.join(".git/replacement");
    fs::copy(&packed, &replacement).unwrap();
    fs::rename(replacement, packed).unwrap();
    assert!(!send(&f, next).ok);
    let fresh = read(&f);
    assert_ne!(fresh["review"], initial["review"]);
    let mut next = params(&f);
    next["cursor"] = fresh["next"].clone();
    let copy = f.repo.join(".git/replacement");
    fs::copy(f.loose(), &copy).unwrap();
    fs::rename(copy, f.loose()).unwrap();
    assert!(!send(&f, next).ok);
}

#[test]
fn r371_packed_only_head_is_supported_but_ambiguous_refs_locks_and_foreign_nodes_fail_closed() {
    let f = Pending::new().activate();
    fs::remove_file(f.loose()).unwrap();
    pack(&f, &format!("{BASE} refs/heads/{BRANCH}\n"));
    assert_eq!(read(&f)["entries"][0]["current"], true);
    for suffix in [
        format!("{HEAD} refs/heads/{BRANCH}\n"),
        format!("{} refs/heads/zero\n", "0".repeat(40)),
        format!("{HEAD} refs/heads/bad\n^{BASE}\n"),
        format!("{HEAD} refs/heads/path\n{BASE} refs/heads/path/child\n"),
        format!("{HEAD} refs/heads/Alpha\n{HEAD} refs/heads/alpha\n"),
        format!("{HEAD} refs/heads/no-lf"),
        "ref: refs/heads/main\n".into(),
    ] {
        pack(&f, &format!("{BASE} refs/heads/{BRANCH}\n{suffix}"));
        assert!(!send(&f, params(&f)).ok);
    }
    for cause in [
        "file",
        "directory",
        "linked",
        "symbolic",
        "packed-link",
        "reftable",
        "loose-lock",
        "packed-lock",
    ] {
        let f = Pending::new().activate();
        let roots = f.repo.join(".git/refs/heads");
        match cause {
            "file" => symlink(f.loose(), roots.join("alias")).unwrap(),
            "directory" => symlink(f.repo.join(".git"), roots.join("outside")).unwrap(),
            "linked" => fs::hard_link(f.loose(), roots.join("alias")).unwrap(),
            "symbolic" => fs::write(roots.join("alias"), "ref: refs/heads/other\n").unwrap(),
            "packed-link" => symlink(f.loose(), f.repo.join(".git/packed-refs")).unwrap(),
            "reftable" => fs::create_dir(f.repo.join(".git/reftable")).unwrap(),
            "loose-lock" => fs::write(roots.join("live.lock"), "").unwrap(),
            _ => fs::write(f.repo.join(".git/packed-refs.lock"), "").unwrap(),
        }
        assert!(!send(&f, params(&f)).ok, "{cause}");
    }
}

#[test]
fn r371_authorization_and_current_snapshot_are_rechecked_before_disclosure() {
    for change in [
        "grant", "scope", "receipt", "base", "owner", "worktree", "dispatch", "metadata",
    ] {
        let f = Pending::new().activate();
        let view = read(&f);
        if change == "metadata" {
            branch(&f, "another", HEAD);
        } else {
            let sql = match change {
                "grant" => "UPDATE grants SET revoked_at=1",
                "scope" => "UPDATE grants SET actions_json='[\"git.list_branches\"]'",
                "receipt" => "DELETE FROM settings WHERE key GLOB 'git.branches.plan.v1.*'",
                "base" => "UPDATE runs SET pinned_base_commit='changed'",
                "owner" => "UPDATE runs SET coordinator_principal='other'",
                "worktree" => "UPDATE worktrees SET quarantined=1",
                _ => "UPDATE dispatches SET environment_id='remote'",
            };
            assert!(
                f.service
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(sql, [])
                    .unwrap()
                    > 0
            );
        }
        let store = f.service.store_guard().unwrap();
        assert!(
            listing::verify_release(
                &store,
                &f.human,
                &params(&f),
                &view,
                f.service.vault_epoch(),
                now_ms()
            )
            .is_err(),
            "{change}"
        );
    }
    let f = Pending::new().activate();
    many(&f);
    let before = read(&f);
    let mut next = params(&f);
    next["cursor"] = before["next"].clone();
    f.service.on_vault_locked(now_ms()).unwrap();
    assert!(!send(&f, params(&f)).ok);
    f.service.on_vault_unlocked();
    assert!(!send(&f, next).ok);
}

#[test]
fn r371_repo_replacement_before_or_after_approval_and_oversized_ledgers_are_rejected() {
    let pending = Pending::new();
    let common = pending.repo.join(".git");
    fs::rename(&common, pending.repo.join(".prior")).unwrap();
    fs::create_dir(&common).unwrap();
    assert!(
        pending
            .allow(Some(&["worktree:read".into(), ACTION.into()]))
            .is_err()
    );
    let f = Pending::new().activate();
    let data = (0..1024)
        .map(|i| format!("{HEAD} refs/heads/b-{i}\n"))
        .collect::<String>();
    pack(&f, &data);
    assert!(!send(&f, params(&f)).ok);
    let old = f.repo.join(".old");
    fs::rename(f.repo.join(".git"), &old).unwrap();
    fs::create_dir(f.repo.join(".git")).unwrap();
    for folder in ["refs", "worktrees"] {
        fs::rename(old.join(folder), f.repo.join(".git").join(folder)).unwrap();
    }
    assert!(!send(&f, params(&f)).ok);
}
