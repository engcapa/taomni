//! Linux only. Use the actual owner authorization chain, plan, live lease,
//! SQLite views and broker with temporary local development sessions.
use super::*;

const VIEW: &str = "publicDevelopmentDirectory";
const POLICY: &str = "worker.session.public-directory.v1";
const PURPOSES: [&str; 8] = [
    "frontend",
    "api",
    "docs",
    "admin",
    "preview",
    "testing",
    "monitoring",
    "sandbox",
];

fn directory() -> Local {
    Local::new(PUBLIC_DIRECTORY)
}
fn sessions(local: &Local, count: usize) -> Vec<String> {
    (0..count)
        .map(|n| local.save(&format!("Example {n}")))
        .collect()
}
fn body(local: &Local, command: Value) -> Value {
    let mut body = local.body(command);
    body["type"] = json!("shareDirectory");
    body
}
fn owner(local: &Local, command: Value) -> Result<Value> {
    local.owner(body(local, command))
}
fn planned(ids: &[String]) -> Value {
    let targets = ids
        .iter()
        .enumerate()
        .map(|(n, id)| {
            json!({
        "profileOperationId":id,"purpose":PURPOSES[n%PURPOSES.len()]})
        })
        .collect::<Vec<_>>();
    json!({"type":"reviewDirectory","targets":targets})
}
fn approval(offer: &Value) -> Value {
    let profiles = offer["profiles"].as_array().unwrap();
    let choices = profiles
        .iter()
        .map(|r| {
            json!({"profileOperationId":r["profileOperationId"],
        "purpose":r["purpose"],"publicNameOnly":true})
        })
        .collect::<Vec<_>>();
    let rows = profiles
        .iter()
        .map(|r| {
            json!([
                r["profileOperationId"],
                r["purpose"],
                r["name"],
                r["protocol"],
                r["developmentOnly"],
                r["hasCredentials"]
            ])
        })
        .collect::<Vec<_>>();
    let visible = json!([
        "public-development-directory-v1",
        offer["generation"],
        offer["subscriptionId"],
        offer["runId"],
        offer["taskId"],
        offer["dispatchId"],
        offer["agentId"],
        offer["context"],
        offer["review"],
        offer["expiresAtMs"],
        2,
        1,
        rows
    ]);
    json!({"type":"startDirectory","confirmed":true,"singleChoice":true,"approved":choices,
        "review":offer["review"],"previewDigest":hex::encode(Sha256::digest(visible.to_string().as_bytes()))})
}
fn history(local: &Local) -> Value {
    owner(local, json!({"type":"history"})).unwrap()["items"].clone()
}
fn private(local: &Local, body: &Value) {
    local.private(body, false);
    for marker in [
        "Dev ·",
        "Example ",
        "profileOperationId",
        "previewDigest",
        "publicNameOnly",
    ] {
        assert!(!body.to_string().contains(marker));
    }
}
async fn ready(local: &Local, ids: &[String]) -> (Value, String) {
    let offer = owner(local, planned(ids)).unwrap();
    let review = owner(local, json!({"type":"check","review":offer["review"]})).unwrap();
    assert_eq!(offer, review);
    let receipt = owner(local, approval(&offer)).unwrap();
    let id = receipt["operationId"].as_str().unwrap().to_owned();
    assert_eq!(receipt["review"], offer["review"]);
    private(local, &receipt);
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let rows = history(local);
            private(local, &rows);
            assert_eq!(rows[0]["operationId"], id);
            assert_eq!(rows[0]["pagesReleased"], 0);
            if rows[0]["state"] == "ready" {
                break;
            }
            assert_eq!(rows[0]["state"], "reading");
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();
    (offer, id)
}
fn list(operation: &str) -> Value {
    json!({"action":"session.list","operationId":operation,"view":VIEW})
}
fn next(page: &Value) -> Value {
    json!({"action":"session.list","operationId":page["operationId"],"view":VIEW,"after":page["nextCursor"]})
}
fn pick(page: &Value, index: usize) -> Value {
    let item = &page["items"][index];
    json!({"action":"session.get","operationId":page["operationId"],"view":VIEW,
        "entry":item["entry"],"purpose":item["purpose"]})
}
fn first(local: &Local, op: &str) -> Value {
    let page = local.f.invoke(list(op)).result.unwrap();
    private(local, &page);
    assert_eq!(page["after"], Value::Null);
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    page
}

