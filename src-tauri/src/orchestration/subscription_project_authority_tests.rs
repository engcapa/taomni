use super::*;

#[test]
fn r536_project_origin_or_dispatch_event_substitution_never_creates_an_offer() {
    let scenarios = [
        ("UPDATE runs SET coordinator_principal='other' WHERE id=?1", "run"),
        ("UPDATE runs SET state='frozen' WHERE id=?1", "run"),
        ("UPDATE runs SET state='archived',settled_at=140 WHERE id=?1", "run"),
        ("UPDATE runs SET project_id='/forged' WHERE id=?1", "run"),
        ("UPDATE runs SET lead_agent='Claude Code' WHERE id=?1", "run"),
        ("UPDATE runs SET base_ref='new' WHERE id=?1", "run"),
        ("DELETE FROM events WHERE event_type='run.created' AND entity_id=?1", "run"),
        ("INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
          SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events
          WHERE event_type='run.created' AND entity_id=?1", "run"),
        ("UPDATE events SET projection_json=json_set(projection_json,'$.taskId','fake')
          WHERE entity_id=?1 AND event_type='dispatch.claimed'", "dispatch"),
        ("DELETE FROM events WHERE entity_id=?1 AND event_type='task.ready'", "task"),
        ("UPDATE tasks SET depth=1,parent_task_id=id WHERE id=?1", "task"),
        ("UPDATE dispatches SET environment_id='other' WHERE id=?1", "dispatch"),
        ("UPDATE tasks SET spec_json=json_set(spec_json,'$.kind','cron') WHERE id=?1", "task"),
        ("UPDATE tasks SET spec_json=json_set(spec_json,'$.triggerId','detached') WHERE id=?1", "task"),
        ("UPDATE tasks SET spec_json=json_set(spec_json,'$.deliveryId','webhook') WHERE id=?1", "task"),
        ("INSERT INTO automation_billing_pins(run_id,proof_key) VALUES(?1,'obsolete')", "run"),
    ];
    for (sql, key) in scenarios {
        let (d, other) = fx::data(1, OTHER, "Codex");
        let pending = fx::decision(&d);
        let target = match key {
            "run" => other.run,
            "task" => other.task,
            _ => other.dispatch,
        };
        assert_eq!(
            d.owner
                .store_guard()
                .unwrap()
                .conn
                .execute(sql, [target])
                .unwrap(),
            1,
            "{sql}"
        );
        assert!(!d.send("main", "budget.set", pending).ok, "{sql}");
        fx::denied(&d, fx::opening(&d));
    }
    for lead in ["unknown", "acp-v2", "codex:arbitrary-model"] {
        let (d, _) = fx::data(1, OTHER, lead);
        fx::denied(&d, fx::opening(&d));
    }
}

#[test]
fn r536_other_login_on_the_same_account_and_current_report_cannot_replace_the_original_proof() {
    let (d, _) = fx::seed_anchor(1);
    let mut another = d.f.identity();
    another["instance"] = json!("fresh-instance");
    another["proofId"] = json!("fresh-proof");
    fx::contribute(&d, OTHER, "Codex", &another);
    update(&d, 14);
    fx::denied(&d, fx::opening(&d));

    let (d, other) = fx::data(1, OTHER, "Codex");
    let earlier = fx::decision(&d);
    // A separately authenticated login from another dispatch can submit
    // the issuer's current report. It cannot stand in for the charges.
    let foreign: Identity = serde_json::from_value(another.clone()).unwrap();
    d.owner.commit(|s|{
        s.conn.execute("INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,
           grant_set_id,state,created_at,settled_at)
           VALUES('outside-scope',?1,2,'Claude Code','local','wt-other','other','settled',130,140)",
           [&other.task]).unwrap();
        s.bind_billing_identity("outside-scope","claude-code","other-login",Some(&foreign),131)?;
        s.conn.execute("INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,
              native_session_ref,workspace_identity,updated_at) VALUES('other-sess','outside-scope',
              'claude-code','fixture','verified-a','other-login','worktree',131)",[]).unwrap();
        Ok(())
    }).unwrap();
    attest(&d, "outside-scope", &another);
    let mut report = d.next.clone();
    report["dispatchId"] = json!("outside-scope");
    report["identity"] = another;
    report["revision"] = json!(2);
    d.install(&report);
    assert!(!d.send("main", "budget.set", earlier).ok);
    fx::denied(&d, fx::opening(&d));
}

#[test]
fn r536_wrong_desktop_device_or_scoped_principal_cannot_acquire_a_project_ticket() {
    let (d, _) = fx::data(1, OTHER, "Codex");
    let begin = json!({"type":"periodScan","operation":fx::opening(&d)});
    assert!(execute(&d.owner, "detached", d.owner.vault_epoch(), request(begin)).is_err());
    let terms = fx::decision(&d);
    let user = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let command = |request_id: String| OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id,
        command: "budget.set".into(),
        params: terms.clone(),
    };
    for reason in [
        "subject", "device", "window", "run", "dispatch", "epoch", "audience",
    ] {
        let mut principal = user.clone();
        match reason {
            "subject" => principal.subject = "different".into(),
            "device" => principal.device_id = None,
            "window" => principal.channel = "desktop:detached".into(),
            "run" => principal.run_id = Some(d.run.clone()),
            "dispatch" => principal.dispatch_id = Some("other".into()),
            "epoch" => principal.epoch = Some(9),
            "audience" => principal.audience = "other".into(),
            _ => unreachable!(),
        }
        assert!(
            !d.owner
                .execute(&principal, command(uuid::Uuid::new_v4().to_string()))
                .ok,
            "{reason}"
        );
        fx::preserved(&d);
    }
    unrelated(&d, "144");
    let id = uuid::Uuid::new_v4().to_string();
    let applied = d.owner.execute(&user, command(id.clone()));
    assert!(applied.ok, "{applied:?}");
    let repeated = d.owner.execute(&user, command(id));
    assert!(repeated.ok);
    assert_eq!(applied.result, repeated.result);
    assert!(
        !d.owner
            .execute(&user, command(uuid::Uuid::new_v4().to_string()))
            .ok
    );
    assert_eq!(fx::history(&d)["receipt"]["projects"], 2);
}

