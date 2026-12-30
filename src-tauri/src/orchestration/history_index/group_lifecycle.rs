use super::*;

#[tokio::test]
async fn r956_cancel_subscription_ownership_vault_and_replacement_are_checked_before_release() {
    let f = Fixture::new("objective", 2, 1);
    let early = f.preview();
    let clear = f.command(&early, "clear");
    assert_eq!(f.ask(clear).await.unwrap()["cleared"], true);
    assert!(f.ask(early).await.is_err());
    let detached = f.host.subscribe("detached").unwrap();
    assert!(!detached.capabilities.iter().any(|v| v == "history.compare"));
    let mut cmd = f.preview();
    cmd["subscriptionId"] = json!(detached.subscription_id);
    assert!(f.ask(cmd).await.is_err());
    assert!(
        execute(f.host.clone(), "detached", request(f.id(0), f.preview()))
            .await
            .is_err()
    );
    let mut wrong = request(f.id(0), f.preview());
    wrong.generation = "elsewhere".into();
    assert!(execute(f.host.clone(), "main", wrong).await.is_err());
    let view = f.review().await;
    let next = f.review().await;
    assert!(f.ask(f.command(&view, "search")).await.is_err());
    f.ask(f.command(&view, "clear")).await.unwrap();
    let mut stale = f.command(&next, "search");
    stale["subscriptionId"] = json!(f.host.subscribe("main").unwrap().subscription_id);
    assert!(f.ask(stale).await.is_err());
    f.ask(f.command(&next, "search")).await.unwrap();
    f.ask(f.command(&next, "clear")).await.unwrap();
    assert!(f.ask(f.command(&next, "check")).await.is_err());
    let current = f.review().await;
    let search = f.command(&current, "search");
    f.host.on_vault_locked(now_ms()).unwrap();
    assert!(f.ask(search.clone()).await.is_err());
    f.host.on_vault_unlocked();
    assert!(f.ask(search).await.is_err());
    assert!(f.host.unsubscribe(&f.subscriber));
    assert!(f.ask(f.preview()).await.is_err());
}

#[tokio::test]
async fn r956_scope_changes_revoke_all_even_after_aba_and_other_run_traffic_is_safe() {
    let f = Fixture::new("tasks", 2, 1);
    for (out, back) in [
        (
            "UPDATE runs SET state='frozen' WHERE id=?1",
            "UPDATE runs SET state='active' WHERE id=?1",
        ),
        (
            "UPDATE runs SET project_id='swapped' WHERE id=?1",
            "UPDATE runs SET project_id='project' WHERE id=?1",
        ),
        (
            "UPDATE runs SET lead_agent='other' WHERE id=?1",
            "UPDATE runs SET lead_agent='Codex' WHERE id=?1",
        ),
        (
            "UPDATE audit_log SET result='revoked' WHERE decision='built' AND operation_id IN (SELECT index_ref FROM history_indexes WHERE run_id=?1)",
            "UPDATE audit_log SET result='ready' WHERE decision='built' AND operation_id IN (SELECT index_ref FROM history_indexes WHERE run_id=?1)",
        ),
    ] {
        let review = f.review().await;
        f.write(out);
        f.write(back);
        assert!(f.ask(f.command(&review, "search")).await.is_err());
    }
    let next = f.review().await;
    f.host
        .with_store(|s| {
            let unrelated = run(s, "desktop-human", "third");
            task(s, &unrelated, "trail 账册");
            begin(s, &unrelated, "tasks");
            Ok(())
        })
        .unwrap();
    f.ask(f.command(&next, "search")).await.unwrap();
    f.ask(f.command(&next, "check")).await.unwrap();
    f.write("UPDATE tasks SET state='done' WHERE run_id=?1");
    assert!(f.ask(f.command(&next, "check")).await.is_err());
    assert_eq!(f.approvals(), 1);
}

#[tokio::test]
async fn r956_cross_run_entity_substitution_posting_edits_and_hidden_overflow_are_rejected() {
    for attempt in 0..3 {
        let f = Fixture::new("tasks", 2, 21);
        f.host.with_store(|s|{
            let id=Index::load(s,f.id(0),Source::Tasks).unwrap().unwrap().binding.index_ref;
            let row:i64=s.conn.query_row(
                "SELECT id FROM history_documents WHERE index_ref=?1 ORDER BY id DESC LIMIT 1 OFFSET ?2",
                params![id,if attempt==2{20}else{0}],|r|r.get(0)).unwrap();
            if attempt==1 {
                s.conn.execute(
                    "UPDATE history_postings SET terms=terms||' modified' WHERE rowid=?1",[row]
                ).unwrap();
            } else {
                s.conn.execute(
                    "UPDATE history_documents SET entity=(SELECT id FROM tasks WHERE run_id=?1 LIMIT 1) WHERE id=?2",
                    params![f.id(1),row]
                ).unwrap();
            }
            Ok(())
        }).unwrap();
        let review = f.review().await;
        assert!(f.ask(f.command(&review, "search")).await.is_err());
        assert_eq!(f.approvals(), 0);
    }
}

