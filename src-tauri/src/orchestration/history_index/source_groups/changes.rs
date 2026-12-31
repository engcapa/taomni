use super::*;

#[tokio::test]
async fn r1346_reverted_peer_ownership_or_index_changes_cancel_even_a_partial_approval() {
    let f = Mixed::pair();
    for (out, back) in [
        (
            "UPDATE runs SET state='frozen' WHERE id=?1",
            "UPDATE runs SET state='active' WHERE id=?1",
        ),
        (
            "UPDATE runs SET project_id='other' WHERE id=?1",
            "UPDATE runs SET project_id='project' WHERE id=?1",
        ),
        (
            "UPDATE runs SET lead_agent='other' WHERE id=?1",
            "UPDATE runs SET lead_agent='Codex' WHERE id=?1",
        ),
        (
            "UPDATE history_indexes SET revision=revision+1 WHERE run_id=?1 AND source='tasks'",
            "UPDATE history_indexes SET revision=revision-1 WHERE run_id=?1 AND source='tasks'",
        ),
        (
            "UPDATE audit_log SET result='revoked' WHERE decision='built' AND operation_id IN
           (SELECT index_ref FROM history_indexes WHERE run_id=?1 AND source='tasks')",
            "UPDATE audit_log SET result='ready' WHERE decision='built' AND operation_id IN
           (SELECT index_ref FROM history_indexes WHERE run_id=?1 AND source='tasks')",
        ),
    ] {
        let pending = f.first().await;
        f.write(out);
        f.write(back);
        assert!(f.ask(f.approve(&pending)).await.is_err(), "{out}");
        assert!(f.ledger().is_empty());
    }
    f.complete().await;
}

#[tokio::test]
async fn r1346_rebuilding_or_forgetting_a_peer_does_not_rebind_its_approval() {
    let f = Mixed::pair();
    let pending = f.first().await;
    f.host
        .with_store(|s| {
            apply(
                s,
                f.id(1),
                json!({"type":"start","source":"tasks","confirmed":true,
            "previous":binding(&pending["members"][1]["index"])}),
            )
            .unwrap();
            Ok(())
        })
        .unwrap();
    assert!(f.ask(f.approve(&pending)).await.is_err());
    let next = f.ask(f.offer(QUERY)).await.unwrap();
    assert_eq!(next["approvedCount"], 0);
    assert_ne!(
        next["members"][1]["index"]["indexRef"],
        pending["members"][1]["index"]["indexRef"]
    );
    let pending = f.ask(f.approve(&next)).await.unwrap();
    let visible = f.ask(f.approve(&pending)).await.unwrap();
    f.host.with_store(|s|{
        apply(s,f.id(1),json!({"type":"forget","confirmed":true,"current":binding(&visible["members"][1]["index"])})).unwrap();
        Ok(())
    }).unwrap();
    assert!(f.ask(f.check(&visible)).await.is_err());
    assert!(f.ask(f.offer(QUERY)).await.is_err());
    assert_eq!(f.ledger().len(), 2);
}

#[tokio::test]
async fn r1346_failed_last_receipt_or_in_transaction_tampering_rolls_back_the_whole_group() {
    let f = Mixed::pair();
    for sql in [
        "CREATE TEMP TRIGGER reject_source BEFORE INSERT ON audit_log WHEN NEW.policy='history.sources.tasks'
           BEGIN SELECT RAISE(ABORT,'test'); END;",
        "CREATE TEMP TRIGGER reject_source AFTER INSERT ON audit_log WHEN NEW.policy='history.sources.tasks'
           BEGIN UPDATE runs SET state='frozen'; END;",
        "CREATE TEMP TRIGGER reject_source AFTER INSERT ON audit_log WHEN NEW.policy='history.sources.tasks'
           BEGIN UPDATE audit_log SET actor='worker' WHERE operation_id=NEW.operation_id AND policy='history.sources.objective'; END;",
        "CREATE TEMP TRIGGER reject_source AFTER INSERT ON audit_log WHEN NEW.policy='history.sources.tasks'
           BEGIN UPDATE audit_log SET created_at=1 WHERE id=NEW.id; END;",
        "CREATE TEMP TRIGGER reject_source AFTER INSERT ON audit_log WHEN NEW.policy='history.sources.tasks'
           BEGIN DELETE FROM audit_log WHERE id=NEW.id; END;",
    ] {
        let pending=f.first().await;
        f.host.with_store(|s|{s.conn.execute_batch(sql).unwrap(); Ok(())}).unwrap();
        assert!(f.ask(f.approve(&pending)).await.is_err(),"{sql}");
        f.host.with_store(|s|{s.conn.execute_batch("DROP TRIGGER reject_source").unwrap(); Ok(())}).unwrap();
        assert!(f.ask(f.approve(&pending)).await.is_err());
        assert!(f.ledger().is_empty());
    }
    f.complete().await;
    assert_eq!(f.ledger().len(), 2);
}