#[test]
fn r536_partial_pages_never_publish_project_identity_and_unrelated_writes_allow_a_fresh_check() {
    let (d, other) = fx::data(17, OTHER, "Codex");
    let page = step(&d, &fx::first(&d)).unwrap();
    assert_eq!(page["checked"], 16);
    assert_eq!(page["turns"], 18);
    assert_eq!(page["allProjects"], true);
    assert!(page.get("boundary").is_none());
    assert!(page.get("projects").is_none());
    assert!(!page.to_string().contains(&other.run));
    assert!(!page.to_string().contains("projectAlias"));
    unrelated(&d, "73");
    let ready = finish(&d, page);
    let proposed = fx::approved(&d, &ready);
    let another = step(&d, &fx::first(&d)).unwrap();
    assert!(!d.send("main", "budget.set", proposed).ok);
    assert_eq!(
        d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute(
                "DELETE FROM dispatch_billing_pins WHERE dispatch_id=?1",
                [&other.dispatch]
            )
            .unwrap(),
        1
    );
    assert!(step(&d, &another).map_or(true, |v| v["status"] == "absent"));
    fx::preserved(&d);
}

#[test]
fn r536_relock_withdrawal_corrections_and_new_project_charges_revoke_prepared_decisions() {
    for fault in [
        "lock", "cancel", "invoice", "period", "state", "new", "pin", "witness",
    ] {
        let (d, other) = fx::data(1, OTHER, "Codex");
        let value = fx::decision(&d);
        match fault {
            "lock" => {
                d.owner.on_vault_locked(now_ms()).unwrap();
                d.owner.on_vault_unlocked();
            }
            "cancel" => {
                op(&d,json!({"type":"cancel","ticket":value["subscriptionBoundary"]["batch"]["ticket"]})).unwrap();
            }
            "invoice" => invoice(
                &d.owner,
                &d.f,
                d.previous["dispatchId"].as_str().unwrap(),
                2,
                7,
            ),
            "period" => {
                let mut report = d.next.clone();
                report["revision"] = json!(2);
                d.install(&report);
            }
            "state" => {
                d.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "UPDATE runs SET state='settled',settled_at=170 WHERE id=?1",
                        [other.run],
                    )
                    .unwrap();
            }
            "new" => {
                fx::contribute(&d, "another", "Claude Code", &d.f.identity());
            }
            "pin" => {
                d.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "DELETE FROM dispatch_billing_pins WHERE dispatch_id=?1",
                        [other.dispatch],
                    )
                    .unwrap();
            }
            "witness" => {
                d.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "DELETE FROM settings WHERE key GLOB 'provider.witness.v1.*'",
                        [],
                    )
                    .unwrap();
            }
            _ => unreachable!(),
        }
        assert!(!d.send("main", "budget.set", value).ok, "{fault}");
        fx::preserved(&d);
    }
}

#[test]
fn r536_project_audit_failure_rolls_back_renewal_and_requires_a_new_review() {
    let (d, _) = fx::data(1, OTHER, "Codex");
    let request = fx::decision(&d);
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER stop_project_receipt BEFORE INSERT ON audit_log
           WHEN NEW.policy='billing.subscription.account-projects.v1'
           BEGIN SELECT RAISE(ABORT,'stop'); END;",
        )
        .unwrap();
    assert!(!d.send("main", "budget.set", request.clone()).ok);
    fx::preserved(&d);
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch("DROP TRIGGER stop_project_receipt")
        .unwrap();
    assert!(!d.send("main", "budget.set", request).ok);
    assert!(d.send("main", "budget.set", fx::decision(&d)).ok);
    assert_eq!(fx::history(&d)["receipt"]["projects"], 2);
}
