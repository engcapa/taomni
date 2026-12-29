use super::*;
use wire::{DAY, Report};
const UTC: i64 = 1_796_083_200_000;
const NOW: i64 = UTC + 4 * DAY;

fn selection(provider: &str, project: &str) -> Selection {
    serde_json::from_value(
        json!({"provider":provider,"project":project,"startMs":UTC,"endMs":UTC+3*DAY}),
    )
    .unwrap()
}

fn openai(day: i64, amount: &str, next: Option<&str>) -> Vec<u8> {
    let row = json!({"object":"organization.costs.result","amount":{"value":"decimal","currency":"usd"},
        "list_amount":null,"project_id":"proj_test","api_key_id":null,"line_item":null});
    json!({"object":"page","has_more":next.is_some(),"next_page":next,"data":[
        {"object":"bucket","start_time":UTC/1000+day*86400,"end_time":UTC/1000+(day+1)*86400,
         "results":[row]}]})
    .to_string()
    .replace("\"decimal\"", amount)
    .into_bytes()
}

fn claude() -> Value {
    json!({"data_refreshed_at":"2026-12-03T06:10:00Z","next_page":null,"has_more":false,"data":[{
        "starting_at":"2026-12-02T00:00:00Z","ending_at":"2026-12-03T00:00:00Z",
        "group":{"workspace_id":"wrkspc_team","actor":null,"model":null},
        "cost":{"currency":"USD","amount":"123.450000","list_amount":"200.000000","requests":3}
    }]})
}

#[test]
fn r212_cost_reports_preserve_exact_signs_and_missing_days_without_zero_filling() {
    let plan = selection("openai", "proj_test");
    let mut report = Report::default();
    assert_eq!(
        report
            .accept(
                &plan,
                &openai(0, "9007199254740993.000000001", Some("p-1")),
                NOW
            )
            .unwrap()
            .as_deref(),
        Some("p-1")
    );
    assert_eq!(
        report
            .accept(&plan, &openai(2, "-1e-9", None), NOW)
            .unwrap(),
        None
    );
    assert!(report.accept(&plan, &openai(1, "1", None), NOW).is_err());
    let result = report.summary(&plan).unwrap();
    assert_eq!(result["amountNano"], "9007199254740993000000000");
    assert_eq!(result["days"][2]["amountNano"], "-1");
    assert!(result["days"][1]["amountNano"].is_null());
    assert_eq!(result["reportedDays"], 2);
    assert!(result["listNano"].is_null());
    assert!(!result.to_string().contains("proj_test"));
    let mut report = Report::default();
    report
        .accept(
            &plan,
            br#"{"object":"page","has_more":false,"next_page":null,"data":[]}"#,
            NOW,
        )
        .unwrap();
    let blank = report.summary(&plan).unwrap();
    assert_eq!(blank["reportedDays"], 0);
    assert_eq!(blank["amountNano"], Value::Null);
    let mut report = Report::default();
    report.accept(&plan, &openai(0, "0", None), NOW).unwrap();
    assert_eq!(report.summary(&plan).unwrap()["days"][0]["amountNano"], "0");
}

#[test]
fn r212_cost_pages_reject_mixed_projects_invalid_units_and_replayed_or_incomplete_pages() {
    let plan = selection("openai", "proj_test");
    for body in [
        openai(-1, "1", None),
        openai(3, "1", None),
        openai(0, "\"1\"", None),
        openai(0, "0.0000000001", None),
        openai(0, "1", Some("p\n")),
        openai(0, "1", Some("")),
    ] {
        assert!(Report::default().accept(&plan, &body, NOW).is_err());
    }
    let original = String::from_utf8(openai(0, "1", None)).unwrap();
    for (from, to) in [
        ("proj_test", "proj_other"),
        ("usd", "cny"),
        ("1796083200", "1796083201"),
        ("1796169600", "1796169700"),
        ("organization.costs.result", "organization.usage.result"),
        ("\"line_item\":null", "\"line_item\":\"other\""),
        ("\"has_more\":false", "\"has_more\":true"),
    ] {
        let raw = original.replace(from, to);
        assert_ne!(raw, original);
        assert!(
            Report::default()
                .accept(&plan, raw.as_bytes(), NOW)
                .is_err(),
            "{from}"
        );
    }
    for bad in [openai(0, "2", None), openai(1, "2", Some("p"))] {
        let mut report = Report::default();
        report
            .accept(&plan, &openai(0, "1", Some("p")), NOW)
            .unwrap();
        assert!(report.accept(&plan, &bad, NOW).is_err());
        assert!(report.summary(&plan).is_err());
    }
}

