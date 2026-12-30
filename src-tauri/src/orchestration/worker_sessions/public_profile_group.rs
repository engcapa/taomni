//! The grouped plan composes only the exact original owner decisions.
//! Exercise actual owner IPC decoding, the live broker and terminal receipts.
use super::*;

fn pair(local: &Local) -> [String; 2] {
    [local.save("Atlas local"), local.save("Beacon lab")]
}

fn body(local: &Local, command: Value) -> Value {
    let mut request = local.body(command);
    request["type"] = json!("shareNames");
    request
}

fn names(local: &Local, command: Value) -> Result<Value> {
    local.owner(body(local, command))
}

fn preview(local: &Local, ids: &[String]) -> Result<Value> {
    names(
        local,
        json!({"type":"reviewNames","profileOperationIds":ids}),
    )
}

fn authorize(view: &Value) -> Value {
    let rows = view["profiles"].as_array().unwrap();
    let choices = rows
        .iter()
        .map(|r| {
            json!({"profileOperationId":r["profileOperationId"],
        "publicNameOnly":true})
        })
        .collect::<Vec<_>>();
    let proof = rows
        .iter()
        .map(|r| {
            json!([
                r["profileOperationId"],
                r["name"],
                r["protocol"],
                r["developmentOnly"],
                r["hasCredentials"]
            ])
        })
        .collect::<Vec<_>>();
    let visible = json!([
        "public-development-names-v1",
        view["generation"],
        view["runId"],
        view["taskId"],
        view["dispatchId"],
        view["agentId"],
        view["context"],
        view["review"],
        view["expiresAtMs"],
        proof
    ]);
    json!({"type":"startNames","review":view["review"],"confirmed":true,"approved":choices,
        "previewDigest":hex::encode(Sha256::digest(visible.to_string().as_bytes()))})
}

fn history(local: &Local) -> Value {
    names(local, json!({"type":"history"})).unwrap()["items"].clone()
}

fn collect(local: &Local, op: &str) -> OrchestrationResponse {
    local
        .f
        .invoke(json!({"action":"session.get","operationId":op,"view":"publicDevelopmentNames"}))
}

fn private(local: &Local, object: &Value) {
    local.private(object, false);
    for marker in [
        "Beacon",
        "Dev ·",
        "profileOperationId",
        "publicNameOnly",
        "previewDigest",
    ] {
        assert!(!object.to_string().contains(marker), "content in metadata");
    }
}

async fn ready(local: &Local, ids: &[String]) -> (Value, String) {
    let offer = preview(local, ids).unwrap();
    let started = names(local, authorize(&offer)).unwrap();
    assert_eq!(started["review"], offer["review"]);
    private(local, &started);
    let op = started["operationId"].as_str().unwrap().to_owned();
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let rows = history(local);
            assert_eq!(rows[0]["operationId"], op);
            private(local, &rows);
            if rows[0]["state"] == "ready" {
                break;
            }
            assert_eq!(rows[0]["state"], "reading");
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();
    (offer, op)
}

fn public_profiles(rows: &Value) -> Value {
    Value::Array(
        rows.as_array()
            .unwrap()
            .iter()
            .map(|row| {
                let mut row = row.clone();
                row.as_object_mut()
                    .unwrap()
                    .remove("profileOperationId")
                    .unwrap();
                row
            })
            .collect(),
    )
}

