use super::*;

#[tokio::test]
async fn r1346_new_action_refuses_nonowners_other_subscriptions_and_read_only_instances() {
    let f = Mixed::pair();
    let detached = f.host.subscribe("detached").unwrap();
    assert!(!detached.capabilities.iter().any(|v| v == "history.sources"));
    let observer = Arc::new(OrchestrationService::open_read_only(f.root.path(), "g").unwrap());
    assert!(
        execute(observer, "main", request(f.id(0), f.offer(QUERY)))
            .await
            .is_err()
    );
    for label in ["detached", "worker", "main-plugin", ""] {
        assert!(
            execute(f.host.clone(), label, request(f.id(0), f.offer(QUERY)))
                .await
                .is_err()
        );
    }
    let mut wrong = request(f.id(0), f.offer(QUERY));
    wrong.generation = "wrong".into();
    assert!(execute(f.host.clone(), "main", wrong).await.is_err());
    let mut foreign = f.offer(QUERY);
    foreign["subscriptionId"] = json!(detached.subscription_id);
    assert!(f.ask(foreign).await.is_err());
    let pending = f.first().await;
    let mut command = f.approve(&pending);
    command["subscriptionId"] = json!(f.host.subscribe("main").unwrap().subscription_id);
    assert!(f.ask(command).await.is_err());
    assert!(f.host.unsubscribe_window(&f.subscriber, "main"));
    assert!(f.ask(f.approve(&pending)).await.is_err());
    assert!(f.ledger().is_empty());
}

#[tokio::test]
async fn r1346_anchor_run_project_and_index_must_match_the_exact_preselected_source() {
    let f = Mixed::pair();
    for i in 0..12 {
        let mut cmd = f.offer(QUERY);
        let selection = &mut cmd["action"]["selection"];
        match i {
            0 => selection["projectId"] = json!("different"),
            1 => selection["projectId"] = json!("project "),
            2 => selection["entries"][1]["source"] = json!("objective"),
            3 => selection["entries"][1]["run"] = f.runs[0].clone(),
            4 => selection["entries"][1]["run"]["state"] = json!("settled"),
            5 => selection["entries"][0]["run"]["createdAtMs"] = json!(99),
            6 => selection["entries"].as_array_mut().unwrap().swap(0, 1),
            7 => selection["anchor"]["indexRef"] = json!(Uuid::new_v4().to_string()),
            8 => selection["anchor"]["revision"] = json!(3),
            9 => selection["anchor"]["source"] = json!("events"),
            10 => selection["entries"] = json!([]),
            _ => {
                selection["entries"].as_array_mut().unwrap().pop();
            }
        }
        assert!(f.ask(cmd).await.is_err(), "selection {i}");
    }
    let mut too_many = f.offer(QUERY);
    let entry = too_many["action"]["selection"]["entries"][0].clone();
    too_many["action"]["selection"]["entries"] = json!(vec![entry; 5]);
    assert!(f.ask(too_many).await.is_err());
    assert!(f.ledger().is_empty());
}

