use super::*;
#[test]
fn budget_blocks_without_a_bound_and_recovers_on_a_new_policy() {
    for (lead, mode) in [("Claude Code", "strict"), ("Codex", "reserve")] {
        let dir = tempfile::tempdir().unwrap();
        init_git_repo(dir.path());
        let svc = OrchestrationService::open_in_memory("bounded").unwrap();
        let h = human();
        let plan = exec(
            &svc,
            &h,
            "plan",
            "run.plan",
            json!({"projectId":dir.path(),"baseRef":"main","objective":"Read status","leadAgent":lead,"requestedScope":["worktree:read"]}),
        );
        let run = plan.result.unwrap()["runId"].clone();
        let scope = format!("run:{}", run.as_str().unwrap());
        let set = |id: &str, extra: Value| {
            let mut params = json!({"scopeKey":scope,"limitNano":"1000000001"});
            params
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            exec(&svc, &h, id, "budget.set", params)
        };
        assert!(set("strict", json!({})).ok);
        let approve = exec(
            &svc,
            &h,
            "approve",
            "run.approve",
            json!({"runId":run,"decision":"approve","expectedProjectId":dir.path(),"expectedBaseRef":"main"}),
        );
        assert!(approve.ok, "{approve:?}");
        let claim = || svc.commit(|s| s.claim_next(now_ms())).unwrap();
        assert!(claim().is_none());
        let status = |id| {
            exec(&svc, &h, id, "budget.status", json!({"scopeKey":scope}))
                .result
                .unwrap()
        };
        assert_eq!(
            status("blocked")["blockReason"],
            "orch.error.strictBudgetUnbounded"
        );
        assert!(!set("oversize", json!({"turnNano":"1000000002","turnMode":mode})).ok);
        if lead == "Codex" {
            assert!(set("unsupported", json!({"turnNano":"100","turnMode":"strict"})).ok);
            assert!(claim().is_none());
        }
        assert!(set("repaired", json!({"turnNano":"500000001","turnMode":mode})).ok);
        assert!(claim().is_some());
        assert_eq!(status("reserved")["reservedNano"], "500000001");
        assert!(claim().is_none());
    }
}

#[test]
fn mobile_handover_and_staged_delivery_check_identity_drift_and_replay() {
    use super::super::worktree_mgr::WorktreeManager as Git;
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap();
    init_git_repo(&repo);
    let svc = OrchestrationService::open_in_memory("delivery").unwrap();
    let h = human();
    let plan = exec(
        &svc,
        &h,
        "plan",
        "run.plan",
        json!({"projectId":repo,"baseRef":"main","objective":"Review","leadAgent":"Codex"}),
    );
    let run = plan.result.unwrap()["runId"].as_str().unwrap().to_owned();
    let now = now_ms();
    let offer = |device: &str, target: &Path| {
        svc.commit(|s| s.request_mobile_handover(device, &run, target, now))
    };
    assert!(offer("mobile", repo.parent().unwrap()).is_err());
    let id = offer("mobile", &repo).unwrap();
    assert_eq!(offer("mobile", &repo).unwrap(), id);
    assert!(offer("second", &repo).is_err());
    let snapshot = svc.commit(|s| s.list_runs_json()).unwrap();
    assert_eq!(snapshot[0]["mobileHandover"]["state"], "pending");
    let decide = json!({"decision":"accepted","runId":run,"id":id,"targetDir":repo});
    let other = AuthenticatedPrincipal::desktop_human("secondary", now);
    assert!(!exec(&svc, &other, "other", "handover.decide", decide.clone()).ok);
    assert!(exec(&svc, &h, "accept", "handover.decide", decide.clone()).ok);
    assert!(!exec(&svc, &h, "duplicate", "handover.decide", decide).ok);
    let git = |args: &[&str]| Git::run_safe_git(&repo, args).unwrap();
    git(&["checkout", "-b", "feature"]);
    let before = git(&["rev-parse", "HEAD"]);
    let stage = |text: &str| {
        std::fs::write(repo.join("hello.txt"), text).unwrap();
        git(&["add", "hello.txt"]);
    };
    stage("initial");
    let preview = |key| {
        exec(
            &svc,
            &h,
            key,
            "pr.delivery",
            json!({"mode":"preview","runId":run,"title":"change","step":"commit"}),
        )
        .result
        .unwrap()
    };
    let approve = |key, p: &Value| {
        exec(
            &svc,
            &h,
            key,
            "pr.delivery",
            json!({"mode":"approve","runId":run,"id":p["id"],"preview":p["preview"]}),
        )
    };
    let first = preview("first");
    stage("changed");
    assert!(!approve("drift", &first).ok);
    assert_eq!(git(&["rev-parse", "HEAD"]), before);
    let missing_identity = preview("missing-identity");
    git(&["config", "user.name", ""]);
    let failed = approve("no-identity", &missing_identity);
    assert!(!failed.ok);
    assert_eq!(git(&["rev-parse", "HEAD"]), before);
    git(&["config", "user.name", "Fixture"]);
    let second = preview("second");
    std::fs::write(repo.join("hello.txt"), "unstaged").unwrap();
    let result = approve("apply", &second);
    assert!(result.ok, "{result:?}");
    let head = git(&["rev-parse", "HEAD"]);
    assert_ne!(head, before);
    assert_eq!(git(&["show", "HEAD:hello.txt"]), "changed");
    assert_eq!(
        std::fs::read_to_string(repo.join("hello.txt")).unwrap(),
        "unstaged"
    );
    assert_eq!(approve("retry", &second).result, result.result);
    assert_eq!(git(&["rev-parse", "HEAD"]), head);
    let task = svc.commit(|s| s.list_tasks_json(Some(&run))).unwrap()[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    svc.commit(|s| {
        s.open_pr_watch(
            "org/repo#9",
            &run,
            &task,
            "github.com",
            "org/repo",
            9,
            &head,
            "main",
            now,
        )?;
        s.conn
            .execute(
                "INSERT INTO pr_revision_queue(pr_key,head,wake_seq) VALUES('org/repo#9',?1,1)",
                [&head],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();
    for _ in 0..2 {
        super::super::pr_revision::consume(&svc, now + 1);
    }
    let runs = svc.commit(|s| s.list_runs_json()).unwrap();
    assert_eq!(runs.as_array().unwrap().len(), 2);
    assert!(svc.commit(|s| s.claim_next(now_ms())).unwrap().is_none());
}