#[tokio::test]
async fn r956_rebuild_forget_audit_failure_and_changes_inside_confirmation_rollback() {
    let f = Fixture::new("objective", 2, 1);
    let current = f.review().await;
    f.host
        .with_store(|s| {
            apply(
                s,
                f.id(1),
                json!({"type":"start","source":"objective","confirmed":true,
            "previous":binding(&current["members"][1]["index"])}),
            )
            .unwrap();
            Ok(())
        })
        .unwrap();
    assert!(f.ask(f.command(&current, "search")).await.is_err());
    for sql in [
        "CREATE TEMP TRIGGER reject_cross BEFORE INSERT ON audit_log WHEN NEW.result='comparison'
            BEGIN SELECT RAISE(ABORT,'test'); END;",
        "CREATE TEMP TRIGGER reject_cross AFTER INSERT ON audit_log WHEN NEW.result='comparison'
            BEGIN UPDATE runs SET state='frozen'; END;",
        "CREATE TEMP TRIGGER reject_cross AFTER INSERT ON audit_log WHEN NEW.result='comparison'
            BEGIN UPDATE audit_log SET actor='worker' WHERE id=NEW.id; END;",
    ] {
        let review = f.review().await;
        f.host
            .with_store(|s| {
                s.conn.execute_batch(sql).unwrap();
                Ok(())
            })
            .unwrap();
        assert!(f.ask(f.command(&review, "search")).await.is_err());
        f.host
            .with_store(|s| {
                s.conn.execute_batch("DROP TRIGGER reject_cross").unwrap();
                Ok(())
            })
            .unwrap();
        assert_eq!(f.approvals(), 0);
    }
    let approved = f.review().await;
    f.ask(f.command(&approved, "search")).await.unwrap();
    f.host.with_store(|s|{
        apply(s,f.id(1),json!({"type":"forget","confirmed":true,"current":binding(&approved["members"][1]["index"])})).unwrap();
        Ok(())
    }).unwrap();
    assert!(f.ask(f.command(&approved, "check")).await.is_err());
    assert!(f.ask(f.preview()).await.is_err());
}

#[tokio::test]
async fn r956_legacy_session_labels_remain_single_run_only_and_settled_runs_compare() {
    let mut f = Fixture::new("sessions", 2, 1);
    let current = f.review().await;
    f.write("UPDATE runs SET state='settled',settled_at=118 WHERE id=?1");
    f.runs[1]["state"] = json!("settled");
    assert!(f.ask(f.command(&current, "search")).await.is_err());
    let review = f.review().await;
    f.ask(f.command(&review, "search")).await.unwrap();
    f.host.with_store(|s|{
        s.conn.execute("UPDATE sessions SET id='local-label' WHERE id=?1",["sess-disp-11a0b6406cc84428bfcc000000000001"]).unwrap();
        let old=Index::load(s,f.id(1),Source::Sessions).unwrap().unwrap().status();
        let status=apply(s,f.id(1),json!({"type":"start","source":"sessions","confirmed":true,"previous":binding(&old)})).unwrap();
        let single=search(s,f.id(1),&[binding(&status["indexes"][0])],QUERY).unwrap();
        assert_eq!(single[0]["entities"],json!(["local-label"]));
        Ok(())
    }).unwrap();
    let review = f.review().await;
    assert!(f.ask(f.command(&review, "search")).await.is_err());
}

#[tokio::test]
async fn r956_a_real_limited_page_and_full_peer_keep_their_own_counts_and_more_flags() {
    let f = Fixture::new("events", 2, 1);
    f.host
        .with_store(|s| {
            let label = format!("{QUERY} {}", "x ".repeat(119));
            assert!(label.len() <= 256);
            s.atomic(|s| {
                for i in 0..550 {
                    s.append_event(Some(f.id(0)), f.id(0), 1, &label, &json!({}), 120 + i)
                        .unwrap();
                }
                Ok(())
            })
            .unwrap();
            let old = Index::load(s, f.id(0), Source::Events)
                .unwrap()
                .unwrap()
                .status();
            let mut state = apply(
                s,
                f.id(0),
                json!({"type":"start","source":"events","confirmed":true,"previous":binding(&old)}),
            )
            .unwrap();
            for _ in 0..20 {
                if state["indexes"][0]["state"] != "partial" {
                    break;
                }
                state = apply(
                    s,
                    f.id(0),
                    json!({"type":"continue","current":binding(&state["indexes"][0])}),
                )
                .unwrap();
            }
            assert_eq!(state["indexes"][0]["state"], "limited");
            Ok(())
        })
        .unwrap();
    let review = f.review().await;
    assert_eq!(review["members"][0]["index"]["state"], "limited");
    assert_eq!(review["members"][1]["index"]["state"], "ready");
    let view = f.ask(f.command(&review, "search")).await.unwrap();
    assert_eq!(view["results"][0]["hits"]["more"], true);
    assert_eq!(view["results"][1]["hits"]["more"], false);
    assert_eq!(
        view["results"][0]["hits"]["entities"]
            .as_array()
            .unwrap()
            .len(),
        20
    );
    assert_eq!(
        view["results"][1]["hits"]["entities"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