#[tokio::test]
async fn r1346_unrequested_secrets_file_data_and_sql_syntax_are_not_accepted_as_query_or_approval()
{
    let f = Mixed::pair();
    for query in [
        "",
        " ",
        " token",
        "password=hunter",
        "Bearer abcdefghijkl",
        "ssh://user:password@host",
        "sk-123456788901",
        "ghp_xxx123456",
        "a OR b*",
        "a\nb",
        "needle\u{202e}txt",
        "a\tb",
        "one two three four five six seven eight nine",
        "D:\\user",
        "name@example.com",
        "/secret",
        "***",
    ] {
        assert!(f.ask(f.offer(query)).await.is_err(), "{query}");
    }
    assert!(f.ask(f.offer(&"a".repeat(257))).await.is_err());
    assert!(f.ask(f.offer(&"项".repeat(33))).await.is_err());
    let current = f.offered().await;
    for addition in [
        "corpus",
        "source",
        "file",
        "path",
        "body",
        "role",
        "header",
        "limit",
        "readAll",
        "confirmed",
    ] {
        let mut x = f.offer(QUERY);
        x["action"][addition] = json!(true);
        assert!(
            serde_json::from_value::<Request>(
                json!({"runId":f.id(0),"generation":"g","command":x})
            )
            .is_err()
        );
    }
    for addition in [
        "title",
        "excerpt",
        "password",
        "profileRef",
        "token",
        "raw",
        "snippet",
    ] {
        let mut x = f.approve(&current);
        x["action"]["target"]["index"][addition] = json!("do-not-store");
        assert!(
            serde_json::from_value::<Request>(
                json!({"runId":f.id(0),"generation":"g","command":x})
            )
            .is_err()
        );
    }
    let mut foreign = f.offer(QUERY);
    foreign["action"]["selection"]["entries"][1]["source"] = json!("worktree");
    assert!(
        serde_json::from_value::<Request>(
            json!({"runId":f.id(0),"generation":"g","command":foreign})
        )
        .is_err()
    );
}

#[tokio::test]
async fn r1346_one_confirmation_cannot_cover_a_different_member_order_source_or_query() {
    let f = Mixed::pair();
    for i in 0..9 {
        let before = f.offered().await;
        let original = f.approve(&before);
        let mut cmd = original.clone();
        let action = &mut cmd["action"];
        match i {
            0 => action["target"] = before["members"][1].clone(),
            1 => action["target"]["index"]["source"] = json!("tasks"),
            2 => action["members"].as_array_mut().unwrap().reverse(),
            3 => action["members"][1]["index"]["indexed"] = json!(0),
            4 => action["members"][1]["index"]["source"] = json!("events"),
            5 => action["query"] = json!("trail"),
            6 => action["confirmed"] = json!(false),
            7 => action["members"] = json!([before["members"][0]]),
            _ => action["members"][1]["run"]["createdAtMs"] = json!(110),
        }
        assert!(f.ask(cmd).await.is_err(), "mutation {i}");
        assert!(f.ask(original).await.is_err());
    }
    let next = f.first().await;
    let mut cmd = f.approve(&next);
    cmd["action"]["target"] = next["members"][0].clone();
    assert!(f.ask(cmd).await.is_err());
    assert!(f.ask(f.approve(&next)).await.is_err());
    assert!(f.ledger().is_empty());
}

#[tokio::test]
async fn r1346_a_fresh_challenge_and_original_subscription_are_required_for_every_step() {
    let f = Mixed::pair();
    let first = f.offered().await;
    let old = f.approve(&first);
    let next = f.ask(old.clone()).await.unwrap();
    for key in [
        first["challenge"].clone(),
        first["review"].clone(),
        json!(Uuid::new_v4().to_string()),
    ] {
        let mut command = f.approve(&next);
        command["action"]["challenge"] = key;
        assert!(f.ask(command).await.is_err());
    }
    assert!(f.ledger().is_empty());
    let new = f.offered().await;
    let mut cmd = f.approve(&next);
    cmd["context"] = new["context"].clone();
    cmd["action"]["review"] = new["review"].clone();
    assert!(f.ask(cmd).await.is_err());
    assert!(f.ask(old).await.is_err());
}

#[tokio::test]
async fn r1346_cancel_before_preview_between_sources_and_after_release_never_reissues_results() {
    let f = Mixed::pair();
    let early = f.offer(QUERY);
    assert!(
        f.ask(f.command(&early, "clear")).await.unwrap()["cleared"]
            .as_bool()
            .unwrap()
    );
    assert!(f.ask(early).await.is_err());
    let pending = f.first().await;
    f.ask(f.command(&pending, "clear")).await.unwrap();
    assert!(f.ask(f.approve(&pending)).await.is_err());
    assert!(f.ledger().is_empty());
    let output = f.complete().await;
    f.ask(f.command(&pending, "clear")).await.unwrap();
    assert!(f.ask(f.check(&output)).await.unwrap()["results"].is_null());
    f.ask(f.command(&output, "clear")).await.unwrap();
    assert!(f.ask(f.check(&output)).await.is_err());
    assert_eq!(f.ledger().len(), 2);
}