#[test]
fn r212_claude_costs_validate_workspace_snapshot_and_cents_without_inferring_credits() {
    let plan = selection("anthropic", "wrkspc_team");
    let mut report = Report::default();
    report
        .accept(&plan, claude().to_string().as_bytes(), NOW)
        .unwrap();
    let result = report.summary(&plan).unwrap();
    assert_eq!(result["days"][1]["amountNano"], "1234500000");
    assert_eq!(result["listNano"], "2000000000");
    assert_eq!(result["reportedDays"], 1);
    assert_eq!(result["refreshedAtMs"], UTC + 2 * DAY + 22_200_000);
    assert!(result["days"][0]["listNano"].is_null());
    for (key, value) in [
        ("/data/0/group/workspace_id", json!("wrkspc_other")),
        ("/data/0/group/model", json!("different breakdown")),
        ("/data/0/cost/amount", json!(10)),
        ("/data/0/cost/currency", json!("EUR")),
        ("/data/0/starting_at", json!("2026-12-02T00:00:00.0001Z")),
        ("/data_refreshed_at", json!("2027-01-01T00:00:00Z")),
    ] {
        let mut response = claude();
        *response.pointer_mut(key).unwrap() = value;
        assert!(
            Report::default()
                .accept(&plan, response.to_string().as_bytes(), NOW)
                .is_err(),
            "{key}"
        );
    }
    let mut report = Report::default();
    let mut page = claude();
    page["next_page"] = json!("second");
    page["has_more"] = json!(true);
    report
        .accept(&plan, page.to_string().as_bytes(), NOW)
        .unwrap();
    page["data_refreshed_at"] = json!("2026-12-03T06:11:00Z");
    page["data"] = json!([]);
    page["next_page"] = Value::Null;
    page["has_more"] = json!(false);
    assert!(
        report
            .accept(&plan, page.to_string().as_bytes(), NOW)
            .is_err()
    );
}

#[test]
fn r212_cost_ranges_require_closed_utc_days_and_typed_project_ids() {
    let plan = selection("openai", "proj_test");
    plan.validate(NOW).unwrap();
    for item in [
        selection("openai", "wrkspc_test"),
        selection("openai", "proj_"),
        selection("anthropic", "proj_test"),
        selection("anthropic", "wrkspc_a?model=*"),
    ] {
        assert!(item.validate(NOW).is_err());
    }
    for (start, end) in [
        (UTC, UTC),
        (UTC + 1, UTC + DAY),
        (UTC, UTC + 5 * DAY),
        (UTC - 32 * DAY, UTC),
        (i64::MIN, UTC),
        (-DAY, 0),
    ] {
        let changed: Selection =
            serde_json::from_value(json!({"provider":"openai","project":"proj_example",
            "startMs":start,"endMs":end}))
            .unwrap();
        assert!(changed.validate(NOW).is_err());
    }
    for unsafe_route in [
        "http://user:pass@host",
        "http://host/?key=abc",
        "file:///unsafe",
        "http://host:0",
    ] {
        assert!(
            Choice::Custom {
                url: unsafe_route.into()
            }
            .validate()
            .is_err()
        );
    }
}

fn request(verb: Value) -> Request {
    serde_json::from_value(json!({"generation":"g","command":verb})).unwrap()
}
fn preview() -> Request {
    let end = now_ms() / DAY * DAY;
    request(
        json!({"type":"review","selection":{"provider":"openai","project":"proj_daily",
        "startMs":end-DAY,"endMs":end},"route":{"mode":"direct"}}),
    )
}

