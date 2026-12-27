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

#[tokio::test]
async fn mobile_handover_and_staged_delivery_check_identity_drift_and_replay() {
    use super::super::worktree_mgr::WorktreeManager as Git;
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap();
    init_git_repo(&repo);
    let svc = std::sync::Arc::new(OrchestrationService::open_in_memory("delivery").unwrap());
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
        svc.commit(|s| s.request_mobile_handover(device, 0, &run, target, now))
    };
    assert!(offer("mobile", repo.parent().unwrap()).is_err());
    let id = offer("mobile", &repo).unwrap();
    assert_eq!(offer("mobile", &repo).unwrap(), id);
    assert!(offer("second", &repo).is_err());
    let snapshot = svc.commit(|s| s.list_runs_json()).unwrap();
    assert_eq!(snapshot[0]["mobileHandover"]["state"], "pending");
    let events = |device: &str, epoch: i64| {
        let mut phone = h.clone();
        phone.device_id = Some(device.into());
        phone.audience = "mobile".into();
        phone.channel = format!("mobile:{device}");
        let response = exec(
            &svc,
            &phone,
            &format!("events-{device}-{epoch}"),
            "events.since",
            json!({"generation":svc.generation(),"_deviceEpoch":epoch}),
        );
        assert!(response.ok, "{response:?}");
        response.result.unwrap()["events"].clone()
    };
    let owner = events("mobile", 0);
    assert!(owner.to_string().contains(&id));
    for private in [events("second", 0), events("mobile", 1)] {
        assert!(!private.to_string().contains(&id));
        assert_eq!(
            private.as_array().unwrap().len(),
            owner.as_array().unwrap().len()
        );
    }
    let decide =
        json!({"_deviceEpoch":0,"decision":"accepted","runId":run,"id":id,"targetDir":repo});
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
    let consume = |key: &str, oid: &str, revision: i64| {
        super::super::pr_revision::consume(&svc, key, oid, revision, svc.vault_epoch(), now + 1);
    };
    let run_count = || {
        svc.commit(|s| s.list_runs_json())
            .unwrap()
            .as_array()
            .unwrap()
            .len()
    };
    // Missing or unrelated origin must not create a proposal even with the
    // exact observation proof supplied by the polling layer.
    consume("org/repo#9", &head, now);
    assert_eq!(run_count(), 1);
    git(&[
        "remote",
        "add",
        "origin",
        "https://github.com/other/repo.git",
    ]);
    consume("org/repo#9", &head, now);
    assert_eq!(run_count(), 1);
    git(&[
        "remote",
        "set-url",
        "origin",
        "https://github.com/org/repo.git",
    ]);
    // A resumed watch may have a previously queued wake, but must not
    // consume it before a complete, latest remote observation. Preserve a
    // stored backoff while demonstrating a sweep without any network reads.
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE pr_watches SET updated_at_ms=updated_at_ms+1 WHERE pr_key='org/repo#9'",
                [],
            )
            .unwrap();
        s.conn
            .execute(
                "INSERT INTO pr_poll_state(pr_key,due_ms) VALUES('org/repo#9',?1)",
                [now + 60_000],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let (_, polled) = super::super::automation_loop::run_automation_sweep_once(
        &svc,
        &http,
        Some("http://127.0.0.1:1"),
        || now + 1,
    )
    .await;
    assert_eq!(polled, 0);
    assert_eq!(
        run_count(),
        1,
        "a no-poll recovery sweep must not consume an old wake"
    );
    consume("org/repo#9", &head, now);
    assert_eq!(
        run_count(),
        1,
        "the previous watch revision cannot be replayed"
    );

    // Older wakes without local objects are independently qualified: failure
    // to find any of them must not starve a valid, freshly observed checkout.
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE pr_revision_queue SET wake_seq=99 WHERE pr_key='org/repo#9'",
                [],
            )
            .unwrap();
        for n in 10..42 {
            let key = format!("org/repo#{n}");
            s.open_pr_watch(
                &key,
                &run,
                &task,
                "github.com",
                "org/repo",
                n,
                "missing",
                "main",
                now,
            )?;
            s.conn
                .execute(
                    "INSERT INTO pr_revision_queue(pr_key,head,wake_seq) VALUES(?1,'missing',?2)",
                    rusqlite::params![key, n],
                )
                .unwrap();
        }
        Ok(())
    })
    .unwrap();
    for n in 10..42 {
        consume(&format!("org/repo#{n}"), "missing", now);
    }
    assert_eq!(run_count(), 1);
    consume("org/repo#9", &head, now + 1);
    let runs = svc.commit(|s| s.list_runs_json()).unwrap();
    assert_eq!(runs.as_array().unwrap().len(), 2);
    assert!(svc.commit(|s| s.claim_next(now_ms())).unwrap().is_none());
    let revised = runs
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] != run)
        .unwrap()["id"]
        .as_str()
        .unwrap();
    svc.commit(|s| s.supersede_pr_revision("org/repo#9", now + 2))
        .unwrap();
    assert!(
        !exec(
            &svc,
            &h,
            "stale-revision",
            "run.approve",
            json!({
                "runId":revised,"decision":"approve","expectedProjectId":repo,"expectedBaseRef":head
            })
        )
        .ok
    );
    let tasks = svc.commit(|s| s.list_tasks_json(Some(revised))).unwrap();
    assert!(tasks.as_array().unwrap().iter().all(|task| {
        task["state"] == "cancelled"
            && task["retryBlocked"] == true
            && task["failureReason"] == "PLAN_CANCELLED_UNAPPROVED"
    }));
    assert!(svc.commit(|s| s.claim_next(now_ms())).unwrap().is_none());
}