#[tokio::test]
async fn r1346_vault_epoch_and_replaced_subscription_invalidate_pending_and_visible_results() {
    let f = Mixed::pair();
    let pending = f.first().await;
    f.host.on_vault_locked(now_ms()).unwrap();
    assert!(f.ask(f.offer(QUERY)).await.is_err());
    f.host.on_vault_unlocked();
    assert!(f.ask(f.approve(&pending)).await.is_err());
    let read = f.complete().await;
    f.host.on_vault_locked(now_ms()).unwrap();
    f.host.on_vault_unlocked();
    assert!(f.ask(f.check(&read)).await.is_err());
    let view = f.complete().await;
    let other = f.host.subscribe("main").unwrap();
    assert!(f.host.unsubscribe(&other.subscription_id));
    assert!(f.ask(f.check(&view)).await.is_ok());
    assert!(f.host.unsubscribe(&f.subscriber));
    assert!(f.ask(f.check(&view)).await.is_err());
}

#[tokio::test]
async fn r1346_missing_partial_or_unauthorized_sources_are_never_implicitly_built() {
    let missing = Mixed::pair();
    let mut cmd = missing.offer(QUERY);
    cmd["action"]["selection"]["entries"][1]["source"] = json!("events");
    assert!(missing.ask(cmd).await.is_err());
    missing
        .host
        .with_store(|s| {
            assert!(
                Index::load(s, missing.id(1), Source::Events)
                    .unwrap()
                    .is_none()
            );
            Ok(())
        })
        .unwrap();
    let incomplete = Mixed::build(&["objective", "tasks"], 33);
    assert_eq!(incomplete.members[1]["index"]["state"], "partial");
    assert!(incomplete.ask(incomplete.offer(QUERY)).await.is_err());
    let f = Mixed::pair();
    for sql in [
        "UPDATE runs SET project_id='foreign' WHERE id=?1",
        "UPDATE runs SET pinned_repo_root='secret-root' WHERE id=?1",
        "UPDATE runs SET coordinator_principal='other' WHERE id=?1",
        "UPDATE runs SET state='frozen' WHERE id=?1",
        "DELETE FROM audit_log WHERE decision='built' AND operation_id IN (SELECT index_ref FROM history_indexes WHERE run_id=?1 AND source='tasks')",
        "UPDATE audit_log SET actor='worker' WHERE operation_id IN (SELECT index_ref FROM history_indexes WHERE run_id=?1 AND source='tasks')",
        "UPDATE audit_log SET created_at=1 WHERE operation_id IN (SELECT index_ref FROM history_indexes WHERE run_id=?1 AND source='tasks')",
        "UPDATE audit_log SET created_at=9000000000000000 WHERE decision='built' AND operation_id IN (SELECT index_ref FROM history_indexes WHERE run_id=?1 AND source='tasks')",
    ] {
        let command = request(f.id(0), f.offer(QUERY));
        f.host
            .with_store(|s| {
                s.conn.execute_batch("SAVEPOINT reject_source").unwrap();
                assert!(s.conn.execute(sql, [f.id(1)]).unwrap() > 0);
                let Command::Cross {
                    context,
                    subscription_id,
                    action,
                } = command.command
                else {
                    panic!()
                };
                let caller = cross::Caller {
                    generation: "g".into(),
                    epoch: 1,
                    run_id: f.id(0).into(),
                    context,
                    subscription_id,
                };
                assert!(cross::test_preview(s, &caller, &action).is_err(), "{sql}");
                s.conn
                    .execute_batch("ROLLBACK TO reject_source; RELEASE reject_source")
                    .unwrap();
                Ok(())
            })
            .unwrap();
    }
    f.offered().await;
}
