use super::*;

struct Data {
    f: Fixture,
    svc: OrchestrationService,
    dispatch: String,
    epoch: i64,
    now: i64,
    tmp: tempfile::TempDir,
}

impl Data {
    fn new(turns: usize, bound: bool) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let f = Fixture::new();
        provision(tmp.path(), &f, None, f.identity(), b"test-owner");
        provision(tmp.path(), &f, Some("another"), second(&f), b"test-other");
        let svc = OrchestrationService::open_persistent(tmp.path(), "g").unwrap();
        let now = now_ms() - 60000;
        let (dispatch, epoch)=svc.commit(|s| {
            let (run,_) = s.create_run("desktop-human",&CreateRunParams{
                project_id:"evidence".into(),base_ref:"main".into(),objective:"inspect".into(),
                lead_agent:"Claude Code".into(),policy_ref:None
            },now)?;
            for scope in [SCOPE,"account:verified-a","account:account-two"] {
                s.set_budget_policy(scope,10000,None,now)?;
            }
            s.create_task(&CreateTaskParams{
                run_id:run,title:"metered".into(),agent_id:"Claude Code".into(),parent_task_id:None,
                depends_on:vec![],spec:json!({"estimatedTurnNano":"20","turnMode":"strict","accountScope":"account-two"}),
                requested_scope:vec!["worktree:read".into()],branch:None,
            },now)?;
            let (claim, pin)=gate::claim(s,true,now+1)?.unwrap();
            assert!(pin.is_some());
            let id=claim.dispatch_id;
            assert_eq!(s.query_budget_status("account:verified-a")?.reserved_nano,"20");
            assert_eq!(s.query_budget_status("account:account-two")?.reserved_nano,"0");
            if bound {
                s.mark_dispatch_active(&id, now+2)?;
                let identity: Identity=serde_json::from_value(f.identity()).unwrap();
                s.bind_billing_identity(&id,PROVIDER,"session",Some(&identity),now+3)?;
                s.conn.execute(
                    "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
                     VALUES('provider-session',?1,'claude-code','fixture','same-label','session','worktree',?2)",
                    params![id,now+3]
                ).unwrap();
                s.record_reservation_request_link(&id,"turn-1",Some("turn-1"),Some("native"),Some("request-1"),now+3)?;
            }
            for n in 2..=turns {
                let turn=format!("turn-{n}");
                s.reserve_budget_turn(SCOPE,&id,&turn,Some(25),true,now+4)?;
                s.reserve_budget_turn("account:verified-a",&id,&turn,Some(20),true,now+4)?;
                if bound {
                    s.record_reservation_request_link(&id,&turn,Some(&turn),Some(&format!("native-{n}")),Some(&format!("request-{n}")),now+4)?;
                }
            }
            Ok((id,claim.epoch))
        }).unwrap();
        Self {
            f,
            svc,
            dispatch,
            epoch,
            now,
            tmp,
        }
    }

    fn request(&self, index: usize, cursor: Value) -> Value {
        let report = catalog(&self.svc);
        json!({"generation":"g","provider":PROVIDER,"evidence":{
            "review":report["review"],"slotRef":report["items"][index]["slotRef"],"cursor":cursor}})
    }

    fn read(&self, request: Value) -> Result<Value, OrchestrationError> {
        accounts::execute(
            &self.svc,
            "main",
            self.svc.vault_epoch(),
            serde_json::from_value(request).unwrap(),
        )
    }

    fn page(&self, index: usize) -> Value {
        self.read(self.request(index, Value::Null)).unwrap()
    }

    fn fence(&self, confirmed: bool) {
        self.svc
            .commit(|s| {
                s.fence_stopped_actor(
                    &self.dispatch,
                    Some(self.epoch),
                    &exit(confirmed),
                    self.now + 6,
                )
            })
            .unwrap();
    }

    fn bill(&self, revision: i64) {
        let mut raw = self.f.invoice(&self.dispatch);
        raw["profileGeneration"] = json!("g");
        raw["cycleStartMs"] = json!(self.now);
        raw["cycleEndMs"] = json!(self.now + 30000);
        raw["meteredAtMs"] = json!(self.now + 4);
        raw["issuedAtMs"] = json!(self.now + 7 + revision);
        raw["revision"] = json!(revision);
        raw["currency"] = json!("EUR");
        raw["usdSettlement"] = json!({"quote":{"quoteId":"exact","effectiveAtMs":self.now,
            "usdNumerator":"2","sourceDenominator":"1"},"grossNano":"50","totalNano":"34"});
        self.svc
            .store_guard()
            .unwrap()
            .import_statement(
                &AuthenticatedPrincipal::desktop_human("main", now_ms()),
                &json!({"statement":self.f.sign(trust::INVOICE_DOMAIN,&raw)}),
                false,
                now_ms(),
            )
            .unwrap();
    }

    fn sql(&self, sql: &str) {
        let s = self.svc.store_guard().unwrap();
        assert!(s.conn.execute(sql, []).unwrap() > 0);
    }
}