#[tokio::test]
async fn r1046_directory_is_a_distinct_main_owner_task_and_destination() {
    let local = directory();
    let main = local.f.owner.subscribe("main").unwrap();
    assert_eq!(main.settings["publicDirectory"], true);
    let other = local.f.owner.subscribe("other").unwrap();
    assert_eq!(other.settings["publicDirectory"], false);
    for field in [
        "publicLinks",
        "publicDocuments",
        "localChat",
        "publicProfiles",
        "publicDirectory",
        "publicProfile",
        "workbookDifferences",
        "publicWordTable",
        "publicWorkbook",
        "publicNotes",
        "objectSize",
        "objectList",
        "objectVerify",
        "objectFields",
        "sshHealth",
        "sshRevision",
        "sshTree",
        "sftpVerify",
        "sftpText",
        "sftpRelease",
        "postgresMetadata",
        "postgresIndexes",
        "postgresForeignKey",
        "mysqlMetadata",
        "mysqlIndexes",
        "hbaseFlag",
        "redisKeys",
        "redisSetMembers",
        "redisHashFlags",
        "redisCounters",
        "redisFlag",
    ] {
        assert!(main.settings[field].is_boolean(), "{field}");
        assert_eq!(other.settings[field], false, "{field}");
    }
    for field in [
        "publicHeader",
        "publicHeaders",
        "headerDiscovery",
        "headerNavigation",
        "publicRename",
        "debugCStep",
        "debugCSteps",
    ] {
        assert_eq!(other.settings[field], false, "{field}");
    }
    assert_eq!(other.settings["workspaceActions"], json!([]));
    assert_eq!(other.settings["ptyPresets"], json!([]));
    assert!(single_plan("Codex", &[PUBLIC_DIRECTORY.into()]).unwrap());
    assert!(single_plan("builtin-llm", &[PUBLIC_DIRECTORY.into()]).is_err());
    for old in [
        PUBLIC_PROFILE,
        PUBLIC_PROFILES,
        NOTE_READ,
        "session.list",
        "session.get",
        "worktree:write",
    ] {
        assert!(single_plan("Codex", &[PUBLIC_DIRECTORY.into(), old.into()]).is_err());
    }
    let destination: String = local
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
        destination,
        json!(["local:workspace", "local:public-session-directory"]).to_string()
    );
    for scope in [PUBLIC_PROFILE, PUBLIC_PROFILES] {
        let prior = Local::new(scope);
        for command in [
            json!({"type":"list"}),
            json!({"type":"history"}),
            planned(&[fresh(), fresh()]),
        ] {
            assert!(owner(&prior, command).is_err());
        }
    }
}