#[tokio::test]
async fn r896_group_plan_is_independent_and_advertised_in_the_owners_main_window_only() {
    let local = Local::new(PUBLIC_PROFILES);
    let active = local.f.owner.subscribe("main").unwrap();
    assert_eq!(active.settings["publicProfiles"], true);
    assert_ne!(
        local.f.owner.subscribe("other").unwrap().settings["publicProfiles"],
        true
    );
    assert!(single_plan("Codex", &[PUBLIC_PROFILES.into()]).unwrap());
    assert!(single_plan("builtin-llm", &[PUBLIC_PROFILES.into()]).is_err());
    for action in [
        PUBLIC_PROFILE,
        NOTE_READ,
        CELLS,
        SNAPSHOT,
        "session.list",
        "session.get",
        "model.request",
    ] {
        assert!(single_plan("Codex", &[PUBLIC_PROFILES.into(), action.into()]).is_err());
    }
    let destinations: String = local
        .f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT destinations_json FROM grants WHERE dispatch_id=?1",
            [local.f.dispatch()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        destinations,
        json!(["local:workspace", "local:public-session-names"]).to_string()
    );
    for action in [PUBLIC_PROFILE, CELLS] {
        let other = Local::new(action);
        assert!(names(&other, json!({"type":"list"})).is_err());
        assert!(names(&other, json!({"type":"history"})).is_err());
    }
    let group = Local::new(PUBLIC_PROFILES);
    assert!(group.call(json!({"type":"list"})).is_err());
    assert!(group.call(json!({"type":"history"})).is_err());
    assert!(group.preview(&group.save("Atlas local")).is_err());
    let listing = names(&group, json!({"type":"list"})).unwrap();
    assert_eq!(listing["items"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn r896_group_rejects_missing_duplicate_overlong_unrelated_and_unscoped_choices() {
    let local = Local::new(PUBLIC_PROFILES);
    let ids = pair(&local);
    let foreign = Local::new(PUBLIC_PROFILES);
    let other = foreign.save("Atlas local");
    let many = (0..9).map(|_| fresh()).collect::<Vec<_>>();
    let command = json!({"type":"reviewNames","profileOperationIds":many});
    assert!(
        serde_json::from_value::<dev_profiles::Request>(json!({
        "generation":"g","subscriptionId":local.subscription,"profile":body(&local,command)}))
        .is_err()
    );
    for set in [
        json!([]),
        json!([ids[0]]),
        json!([ids[1], ids[1]]),
        json!([ids[0], other]),
        json!([ids[1], SESSION]),
        json!([ids[1], fresh()]),
        json!([ids[1], null]),
        json!("all"),
    ] {
        assert!(
            names(
                &local,
                json!({"type":"reviewNames","profileOperationIds":set})
            )
            .is_err()
        );
    }
    for key in [
        "sessionId",
        "host",
        "all",
        "url",
        "port",
        "credential",
        "label",
        "filter",
        "user",
    ] {
        let mut cmd = json!({"type":"reviewNames","profileOperationIds":ids});
        cmd[key] = json!("caller");
        assert!(names(&local, cmd).is_err());
    }
    for (field, value) in [
        ("taskId", json!("other")),
        ("dispatchId", json!(fresh())),
        ("context", json!("other")),
    ] {
        let mut request = body(
            &local,
            json!({"type":"reviewNames","profileOperationIds":ids}),
        );
        request["request"][field] = value;
        assert!(local.owner(request).is_err());
    }
    assert!(
        local
            .call(json!({"type":"reviewNames","profileOperationIds":ids}))
            .is_err()
    );
    assert!(names(&local, json!({"type":"review","profileOperationId":ids[0]})).is_err());
    assert_eq!(history(&local), json!([]));
}

#[tokio::test]
async fn r896_group_approval_commits_each_visible_name_in_order_and_consumes_invalid_decisions() {
    let local = Local::new(PUBLIC_PROFILES);
    let ids = pair(&local);
    let third = local.save("Other");
    for problem in 0..10 {
        let view = preview(&local, &ids).unwrap();
        let mut visible = view.clone();
        let mut decision = authorize(&view);
        match problem {
            0 => decision["confirmed"] = json!(false),
            1 => decision["approved"][1]["publicNameOnly"] = json!(false),
            2 => decision["approved"][1]["profileOperationId"] = json!(third),
            3 => decision["approved"][1]["profileOperationId"] = json!(ids[0]),
            4 => decision["approved"].as_array_mut().unwrap().reverse(),
            5 => decision["approved"]
                .as_array_mut()
                .unwrap()
                .push(json!({"profileOperationId":third,"publicNameOnly":true})),
            6 => decision["previewDigest"] = json!("0".repeat(64)),
            7 => {
                visible["profiles"][1]["name"] = json!("Dev · Other");
                decision = authorize(&visible);
            }
            8 => {
                visible["dispatchId"] = json!(fresh());
                decision = authorize(&visible);
            }
            _ => {
                visible["profiles"][1]["developmentOnly"] = json!(false);
                decision = authorize(&visible);
            }
        }
        assert!(names(&local, decision).is_err(), "{problem}");
        assert!(names(&local, authorize(&view)).is_err(), "{problem}");
    }
    let view = preview(&local, &ids).unwrap();
    let mut extra = authorize(&view);
    extra["approved"][1]["sessionId"] = json!("private");
    assert!(names(&local, extra).is_err());
    assert_eq!(history(&local), json!([]));
}

#[tokio::test]
async fn r896_group_owner_review_binds_subscription_context_dispatch_and_current_selection() {
    let mut local = Local::new(PUBLIC_PROFILES);
    let ids = pair(&local);
    let old = preview(&local, &ids).unwrap();
    let view = preview(&local, &[ids[1].clone(), ids[0].clone()]).unwrap();
    assert!(names(&local, authorize(&old)).is_err());
    let check = json!({"type":"check","review":view["review"]});
    assert!(local.call(check.clone()).is_err());
    let ctx = local.context.clone();
    local.context = fresh();
    assert!(names(&local, authorize(&view)).is_err());
    local.context = ctx;
    assert_eq!(names(&local, check.clone()).unwrap(), view);
    assert!(local.call(authorize(&view)).is_err());
    names(&local, json!({"type":"dismiss","review":view["review"]})).unwrap();
    assert!(names(&local, check).is_err());
    assert!(names(&local, authorize(&view)).is_err());
    let saved = preview(&local, &ids).unwrap();
    assert!(local.f.owner.unsubscribe(&local.subscription));
    let new = local.f.owner.subscribe("main").unwrap().subscription_id;
    let review = body(&local, authorize(&saved));
    assert!(
        local
            .profile(json!({"generation":"g","subscriptionId":new,"profile":review}))
            .is_err()
    );
    assert!(names(&local, authorize(&saved)).is_err());
}

#[tokio::test]
async fn r896_eight_originals_across_pages_keep_the_owners_order_and_exact_projection_once() {
    let local = Local::new(PUBLIC_PROFILES);
    let ids = (0..12)
        .map(|n| local.save(&format!("Desk {n}")))
        .collect::<Vec<_>>();
    let first = names(&local, json!({"type":"list"})).unwrap();
    let page = first["items"].as_array().unwrap();
    assert_eq!(page.len(), 10);
    assert_eq!(first["more"], true);
    let next = names(
        &local,
        json!({"type":"list","after":page[9]["operationId"]}),
    )
    .unwrap();
    assert_eq!(next["more"], false);
    assert_eq!(next["items"].as_array().unwrap().len(), 2);
    let ordered = [
        &next["items"][1],
        &page[7],
        &page[2],
        &page[9],
        &page[5],
        &next["items"][0],
        &page[6],
        &page[0],
    ];
    let choices = ordered
        .iter()
        .map(|entry| entry["operationId"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert!(choices.iter().all(|id| ids.contains(id)));
    let (view, op) = ready(&local, &choices).await;
    for (i, expected) in ordered.iter().enumerate() {
        assert_eq!(view["profiles"][i]["profileOperationId"], choices[i]);
        assert_eq!(view["profiles"][i]["name"], expected["name"]);
    }
    assert!(names(&local, authorize(&view)).is_err());
    let output = collect(&local, &op).result.unwrap();
    assert_eq!(
        output,
        json!({"action":PUBLIC_PROFILES,"operationId":op,"profiles":public_profiles(&view["profiles"])})
    );
    assert_eq!(output["profiles"].as_array().unwrap().len(), 8);
    local.private(&output, true);
    assert!(!collect(&local, &op).ok);
    assert!(!local.status(&op).ok);
    assert_eq!(history(&local)[0]["state"], "consumed");
    private(&local, &history(&local));
}

#[tokio::test]
async fn r896_group_worker_status_old_views_and_cross_plan_replies_never_expose_names() {
    let local = Local::new(PUBLIC_PROFILES);
    let ids = pair(&local);
    let (view, op) = ready(&local, &ids).await;
    let list = local
        .f
        .invoke(json!({"action":"session.list"}))
        .result
        .unwrap();
    private(&local, &list);
    let status = local.status(&op).result.unwrap();
    assert_eq!(status["action"], PUBLIC_PROFILES);
    assert_eq!(status["state"], "ready");
    assert_eq!(list["items"][0], status);
    assert!(!local.get(&op).ok);
    assert!(!collect(&local, &ids[0]).ok);
    assert!(
        local
            .call(json!({"type":"cancel","operationId":op}))
            .is_err()
    );
    for bad in [
        json!({"action":PUBLIC_PROFILES,"operationId":op}),
        json!({"action":"session.list","view":"publicDevelopmentNames"}),
        json!({"action":"session.get","operationId":op,"view":"publicDevelopmentNames","offset":0}),
        json!({"action":"session.get","operationId":op,"view":"publicDevelopmentNames","profileOperationId":ids[0]}),
    ] {
        assert!(!local.f.invoke(bad).ok);
    }
    let reply = collect(&local, &op).result.unwrap();
    assert_eq!(reply["profiles"], public_profiles(&view["profiles"]));
    assert_eq!(reply["profiles"][0]["name"], "Dev · Atlas local");
    assert_eq!(reply["profiles"][1]["name"], "Dev · Beacon lab");
    let single = Local::new(PUBLIC_PROFILE);
    let id = single.save("Atlas local");
    let (_, op) = single.ready(&id).await;
    assert!(!collect(&single, &op).ok);
    assert_eq!(
        single.get(&op).result.unwrap()["profile"]["name"],
        "Dev · Atlas local"
    );
}

#[path = "public_profile_group_edges.rs"]
mod edges;
#[path = "public_profile_group_hosted.rs"]
mod hosted;