#[test]
fn r361_real_claim_remains_on_the_original_account_before_and_after_switch() {
    let d = Data::new(1, false);
    let original = d.page(0);
    assert_eq!(original["total"], 1);
    let row = &original["items"][0];
    assert_eq!(row["bound"], false);
    assert_eq!(row["status"], "reserved");
    assert_eq!(row["scopes"], 2);
    assert_eq!(row["heldScopes"], 2);
    assert_eq!(row["maxHoldNano"], "20");
    assert_eq!(row["records"], 0);
    assert!(row["settledNano"].is_null() && row["invoice"].is_null());
    assert_eq!(d.page(1)["total"], 0);
    let stale = d.request(0, Value::Null);
    let prior = catalog(&d.svc);
    let next = accounts::execute(&d.svc, "main", d.svc.vault_epoch(), choose(&prior, 1)).unwrap();
    assert!(d.read(stale).is_err());
    assert_eq!(d.page(0)["items"], original["items"]);
    assert_eq!(d.page(1)["total"], 0);
    assert_eq!(catalog(&d.svc), next);
    let wire = original.to_string();
    for hidden in [
        d.dispatch.as_str(),
        "verified-a",
        "account-two",
        "another",
        "test-owner",
        "proof-7",
        "test-issuer",
        "turn-1",
        "provider-login",
    ] {
        assert!(!wire.contains(hidden), "{wire}");
    }
}

#[test]
fn r361_signed_foreign_charge_survives_missing_usage_and_is_distinct_from_a_hold() {
    let d = Data::new(1, true);
    d.fence(false);
    let pending = d.page(0);
    assert_eq!(pending["items"][0]["status"], "unknown");
    assert!(pending["items"][0]["invoice"].is_null());
    d.bill(1);
    let held = d.page(0);
    let item = &held["items"][0];
    assert_eq!(item["invoice"]["currency"], "EUR");
    assert_eq!(item["invoice"]["totalNano"], "17");
    assert_eq!(item["invoice"]["budgetNano"], "34");
    assert_eq!(item["maxHoldNano"], "34");
    assert_eq!(item["heldScopes"], 2);
    assert_eq!(item["records"], 0);
    assert!(item["settledNano"].is_null());
    d.fence(true);
    d.bill(2);
    let settled = d.page(0);
    let item = &settled["items"][0];
    assert_eq!(item["status"], "settled");
    assert_eq!(item["invoice"]["revision"], "2");
    assert_eq!(item["settledNano"], "34");
    assert_eq!(item["heldScopes"], 0);
    assert_eq!(item["records"], 0);
    assert!(item["maxHoldNano"].is_null());
    assert_eq!(settled["total"], 1);
    assert_eq!(settled["items"][0]["turnRef"], held["items"][0]["turnRef"]);
    let count = d.svc.store_guard().unwrap().conn.total_changes();
    assert_eq!(d.page(0), settled);
    assert_eq!(d.svc.store_guard().unwrap().conn.total_changes(), count);
    d.sql("DELETE FROM fenced_turn_final_costs");
    assert!(d.read(d.request(0, Value::Null)).is_err());
}