#[tokio::test]
async fn r1046_directory_owner_list_pages_keep_exact_ordinals_and_hide_ineligible_profiles() {
    let local = directory();
    let ids = sessions(&local, 12);
    local
        .core
        .execute("DELETE FROM sessions WHERE name='Dev · Example 1'", [])
        .unwrap();
    local
        .core
        .execute(
            "UPDATE sessions SET last_connected_at=1 WHERE name='Dev · Example 11'",
            [],
        )
        .unwrap();
    let page = owner(&local, json!({"type":"list"})).unwrap();
    assert_eq!(page["more"], true);
    let after = &page["items"][9]["operationId"];
    let last = owner(&local, json!({"type":"list","after":after})).unwrap();
    assert_eq!(last["more"], false);
    let all = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .chain(last["items"].as_array().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(all.len(), 12);
    for (n, state) in [(1, "missing"), (11, "unavailable")] {
        let item = all.iter().find(|row| row["operationId"] == ids[n]).unwrap();
        assert_eq!(item["status"], state);
        assert!(item.get("name").is_none());
        assert!(owner(&local, planned(&[ids[n].clone(), ids[0].clone()])).is_err());
    }
    assert!(owner(&local, json!({"type":"list","after":fresh()})).is_err());
    let mut ordered = all
        .iter()
        .filter(|r| r["status"] == "matches")
        .map(|r| r["operationId"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    ordered.reverse();
    let view = owner(&local, planned(&ordered[..8])).unwrap();
    for (i, operation) in ordered[..8].iter().enumerate() {
        assert_eq!(
            view["profiles"][i]["profileOperationId"],
            operation.as_str()
        );
        assert_eq!(view["profiles"][i]["purpose"], PURPOSES[i]);
    }
}

#[tokio::test]
async fn r1046_directory_rejects_duplicate_sources_roles_invalid_counts_and_private_fields() {
    let local = directory();
    let ids = sessions(&local, 9);
    for count in [0, 1, 9] {
        assert!(owner(&local, planned(&ids[..count])).is_err());
    }
    for (field, value) in [
        ("profileOperationId", json!(ids[0])),
        ("profileOperationId", json!(fresh())),
        ("purpose", json!("frontend")),
        ("purpose", json!("ssh")),
        ("purpose", json!("API")),
        ("port", json!(5173)),
        ("address", json!("secret")),
        ("entry", json!(fresh())),
        ("sessionId", json!(SESSION)),
    ] {
        let mut command = planned(&ids[..2]);
        command["targets"][1][field] = value;
        assert!(owner(&local, command).is_err(), "{field}");
    }
    let mut other = body(&local, planned(&ids[..2]));
    other["request"]["dispatchId"] = json!(fresh());
    assert!(local.owner(other).is_err());
    let mut grouped = body(&local, planned(&ids[..2]));
    grouped["type"] = json!("shareNames");
    assert!(local.owner(grouped).is_err());
    assert!(
        owner(
            &local,
            json!({"type":"reviewNames","profileOperationIds":ids[..2]})
        )
        .is_err()
    );
    assert_eq!(history(&local), json!([]));
}

#[tokio::test]
async fn r1046_directory_every_decision_binds_visible_names_purposes_order_and_subscription() {
    let local = directory();
    let ids = sessions(&local, 3);
    for error in 0..14 {
        let view = owner(&local, planned(&ids)).unwrap();
        let mut shown = view.clone();
        let mut authorization = approval(&view);
        match error {
            0 => authorization["approved"][1]["publicNameOnly"] = json!(false),
            1 => authorization["confirmed"] = json!(false),
            2 => authorization["singleChoice"] = json!(false),
            3 => authorization["approved"][2]["profileOperationId"] = json!(ids[1]),
            4 => authorization["approved"][2]["purpose"] = json!("sandbox"),
            5 => authorization["approved"].as_array_mut().unwrap().reverse(),
            6 => authorization["previewDigest"] = json!("0".repeat(64)),
            7 => {
                authorization["approved"].as_array_mut().unwrap().pop();
            }
            8 => shown["profiles"][2]["name"] = json!("Dev · other"),
            9 => shown["profiles"][2]["hasCredentials"] = json!(true),
            10 => shown["subscriptionId"] = json!(fresh()),
            11 => shown["agentId"] = json!("different"),
            12 => shown["expiresAtMs"] = json!(1),
            _ => shown["context"] = json!(fresh()),
        }
        if error >= 8 {
            authorization = approval(&shown);
        }
        assert!(owner(&local, authorization).is_err(), "{error}");
        assert!(owner(&local, approval(&view)).is_err(), "{error}");
    }
    assert_eq!(history(&local), json!([]));
}

#[tokio::test]
async fn r1046_directory_dismissal_and_main_replacement_do_not_adopt_old_reviews() {
    let mut local = directory();
    let ids = sessions(&local, 2);
    let old = owner(&local, planned(&ids)).unwrap();
    let recent = owner(&local, planned(&ids)).unwrap();
    assert!(owner(&local, approval(&old)).is_err());
    assert!(owner(&local, json!({"type":"dismiss","review":old["review"]})).is_err());
    assert_eq!(
        owner(&local, json!({"type":"check","review":recent["review"]})).unwrap(),
        recent
    );
    owner(&local, json!({"type":"dismiss","review":recent["review"]})).unwrap();
    assert!(owner(&local, approval(&recent)).is_err());
    let offer = owner(&local, planned(&ids)).unwrap();
    assert!(local.f.owner.unsubscribe(&local.subscription));
    local.subscription = local.f.owner.subscribe("main").unwrap().subscription_id;
    assert!(owner(&local, approval(&offer)).is_err());
    assert_eq!(history(&local), json!([]));
}

#[tokio::test]
async fn r1046_directory_four_pages_release_no_names_and_allow_one_choice_from_a_prior_page() {
    let local = directory();
    let mut ids = sessions(&local, 8);
    ids.reverse();
    let (offer, op) = ready(&local, &ids).await;
    let mut request = list(&op);
    let mut handles = std::collections::BTreeSet::new();
    let mut chosen = Value::Null;
    for n in 0..4usize {
        let reply = local.f.invoke(request.clone());
        assert!(reply.ok, "page {n}");
        let page = reply.result.unwrap();
        private(&local, &page);
        assert_eq!(page["view"], VIEW);
        assert_eq!(page["operationId"], op);
        assert_eq!(page["action"], PUBLIC_DIRECTORY);
        assert_eq!(page["after"], request["after"]);
        assert_eq!(page["items"].as_array().unwrap().len(), 2);
        for i in 0..2usize {
            let row = &page["items"][i];
            assert_eq!(row["purpose"], PURPOSES[n * 2 + i]);
            assert_eq!(row.as_object().unwrap().len(), 2);
            let handle = row["entry"].as_str().unwrap().to_owned();
            assert!(!ids.contains(&handle));
            assert!(handles.insert(handle));
        }
        if n == 1 {
            chosen = pick(&page, 0);
        }
        if n == 3 {
            assert!(page["nextCursor"].is_null());
        } else {
            assert!(handles.insert(page["nextCursor"].as_str().unwrap().to_owned()));
        }
        assert!(!local.f.invoke(request).ok);
        request = next(&page);
        assert_eq!(history(&local)[0]["pagesReleased"], n + 1);
    }
    assert!(!local.f.invoke(request).ok);
    let answer = local.f.invoke(chosen.clone()).result.unwrap();
    assert_eq!(
        answer,
        json!({"action":PUBLIC_DIRECTORY,"view":VIEW,"operationId":op,
        "entry":chosen["entry"],"purpose":"docs","profile":{"name":offer["profiles"][2]["name"],
        "protocol":"Browser","developmentOnly":true,"hasCredentials":false}})
    );
    assert_eq!(answer["profile"]["name"], "Dev · Example 5");
    local.private(&answer, true);
    assert!(!local.f.invoke(chosen).ok);
    assert!(!local.f.invoke(list(&op)).ok);
    assert_eq!(history(&local)[0]["state"], "consumed");
    assert_eq!(history(&local)[0]["pagesReleased"], 4);
}

#[tokio::test]
async fn r1046_directory_status_and_prior_views_cannot_release_categories_or_claim_a_name() {
    let local = directory();
    let ids = sessions(&local, 3);
    let (_, op) = ready(&local, &ids).await;
    let status = local.status(&op).result.unwrap();
    let rows = local
        .f
        .invoke(json!({"action":"session.list"}))
        .result
        .unwrap();
    assert_eq!(rows, json!({"items":[status]}));
    assert_eq!(status.as_object().unwrap().len(), 4);
    assert_eq!(status["action"], PUBLIC_DIRECTORY);
    assert_eq!(status["state"], "ready");
    private(&local, &rows);
    for invalid in [
        json!({"action":PUBLIC_DIRECTORY,"operationId":op}),
        json!({"action":"session.get","view":"publicDevelopment","operationId":op}),
        json!({"action":"session.get","view":"publicDevelopmentNames","operationId":op}),
        json!({"action":"session.get","view":VIEW,"operationId":op,"entry":ids[0],"purpose":"frontend"}),
        json!({"action":"session.list","view":VIEW,"operationId":op,"after":null}),
        json!({"action":"session.list","view":VIEW,"operationId":op,"limit":1}),
        json!({"action":"session.list","view":VIEW,"operationId":ids[0]}),
    ] {
        assert!(!local.f.invoke(invalid).ok);
    }
    assert_eq!(history(&local)[0]["pagesReleased"], 0);
    let page = first(&local, &op);
    let mut bad = pick(&page, 0);
    bad["purpose"] = json!("api");
    assert!(!local.f.invoke(bad).ok);
    let mut edited = next(&page);
    edited["after"] = page["items"][0]["entry"].clone();
    assert!(!local.f.invoke(edited).ok);
    let mut extra = pick(&page, 1);
    extra["sessionId"] = json!(SESSION);
    assert!(!local.f.invoke(extra).ok);
    let last = local.f.invoke(next(&page)).result.unwrap();
    private(&local, &last);
    assert_eq!(last["items"].as_array().unwrap().len(), 1);
    assert!(last["nextCursor"].is_null());
    assert_eq!(
        local.f.invoke(pick(&last, 0)).result.unwrap()["profile"]["name"],
        "Dev · Example 2"
    );
}

#[path = "public_directory_hosted.rs"]
mod hosted;
#[path = "public_directory_lifecycle.rs"]
mod lifecycle;
#[path = "public_directory_progress.rs"]
mod progress;