#[tokio::test]
async fn r212_cost_reviews_bind_main_window_generation_exact_owner_and_vault_without_network() {
    let dir = tempfile::tempdir().unwrap();
    let owner = Arc::new(OrchestrationService::open_persistent(dir.path(), "g").unwrap());
    let observer = Arc::new(OrchestrationService::open_read_only(dir.path(), "g").unwrap());
    assert!(execute(observer, "main", preview()).await.is_err());
    assert!(execute(owner.clone(), "other", preview()).await.is_err());
    let mut bad = preview();
    bad.generation = "foreign".into();
    assert!(execute(owner.clone(), "main", bad).await.is_err());
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    let view = execute(owner.clone(), "main", preview()).await.unwrap();
    assert_eq!(view["route"]["mode"], "settings");
    assert_eq!(view["job"]["route"]["mode"], "direct");
    assert_eq!(view["job"]["status"], "pending");
    assert!(execute(owner.clone(), "main", preview()).await.is_err());
    assert!(
        execute(
            owner.clone(),
            "main",
            request(json!({"type":"cancel","review":"unrelated"}))
        )
        .await
        .is_err()
    );
    let review = &view["job"]["review"];
    let invalid_key =
        request(json!({"type":"start","review":review,"confirmed":true,"key":"invalid"}));
    assert!(execute(owner.clone(), "main", invalid_key).await.is_err());
    assert_eq!(
        execute(owner.clone(), "main", request(json!({"type":"status"})))
            .await
            .unwrap(),
        view
    );
    let cancel = request(json!({"type":"cancel","review":review}));
    assert_eq!(
        execute(owner.clone(), "main", cancel).await.unwrap()["job"]["status"],
        "cancelled"
    );
    let clear = request(json!({"type":"clear","review":review}));
    assert!(execute(owner.clone(), "main", clear).await.unwrap()["job"].is_null());
    execute(owner.clone(), "main", preview()).await.unwrap();
    owner.on_vault_locked(now_ms()).unwrap();
    assert!(execute(owner.clone(), "main", preview()).await.is_err());
    owner.on_vault_unlocked();
    assert!(dispatch(&owner, epoch, preview()).is_err());
    assert!(
        execute(owner.clone(), "main", request(json!({"type":"status"})))
            .await
            .unwrap()["job"]
            .is_null()
    );
    assert!(
        serde_json::from_value::<Request>(
            json!({"generation":"g","command":{"type":"status","url":"https://elsewhere.invalid"}})
        )
        .is_err()
    );
}

#[test]
fn r212_cost_cancellation_discards_a_completed_body_and_preserves_only_the_independent_route() {
    let dir = tempfile::tempdir().unwrap();
    let owner = Arc::new(OrchestrationService::open_persistent(dir.path(), "g").unwrap());
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    let initial = dispatch(&owner, epoch, preview()).unwrap();
    let review = initial["job"]["review"].as_str().unwrap().to_owned();
    let transfer = owner
        .cost_reports
        .access(epoch, |slot| {
            let job = current(slot, &review)?;
            let Phase::Pending(route) = &job.state else {
                panic!()
            };
            let transfer = Transfer {
                id: review.clone(),
                epoch,
                owner: Arc::downgrade(&owner),
                route: route.clone(),
                selection: job.selection.clone(),
                stop: CancellationToken::new(),
            };
            job.state = Phase::Reading(transfer.stop.clone());
            Ok(transfer)
        })
        .unwrap();
    owner
        .commit_admitted(COMMAND, epoch, |store| save(store, &Choice::Direct))
        .unwrap();
    transfer
        .update(|job| {
            job.bytes = 123;
            job.pages = 1;
        })
        .unwrap();
    assert!(change(&owner, epoch, &review, true).is_err());
    change(&owner, epoch, &review, false).unwrap();
    assert!(transfer.stop.is_cancelled());
    let before = present(&owner, epoch, "g").unwrap();
    assert_eq!(before["job"]["status"], "cancelling");
    assert_eq!(before["job"]["bytes"], 123);
    assert_eq!(before["route"]["mode"], "direct");
    transfer.finish(Ok(json!({"private":"never visible"})));
    let after = present(&owner, epoch, "g").unwrap();
    assert_eq!(after["job"]["status"], "cancelled");
    assert!(after["job"]["summary"].is_null());
    assert!(transfer.update(|job| job.pages += 1).is_err());
    change(&owner, epoch, &review, true).unwrap();
    drop(owner);
    let next = OrchestrationService::open_persistent(dir.path(), "g").unwrap();
    let saved = present(&next, next.capture_request_epoch(COMMAND).unwrap(), "g").unwrap();
    assert!(saved["job"].is_null());
    assert_eq!(saved["route"]["mode"], "direct");
    let count=next.with_store(|s|Ok(s.conn.query_row("SELECT COUNT(*) FROM settings WHERE key IN ('model.route.v1','usage_pricing_route')",[],|r|r.get::<_,i64>(0)).unwrap())).unwrap();
    assert_eq!(count, 0);
}