#[test]
fn r361_duplicate_scope_holds_do_not_duplicate_usage_and_contradictory_records_remain_unassigned() {
    let d = Data::new(2, true);
    let add = |id: &str, account: &str, turn: &str, request: &str| {
        d.svc.store_guard().unwrap().conn.execute(
            "INSERT INTO usage_records(record_key,source_kind,provider_instance,account_scope,model,
             session_id,turn_id,request_id,dispatch_id,usage_quality,price_quality,observed_at_ms,updated_at_ms)
             VALUES(?1,'scan','claude-code',?2,'model','session',?3,?4,?5,'exact','unknown',?6,?6)",
            params![id,account,turn,request,d.dispatch,d.now]
        ).unwrap();
    };
    add("one", "same-label", "native", "request-1");
    add("two", "same-label", "turn-2", "request-2");
    add("three", "same-label", "native-2", "request-2");
    let page = d.page(0);
    assert_eq!(page["total"], 2);
    assert_eq!(page["items"][0]["records"], 1);
    assert_eq!(page["items"][1]["records"], 2);
    assert_eq!(page["items"][1]["maxHoldNano"], "25");
    assert_eq!(page["items"][0]["unassignedOnDispatch"], false);
    add("wrong", "different", "native", "request-1");
    add("conflict", "same-label", "native", "request-2");
    let changed = d.page(0);
    assert_eq!(changed["items"][0]["records"], 1);
    assert_eq!(changed["items"][1]["records"], 2);
    assert_eq!(changed["items"][0]["unassignedOnDispatch"], true);
    assert_eq!(changed["items"][1]["unassignedOnDispatch"], true);
    assert_eq!(d.page(1)["total"], 0);
}

#[test]
fn r361_same_account_successor_shows_the_historical_instance_without_relabeling_it() {
    let d = Data::new(1, true);
    let first = d.page(0);
    let mut next = d.f.identity();
    next["generation"] = json!(4);
    next["proofId"] = json!("updated");
    provision(
        d.tmp.path(),
        &d.f,
        Some("replacement"),
        next,
        b"replacement",
    );
    let c = catalog(&d.svc);
    let index = c["items"]
        .as_array()
        .unwrap()
        .iter()
        .position(|item| {
            item["rotateAtMs"].is_number()
                || (item["credentialGeneration"] == "4"
                    && item["accountAlias"] == first["accountAlias"])
        })
        .unwrap();
    let history = d.page(index);
    assert_eq!(history["accountAlias"], first["accountAlias"]);
    assert_eq!(history["items"][0]["credentialGeneration"], "3");
    assert_eq!(history["items"][0]["sameCredential"], false);
    assert_eq!(first["items"][0]["sameCredential"], true);
    assert_eq!(history["items"][0]["turnRef"], first["items"][0]["turnRef"]);
    let review = d.request(index, Value::Null);
    provision(
        d.tmp.path(),
        &d.f,
        Some("replacement"),
        second(&d.f),
        b"other",
    );
    assert!(d.read(review).is_err());
    assert_eq!(catalog(&d.svc)["items"][0]["active"], true);
}