#[test]
fn phone_offer_and_revoke_bind_recipient_direction_generation_and_exact_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let repo = repo.canonicalize().unwrap();
    init_git_repo(&repo);
    let database = dir.path().join("store.sqlite");
    let mut store = super::super::store::OrchestrationStore::open(&database, "first").unwrap();
    let now = now_ms();
    let (run, _, _) = store
        .create_plan(
            "human",
            &super::super::contract::CreateRunParams {
                project_id: repo.to_str().unwrap().into(),
                base_ref: "main".into(),
                lead_agent: "Codex".into(),
                objective: "Review".into(),
                policy_ref: None,
            },
            now,
        )
        .unwrap();
    let human = human();
    let target = repo.to_str().unwrap();
    let offer = json!({"_deviceEpoch":0,"decision":"offer","deviceId":"phone-a","runId":run,"targetDir":target});
    let (_, receipt, _, id) = store
        .atomic(|s| s.decide_mobile_handover(&human, &offer, now))
        .unwrap();
    assert_eq!(receipt["direction"], "mobile");
    store
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER fail_revoke BEFORE UPDATE ON mobile_handovers
        WHEN NEW.state='revoked' BEGIN SELECT RAISE(ABORT,'injected failure'); END;",
        )
        .unwrap();
    assert!(
        store
            .atomic(|s| s.revoke_mobile_handovers("phone-a", now))
            .is_err()
    );
    store
        .conn
        .execute_batch("DROP TRIGGER fail_revoke")
        .unwrap();
    assert!(!store.visible_handover(&id, "phone-a", 1));
    assert!(
        store
            .decide_phone_handover("phone-a", 1, &run, &id, target, "accepted", now)
            .is_err()
    );
    assert_eq!(
        store
            .atomic(|s| s.decide_mobile_handover(&human, &offer, now))
            .unwrap()
            .3,
        id
    );
    assert!(
        store
            .request_mobile_handover("phone-a", 0, &run, &repo, now)
            .is_err()
    );
    assert!(
        store
            .decide_phone_handover("phone-b", 0, &run, &id, target, "accepted", now)
            .is_err()
    );
    assert!(
        store
            .decide_mobile_handover(
                &human,
                &json!({
                    "_deviceEpoch":0,"decision":"accepted","id":id,"runId":run,"targetDir":target
                }),
                now
            )
            .is_err()
    );
    assert_eq!(
        store
            .atomic(|s| s.revoke_mobile_handovers("phone-a", now + 1))
            .unwrap(),
        1
    );
    assert!(
        store
            .decide_phone_handover("phone-a", 0, &run, &id, target, "accepted", now + 2)
            .is_err()
    );
    let (_, _, _, id) = store
        .atomic(|s| s.decide_mobile_handover(&human, &offer, now + 3))
        .unwrap();
    let receipt = store
        .atomic(|s| s.decide_phone_handover("phone-a", 0, &run, &id, target, "accepted", now + 4))
        .unwrap();
    assert_eq!(receipt["state"], "accepted");
    assert_eq!(
        store
            .atomic(|s| s.decide_phone_handover(
                "phone-a",
                0,
                &run,
                &id,
                target,
                "accepted",
                now + 5
            ))
            .unwrap(),
        receipt
    );
    assert!(
        store
            .decide_phone_handover("phone-a", 0, &run, &id, target, "rejected", now + 5)
            .is_err()
    );
    let (_, _, _, id) = store
        .atomic(|s| s.decide_mobile_handover(&human, &offer, now + 6))
        .unwrap();
    drop(store);
    let mut store = super::super::store::OrchestrationStore::open(&database, "second").unwrap();
    assert!(
        store
            .decide_phone_handover("phone-a", 0, &run, &id, target, "accepted", now + 7)
            .is_err()
    );
}
