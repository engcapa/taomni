//! Only the signed, disposable Mail migration fixture calls this path.
use super::*;
use taomni_mail_api::local_calendar::{DATABASE, DIRECTORY, MINUTE, VERSION};

async fn call(owner: &Arc<OrchestrationService>, context: &str, command: Value) -> Result<Value> {
    execute(
        owner.clone(),
        "main",
        Request {
            generation: "mail-fixture".into(),
            context: context.into(),
            command: serde_json::from_value(command).unwrap(),
        },
    )
    .await
}

async fn request(owner: &Arc<OrchestrationService>, context: &str, body: Value) -> Result<Value> {
    call(
        owner,
        context,
        json!({"type":"deviceCalendar","request":body}),
    )
    .await
}

async fn select(owner: &Arc<OrchestrationService>) -> (String, Value) {
    let context = Uuid::new_v4().to_string();
    let accounts = call(owner, &context, json!({"type":"accounts"}))
        .await
        .unwrap();
    assert_eq!(accounts["version"], VERSION);
    let one = &accounts["accounts"][0];
    assert_eq!(one["calendar"], false);
    let key = one["accountRef"].clone();
    let status = request(owner, &context, json!({"type":"status","accountRef":key}))
        .await
        .unwrap();
    assert!(status["pending"].is_null());
    (context, key)
}

async fn list(owner: &Arc<OrchestrationService>) -> (String, Value) {
    let (context, key) = select(owner).await;
    let review = request(
        owner,
        &context,
        json!({
            "type":"review","accountRef":key,"input":{"mode":"list"}
        }),
    )
    .await
    .unwrap();
    let result = request(
        owner,
        &context,
        json!({
            "type":"confirm","mode":"list","confirmed":true,"review":review["review"]
        }),
    )
    .await
    .unwrap();
    (context, result)
}

async fn totals(owner: &Arc<OrchestrationService>, start: i64, title: &str, expected: u64) {
    use taomni_mail_api::local_calendar::availability::DAY;
    let (context, key) = select(owner).await;
    let window = json!({"firstDayMs":start.div_euclid(DAY)*DAY,"days":2,"offsetMinutes":0,"fromMinute":0,"untilMinute":1440});
    let preview =
        json!({"type":"review","accountRef":key,"input":{"mode":"availability","window":window}});
    let first = request(owner, &context, preview.clone()).await.unwrap();
    assert_eq!(first["action"], "calendar.list");
    assert_eq!(
        first["calendar"],
        json!({"mode":"availability","window":window})
    );
    assert!(!first.to_string().contains(title));
    request(
        owner,
        &context,
        json!({"type":"dismiss","review":first["review"]}),
    )
    .await
    .unwrap();
    let fresh = request(owner, &context, preview).await.unwrap();
    assert_ne!(fresh["review"], first["review"]);
    let confirm = json!({"type":"confirmAvailability","window":window,"review":fresh["review"],"confirmed":true});
    let received = request(owner, &context, confirm.clone()).await.unwrap();
    assert_eq!(received["mode"], "availability");
    assert_eq!(received["summary"]["window"], window);
    assert!(!received.to_string().contains(title));
    let rows = received["summary"]["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows.iter()
            .map(|row| row["busyMinutes"].as_u64().unwrap())
            .sum::<u64>(),
        expected
    );
    for row in rows {
        assert_eq!(row.as_object().unwrap().len(), 3);
        assert_eq!(
            row["busyMinutes"].as_u64().unwrap() + row["freeMinutes"].as_u64().unwrap(),
            1440
        );
    }
    assert_eq!(
        call(owner, &context, json!({"type":"check"}))
            .await
            .unwrap()["current"],
        true
    );
    assert!(request(owner, &context, confirm).await.is_err());
}

pub(super) async fn exercise(owner: &Arc<OrchestrationService>, profile: &Path) {
    let path = profile.join("taomni.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    let original: String = db
        .query_row(
            "SELECT options_json FROM sessions WHERE id='default'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    db.execute(
        "UPDATE sessions SET options_json='{}' WHERE id='default'",
        [],
    )
    .unwrap();
    drop(db);
    assert_eq!(
        owner.subscribe("main").unwrap().settings["personalCalendar"],
        true
    );
    assert_eq!(
        owner.subscribe("other").unwrap().settings["personalCalendar"],
        false
    );
    let device = profile
        .join("plugins/mail/data")
        .join(DIRECTORY)
        .join(DATABASE);
    let (context, key) = select(owner).await;
    let title = "Only on this device";
    let start = now_ms() / MINUTE * MINUTE + 120 * MINUTE;
    let preview = || {
        json!({
            "type":"review","accountRef":key,
            "input":{"mode":"create","title":title,"offsetMinutes":345,"startMs":start,"endMs":start+30*MINUTE}
        })
    };
    let first = request(owner, &context, preview()).await.unwrap();
    assert_eq!(first["action"], "calendar.create");
    assert_eq!(first["calendar"]["event"]["title"], title);
    let dismiss = request(
        owner,
        &context,
        json!({"type":"dismiss","review":first["review"]}),
    )
    .await
    .unwrap();
    assert_eq!(dismiss["dismissed"], true);
    assert!(!device.exists());
    let second = request(owner, &context, preview()).await.unwrap();
    assert_ne!(first["review"], second["review"]);
    let save = json!({"type":"confirm","mode":"create","confirmed":true,"review":second["review"]});
    let created = request(owner, &context, save.clone()).await.unwrap();
    assert_eq!(created["status"], "created");
    assert!(!created.to_string().contains(title));
    assert!(device.is_file());
    assert!(request(owner, &context, save).await.is_err());
    totals(owner, start, title, 30).await;
    // Reopen the same host-owned storage with a different personal session.
    let (context, page) = list(owner).await;
    let rows = page["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["title"], title);
    assert_eq!(rows[0]["offsetMinutes"], 345);
    assert_eq!(rows[0]["startMs"], start);
    assert!(rows[0].get("id").is_none());
    let review = || json!({"type":"reviewRemoval","sourceReview":page["review"],"eventRef":rows[0]["eventRef"]});
    let approval = request(owner, &context, review()).await.unwrap();
    assert_eq!(approval["action"], "calendar.local.remove");
    request(
        owner,
        &context,
        json!({"type":"dismiss","review":approval["review"]}),
    )
    .await
    .unwrap();
    let fresh = request(owner, &context, review()).await.unwrap();
    assert_ne!(approval["review"], fresh["review"]);
    let remove =
        json!({"type":"confirm","mode":"remove","confirmed":true,"review":fresh["review"]});
    let deleted = request(owner, &context, remove.clone()).await.unwrap();
    assert_eq!(deleted["status"], "removed");
    assert!(request(owner, &context, remove).await.is_err());
    totals(owner, start, title, 0).await;
    let (context, empty) = list(owner).await;
    assert_eq!(empty["rows"], json!([]));
    call(owner, &context, json!({"type":"clear"}))
        .await
        .unwrap();
    // Keep the original legacy migration and account assertions independent.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE sessions SET options_json=?1 WHERE id='default'",
            [original],
        )
        .unwrap();
}