#[test]
fn r361_cursor_is_scoped_to_one_login_and_one_reservation_snapshot() {
    let d = Data::new(9, true);
    let first = d.page(0);
    assert_eq!(first["total"], 9);
    assert_eq!(first["items"].as_array().unwrap().len(), 8);
    let cursor = first["next"].clone();
    assert_eq!(cursor["offset"], 8);
    let next = d.request(0, cursor.clone());
    assert!(d.read(d.request(1, cursor.clone())).is_err());
    let mut fake = next.clone();
    fake["evidence"]["cursor"]["offset"] = json!(7);
    assert!(d.read(fake).is_err());
    d.svc
        .store_guard()
        .unwrap()
        .set_budget_policy("source:codex", 50, None, d.now + 10)
        .unwrap();
    let last = d.read(next.clone()).unwrap();
    assert_eq!(last["offset"], 8);
    assert_eq!(last["items"].as_array().unwrap().len(), 1);
    assert!(last["next"].is_null());
    assert!(
        first["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["turnRef"] != last["items"][0]["turnRef"])
    );
    d.svc
        .store_guard()
        .unwrap()
        .settle_budget_turn(SCOPE, &d.dispatch, "turn-1", 30, "unknown", d.now + 11)
        .unwrap();
    assert!(d.read(next).is_err());
    let fresh = d.page(0);
    assert_eq!(fresh["items"][0]["status"], "mixed");
    assert_eq!(fresh["items"][0]["maxHoldNano"], "30");
}

#[test]
fn r361_not_a_mutation_path_and_no_stale_authentication_or_missing_session_can_pass() {
    let d = Data::new(1, true);
    let query = d.request(0, Value::Null);
    let epoch = d.svc.vault_epoch();
    let mut forged = query.clone();
    forged["evidence"]["account"] = json!("verified-a");
    assert!(serde_json::from_value::<accounts::Request>(forged).is_err());
    let mut combined = query.clone();
    combined["activate"] = json!({"slotRef":query["evidence"]["slotRef"],"review":query["evidence"]["review"],"confirmed":true});
    assert!(d.read(combined).is_err());
    assert!(
        accounts::execute(
            &d.svc,
            "detached",
            epoch,
            serde_json::from_value(query.clone()).unwrap()
        )
        .is_err()
    );
    d.svc.on_vault_locked(now_ms()).unwrap();
    assert!(d.read(query.clone()).is_err());
    d.svc.on_vault_unlocked();
    assert!(
        accounts::execute(
            &d.svc,
            "main",
            epoch,
            serde_json::from_value(query.clone()).unwrap()
        )
        .is_err()
    );
    assert!(d.read(query).is_err());
    d.sql("UPDATE sessions SET native_session_ref='other'");
    assert!(d.read(d.request(0, Value::Null)).is_err());
    d.sql("UPDATE sessions SET native_session_ref='session'");
    d.sql("DELETE FROM settings WHERE key GLOB 'provider.witness.v1.*'");
    assert!(d.read(d.request(0, Value::Null)).is_err());
    let fresh = d.request(0, Value::Null);
    d.f.pin(true);
    assert!(d.read(fresh).is_err());
}

#[test]
fn r381_late_login_link_restores_original_hold_without_charging_the_new_account() {
    check_late_login_hold("scan", Some("native-b"), "request-b");
}

#[test]
fn r2409_late_duplicate_request_keeps_the_original_signed_floor_off_the_second_account() {
    check_late_login_hold("claude_jsonl", None, "request-1");
}

fn check_late_login_hold(source: &str, old_turn: Option<&str>, late_request: &str) {
    let d = Data::new(1, true);
    d.fence(false);
    d.bill(1);
    d.fence(true);
    // The second account can supply either a conflicting native turn or
    // the very same provider request as a transcript with no turn.
    let now = d.now + 15000;
    d.svc.commit(|s| {
        s.conn.execute(
            "INSERT INTO usage_records(record_key,source_kind,provider_instance,account_scope,model,
             session_id,turn_id,request_id,dispatch_id,usage_quality,price_quality,reported_cost_nano,input_tokens,observed_at_ms,updated_at_ms)
             VALUES('legacy',?3,'claude-code','same-label','model','session',?4,'request-1',?1,'confirmed','unknown','2',4,?2,?2)",
            params![d.dispatch,now,source,old_turn]
        ).unwrap();
        s.reconcile_dispatch_budgets_from_ledger(&d.dispatch,now)
    }).unwrap();
    let before = d.page(0);
    assert_eq!(before["items"][0]["records"], 1);
    assert_eq!(before["items"][0]["settledNano"], "34");
    let prior = catalog(&d.svc);
    accounts::execute(&d.svc, "main", d.svc.vault_epoch(), choose(&prior, 1)).unwrap();
    let other=d.svc.commit(|s|{
        let (run,_) = s.create_run("desktop-human",&CreateRunParams{
            project_id:"second".into(),base_ref:"main".into(),objective:"second account".into(),
            lead_agent:"Claude Code".into(),policy_ref:None
        },now+1)?;
        s.create_task(&CreateTaskParams{
            run_id:run,title:"second".into(),agent_id:"Claude Code".into(),parent_task_id:None,
            depends_on:vec![],spec:json!({"estimatedTurnNano":"20","turnMode":"strict","accountScope":"verified-a"}),
            requested_scope:vec!["worktree:read".into()],branch:None,
        },now+2)?;
        let (claim,pin)=gate::claim(s,true,now+3)?.unwrap();
        assert!(pin.is_some());
        let id=claim.dispatch_id;
        assert_ne!(id,d.dispatch);
        s.mark_dispatch_active(&id,now+4)?;
        let identity:Identity=serde_json::from_value(second(&d.f)).unwrap();
        s.bind_billing_identity(&id,PROVIDER,"session",Some(&identity),now+5)?;
        s.conn.execute(
            "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
             VALUES('provider-session-two',?1,'claude-code','fixture','same-label','session','second',?2)",
            params![id,now+5]
        ).unwrap();
        s.record_reservation_request_link(&id,"turn-1",Some("turn-1"),Some("native-b"),Some(late_request),now+6)?;
        Ok(id)
    }).unwrap();
    for pass in 0..2 {
        if pass == 1 {
            d.svc
                .commit(|s| s.reconcile_all_settled_dispatch_budgets(now + 10))
                .unwrap();
        }
        let old = d.page(0);
        let first = &old["items"][0];
        assert_eq!(first["turnRef"], before["items"][0]["turnRef"]);
        assert_eq!(first["records"], 0);
        assert_eq!(first["unassignedOnDispatch"], true);
        assert_eq!(first["status"], "unknown");
        assert_eq!(first["maxHoldNano"], "34");
        assert_eq!(first["invoice"]["totalNano"], "17");
        assert!(first["settledNano"].is_null());
        let next = d.page(1);
        let second = &next["items"][0];
        assert_eq!(second["records"], 0);
        assert_eq!(second["status"], "reserved");
        assert!(second["invoice"].is_null());
        let s = d.svc.store_guard().unwrap();
        let owner: String = s
            .conn
            .query_row(
                "SELECT dispatch_id FROM usage_records WHERE record_key='legacy'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_ne!(owner, other);
        assert_eq!(owner, d.dispatch);
        assert_eq!(
            s.query_budget_status("account:verified-a")
                .unwrap()
                .unknown_nano,
            "34"
        );
        assert_eq!(
            s.query_budget_status("account:account-two")
                .unwrap()
                .reserved_nano,
            "20"
        );
        let summary = s
            .usage_summary_for(
                &json!({"timezoneName":"UTC","dispatchAttribution":true,"generation":"g"}),
                now + 10,
            )
            .unwrap();
        assert_eq!(summary.total_tokens, 4);
        assert_eq!(summary.dispatch_attribution.unwrap().disputed_records, 1);
    }
}

#[test]
fn r1481_account_cursor_rejects_an_attached_record_and_a_same_timestamp_correction() {
    let d = Data::new(9, true);
    let next = |page: &Value| d.request(0, page["next"].clone());
    let first = d.page(0);
    d.svc.store_guard().unwrap().conn.execute(
        "INSERT INTO usage_records(record_key,source_kind,provider_instance,account_scope,model,
          session_id,turn_id,request_id,dispatch_id,usage_quality,price_quality,observed_at_ms,updated_at_ms)
          VALUES('example','claude_jsonl','claude-code','same-label','model',
             'session','native','request-1',?1,'confirmed','unknown',?2,?2)",
        params![d.dispatch,d.now]
    ).unwrap();
    assert!(d.read(next(&first)).is_err());
    let revised = d.page(0);
    assert_eq!(revised["items"][0]["records"], 1);
    assert_eq!(d.read(next(&revised)).unwrap()["offset"], 8);
    d.sql("UPDATE usage_records SET input_tokens=17 WHERE record_key='example'");
    assert!(d.read(next(&revised)).is_err());
    let corrected = d.page(0);
    assert_eq!(corrected["items"][0]["records"], 1);
    assert_ne!(corrected["next"], revised["next"]);
    d.sql("UPDATE usage_records SET account_scope='another' WHERE record_key='example'");
    assert!(d.read(next(&corrected)).is_err());
    let unlinked = d.page(0);
    assert_eq!(unlinked["items"][0]["records"], 0);
    assert_eq!(unlinked["items"][0]["unassignedOnDispatch"], true);
}