#[tokio::test]
async fn r1346_hidden_twenty_first_posting_and_cross_run_substitution_cannot_publish() {
    for attempt in 0..3 {
        let f = Mixed::build(&["objective", "tasks"], 21);
        f.host.with_store(|s|{
            let row:i64=s.conn.query_row(
                "SELECT id FROM history_documents WHERE index_ref=?1 ORDER BY id DESC LIMIT 1 OFFSET 20",
                [f.members[1]["index"]["indexRef"].as_str().unwrap()],|r|r.get(0)).unwrap();
            if attempt==0{
                assert_eq!(s.conn.execute("UPDATE history_postings SET terms=terms||' modified' WHERE rowid=?1",[row]).unwrap(),1);
            } else {
                let other=task(s,f.id(0),QUERY);
                let id=if attempt==1 {other} else {"task-11a0b6406cc84428ffcc000000000001".to_string()};
                assert_eq!(s.conn.execute("UPDATE history_documents SET entity=?1 WHERE id=?2",params![id,row]).unwrap(),1);
            }
            Ok(())
        }).unwrap();
        let pending = f.first().await;
        assert!(f.ask(f.approve(&pending)).await.is_err());
        assert!(f.ledger().is_empty());
    }
}

#[tokio::test]
async fn r1346_recheck_inspects_released_and_first_hidden_references_for_each_truncated_source() {
    for index in [0, 1] {
        for offset in [0, 10] {
            let f = Mixed::build(&["tasks", "events"], 21);
            let visible = f.complete().await;
            for group in visible["results"].as_array().unwrap() {
                assert_eq!(group["hits"]["entities"].as_array().unwrap().len(), 10);
                assert_eq!(group["hits"]["more"], true);
            }
            assert!(f.ask(f.check(&visible)).await.unwrap()["results"].is_null());
            f.host.with_store(|s|{
                assert_eq!(s.conn.execute(
                    "UPDATE history_postings SET terms=terms||' modified' WHERE rowid IN
                      (SELECT id FROM history_documents WHERE index_ref=?1 ORDER BY id DESC LIMIT 1 OFFSET ?2)",
                    params![f.members[index]["index"]["indexRef"].as_str().unwrap(),offset]).unwrap(),1);
                Ok(())
            }).unwrap();
            assert!(f.ask(f.check(&visible)).await.is_err());
            assert_eq!(f.ledger().len(), 2);
        }
    }
}

#[tokio::test]
async fn r1346_recheck_refuses_modified_omitted_reordered_or_extended_results() {
    let f = Mixed::pair();
    for i in 0..9 {
        let visible = f.complete().await;
        let mut check = f.check(&visible);
        let groups = &mut check["action"]["projection"];
        match i {
            0 => groups[0]["runId"] = json!(f.id(1)),
            1 => groups[1]["hits"]["revision"] = json!(4),
            2 => groups[1]["hits"]["indexRef"] = json!(Uuid::new_v4().to_string()),
            3 => groups[1]["hits"]["source"] = json!("events"),
            4 => groups[0]["hits"]["more"] = json!(true),
            5 => groups[1]["hits"]["entities"]
                .as_array_mut()
                .unwrap()
                .reverse(),
            6 => groups.as_array_mut().unwrap().reverse(),
            7 => groups[1]["hits"]["entities"] = json!(["task-synthetic"]),
            _ => {
                groups.as_array_mut().unwrap().pop();
            }
        }
        assert!(f.ask(check).await.is_err(), "{i}");
        assert!(f.ask(f.check(&visible)).await.is_err());
    }
    let mut extended = f.check(&f.complete().await);
    extended["action"]["projection"][0]["hits"]["snippet"] = json!("not accepted");
    assert!(
        serde_json::from_value::<Request>(
            json!({"runId":f.id(0),"generation":"g","command":extended})
        )
        .is_err()
    );
}

#[tokio::test]
async fn r1346_different_run_traffic_is_safe_but_reverted_audit_edits_revoke_access() {
    let f = Mixed::pair();
    let pending = f.first().await;
    f.host
        .with_store(|s| {
            let other = run(s, "desktop-human", "other");
            task(s, &other, QUERY);
            begin(s, &other, "tasks");
            Ok(())
        })
        .unwrap();
    let visible = f.ask(f.approve(&pending)).await.unwrap();
    f.ask(f.check(&visible)).await.unwrap();
    f.host.with_store(|s|{
        for actor in ["worker","desktop:main"]{
            assert_eq!(s.conn.execute(
                "UPDATE audit_log SET actor=?1 WHERE operation_id=?2 AND policy='history.sources.tasks'",
                params![actor,visible["review"].as_str().unwrap()]).unwrap(),1);
        }
        Ok(())
    }).unwrap();
    assert!(f.ask(f.check(&visible)).await.is_err());
    let new = f.complete().await;
    f.write("UPDATE tasks SET state='done' WHERE run_id=?1");
    assert!(f.ask(f.check(&new)).await.is_err());
    assert!(f.ask(f.offer(QUERY)).await.is_err());
}

#[tokio::test]
async fn r1346_legacy_session_alias_does_not_leave_its_original_run() {
    let f = Mixed::build(&["objective", "sessions"], 1);
    f.host.with_store(|s|{
        assert_eq!(s.conn.execute("UPDATE sessions SET id='local-label' WHERE id=?1",
            ["sess-disp-11a0b6406cc84428bfcc000000000001"]).unwrap(),1);
        let stale=Index::load(s,f.id(1),Source::Sessions).unwrap().unwrap().status();
        apply(s,f.id(1),json!({"type":"start","source":"sessions","confirmed":true,"previous":binding(&stale)})).unwrap();
        let updated=Index::load(s,f.id(1),Source::Sessions).unwrap().unwrap().status();
        assert_eq!(search(s,f.id(1),&[binding(&updated)],QUERY).unwrap()[0]["entities"],json!(["local-label"]));
        Ok(())
    }).unwrap();
    let start = f.ask(f.offer(QUERY)).await.unwrap();
    let pending = f.ask(f.approve(&start)).await.unwrap();
    assert!(f.ask(f.approve(&pending)).await.is_err());
    assert!(f.ledger().is_empty());
}

#[tokio::test]
async fn r1346_limited_events_with_a_settled_run_preserve_coverage_and_global_limit() {
    let mut f = Mixed::build(&["objective", "events"], 1);
    f.write("UPDATE runs SET state='settled',settled_at=118 WHERE id=?1");
    f.members[1]["run"]["state"] = json!("settled");
    let page =
        f.host
            .with_store(|s| {
                let label = format!("{QUERY} {}", "x ".repeat(119));
                assert!(label.len() <= 256);
                s.atomic(|s| {
                    for i in 0..550 {
                        s.append_event(Some(f.id(1)), f.id(1), 1, &label, &json!({}), 120 + i)
                            .unwrap();
                    }
                    Ok(())
                })
                .unwrap();
                let status = |s: &OrchestrationStore| {
                    Index::load(s, f.id(1), Source::Events)
                        .unwrap()
                        .unwrap()
                        .status()
                };
                let old = status(s);
                apply(
                s,
                f.id(1),
                json!({"type":"start","source":"events","confirmed":true,"previous":binding(&old)}),
            ).unwrap();
                for _ in 0..20 {
                    let item = status(s);
                    if item["state"] != "partial" {
                        return Ok(item);
                    }
                    apply(
                        s,
                        f.id(1),
                        json!({"type":"continue","current":binding(&item)}),
                    )
                    .unwrap();
                }
                panic!("limited page not reached");
            })
            .unwrap();
    assert_eq!(page["state"], "limited");
    f.members[1]["index"] = page;
    let visible = f.complete().await;
    assert_eq!(
        visible["results"][1]["hits"]["entities"]
            .as_array()
            .unwrap()
            .len(),
        19
    );
    assert_eq!(visible["results"][1]["hits"]["more"], true);
    assert!(f.ask(f.check(&visible)).await.unwrap()["results"].is_null());
}
