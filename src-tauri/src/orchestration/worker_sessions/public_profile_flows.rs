//! Actual local session database and personal authorization, production
//! plan, current registry lease and Worker receipt. No browser or service.
use super::*;
use crate::session::db;
use sha2::{Digest, Sha256};
use std::os::unix::fs::OpenOptionsExt;

struct Local {
    core: Connection,
    f: Fixture,
    subscription: String,
    context: String,
}

fn fresh() -> String {
    Uuid::new_v4().to_string()
}

impl Local {
    fn new(action: &str) -> Self {
        let f = Fixture::with_plan(entry(), "unused synthetic", Some(action));
        let path = f.temp.path().join("taomni.db");
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)
            .unwrap();
        let core = Connection::open(path).unwrap();
        db::init_session_tables(&core).unwrap();
        let subscription = f.owner.subscribe("main").unwrap().subscription_id;
        Self {
            core,
            f,
            subscription,
            context: fresh(),
        }
    }
    fn profile(&self, body: Value) -> Result<Value> {
        let request: dev_profiles::Request = serde_json::from_value(body).map_err(|_| denied())?;
        request.apply(&self.f.owner, self.f.owner.vault_epoch(), &self.core)
    }
    fn owner(&self, profile: Value) -> Result<Value> {
        self.profile(json!({"generation":"g","subscriptionId":self.subscription,"profile":profile}))
    }
    fn body(&self, command: Value) -> Value {
        json!({"type":"share","request":{"context":self.context,
            "taskId":self.f.task,"dispatchId":self.f.dispatch(),"command":command}})
    }
    fn call(&self, cmd: Value) -> Result<Value> {
        self.owner(self.body(cmd))
    }
    fn save(&self, label: &str) -> String {
        let view = self
            .owner(json!({"type":"session.create","label":label,"port":5173}))
            .unwrap();
        let saved = self
            .owner(json!({"type":"confirm","review":view["review"],
            "operationId":view["operationId"],"action":"session.create",
            "confirmed":true,"developmentOnly":true}))
            .unwrap();
        saved["profile"]["operationId"].as_str().unwrap().into()
    }
    fn history(&self) -> Value {
        self.call(json!({"type":"history"})).unwrap()["items"].clone()
    }
    fn preview(&self, operation: &str) -> Result<Value> {
        self.call(json!({"type":"review","profileOperationId":operation}))
    }
    fn start(view: &Value) -> Value {
        let p = &view["projection"];
        let visible = json!([
            "public-development-name-v1",
            view["generation"],
            view["runId"],
            view["taskId"],
            view["dispatchId"],
            view["agentId"],
            view["context"],
            view["review"],
            view["profileOperationId"],
            view["expiresAtMs"],
            p["name"],
            p["protocol"],
            p["developmentOnly"],
            p["hasCredentials"]
        ]);
        json!({"type":"start","review":view["review"],"profileOperationId":view["profileOperationId"],
            "confirmed":true,"publicNameOnly":true,
            "previewDigest":hex::encode(Sha256::digest(visible.to_string().as_bytes()))})
    }
    fn get(&self, id: &str) -> OrchestrationResponse {
        self.f
            .invoke(json!({"action":"session.get","view":"publicDevelopment","operationId":id}))
    }
    fn status(&self, id: &str) -> OrchestrationResponse {
        self.f
            .invoke(json!({"action":"session.get","operationId":id}))
    }
    async fn ready(&self, id: &str) -> (Value, String) {
        let review = self.preview(id).unwrap();
        let receipt = self.call(Self::start(&review)).unwrap();
        assert_eq!(receipt["review"], review["review"]);
        let op = receipt["operationId"].as_str().unwrap().to_owned();
        tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                let rows = self.history();
                assert_eq!(rows[0]["operationId"], op);
                if rows[0]["state"] == "ready" {
                    break;
                }
                assert_eq!(rows[0]["state"], "reading");
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        })
        .await
        .unwrap();
        (review, op)
    }
    fn private(&self, body: &Value, allow_name: bool) {
        let text = body.to_string();
        for secret in [
            "127.0.0.1",
            "http://",
            "\"port\"",
            "\"host\"",
            "\"address\"",
            "\"source\"",
            "\"sessionId\"",
            "secret-title",
            "Private profile",
            "vault:",
            "unused synthetic",
            "taomni.db",
            SESSION,
            CREDENTIAL,
        ] {
            assert!(!text.contains(secret), "unexpected connection field");
        }
        if !allow_name {
            assert!(!text.contains("Atlas"));
        }
    }
    fn replace_lease(&self) -> ProxyLease {
        let l = &self.f.lease;
        self.f
            .owner
            .leases
            .issue(
                l.principal.clone(),
                l.role,
                "g",
                self.f.owner.instance_id(),
                l.run_id.clone(),
                l.dispatch_id.clone(),
                l.epoch,
                "cli",
                now_ms(),
            )
            .unwrap()
    }
}

#[tokio::test]
async fn r766_public_profile_requires_its_own_plan_fresh_owner_and_exact_main_context() {
    let local = Local::new(PUBLIC_PROFILE);
    let active = local.f.owner.subscribe("main").unwrap();
    assert_eq!(active.settings["publicProfile"], true);
    assert_ne!(
        local.f.owner.subscribe("other").unwrap().settings["publicProfile"],
        true
    );
    assert!(dev_profiles::capture(&local.f.owner, "other").is_err());
    assert!(single_plan("Codex", &[PUBLIC_PROFILE.into()]).unwrap());
    assert!(single_plan("builtin-llm", &[PUBLIC_PROFILE.into()]).is_err());
    for action in [
        NOTE_READ,
        CELLS,
        SNAPSHOT,
        "session.list",
        "worktree:write",
        "model.request",
    ] {
        assert!(single_plan("Codex", &[PUBLIC_PROFILE.into(), action.into()]).is_err());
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
        json!(["local:workspace", "local:public-session-name"]).to_string()
    );
    assert!(Local::new(CELLS).call(json!({"type":"list"})).is_err());
    for (field, v) in [
        ("context", json!("bad")),
        ("dispatchId", json!("other")),
        ("taskId", json!("other")),
    ] {
        let mut body = local.body(json!({"type":"list"}));
        body["request"][field] = v;
        assert!(local.owner(body).is_err());
    }
    let req = local.body(json!({"type":"list"}));
    for (generation, subscriber) in [("old", local.subscription.as_str()), ("g", "other")] {
        assert!(
            local
                .profile(json!({"generation":generation,"subscriptionId":subscriber,"profile":req}))
                .is_err()
        );
    }
    for field in [
        "sessionId",
        "host",
        "username",
        "credentials",
        "port",
        "view",
        "filter",
        "url",
        "all",
    ] {
        let mut cmd = json!({"type":"list"});
        cmd[field] = json!("anything");
        assert!(local.call(cmd).is_err());
    }
    assert_eq!(
        local.call(json!({"type":"list"})).unwrap()["items"],
        json!([])
    );
    assert!(local.preview(SESSION).is_err());
    assert_eq!(
        local
            .f
            .invoke(json!({"action":"session.list"}))
            .result
            .unwrap(),
        json!({"items":[]})
    );
}

#[tokio::test]
async fn r766_owner_catalog_distinguishes_missing_from_unavailable_without_exposing_unapproved_names()
 {
    let local = Local::new(PUBLIC_PROFILE);
    let missing = local.save("Removed");
    let changed = local.save("Replaced");
    let connected = local.save("Used");
    let literal = local.save("Service 5173");
    let allowed = local.save("Atlas local");
    local
        .core
        .execute_batch(
            "DELETE FROM sessions WHERE name='Dev · Removed';
         UPDATE sessions SET name='secret-title' WHERE name='Dev · Replaced';
         UPDATE sessions SET last_connected_at=1 WHERE name='Dev · Used';
         INSERT INTO sessions(id,name,session_type,host,created_at,updated_at)
         VALUES('foreign','Private profile','Browser','http://127.0.0.1:7020/',1,1);",
        )
        .unwrap();
    let listing = local.call(json!({"type":"list"})).unwrap();
    let rows = listing["items"].as_array().unwrap();
    assert_eq!(rows.len(), 5);
    local.private(&listing, true);
    for (id, status) in [
        (&missing, "missing"),
        (&changed, "unavailable"),
        (&connected, "unavailable"),
        (&literal, "unavailable"),
        (&allowed, "matches"),
    ] {
        let row = rows
            .iter()
            .find(|r| r["operationId"] == id.as_str())
            .unwrap();
        assert_eq!(row["status"], status);
        if status == "matches" {
            assert_eq!(row["name"], "Dev · Atlas local");
        } else {
            assert!(row.get("name").is_none());
            assert!(local.preview(id).is_err());
        }
    }
    assert!(local.call(json!({"type":"list","after":fresh()})).is_err());
    assert!(local.preview("foreign").is_err());
    for n in 0..6 {
        local.save(&format!("More {n}"));
    }
    let first = local.call(json!({"type":"list"})).unwrap();
    assert_eq!(first["items"].as_array().unwrap().len(), 10);
    assert_eq!(first["more"], true);
    let second = local
        .call(json!({"type":"list","after":first["items"][9]["operationId"]}))
        .unwrap();
    assert_eq!(second["items"].as_array().unwrap().len(), 1);
    assert_eq!(second["more"], false);
    assert!(
        !first["items"]
            .as_array()
            .unwrap()
            .contains(&second["items"][0])
    );
}

#[tokio::test]
async fn r766_public_name_consent_binds_the_visible_projection_context_and_original_decision() {
    let mut local = Local::new(PUBLIC_PROFILE);
    let id = local.save("Atlas local");
    let view = local.preview(&id).unwrap();
    assert_eq!(view["agentId"], "Codex");
    assert_eq!(view["runId"], local.f.lease.run_id.as_deref().unwrap());
    assert_eq!(
        view["projection"],
        json!({"name":"Dev · Atlas local","protocol":"Browser",
        "developmentOnly":true,"hasCredentials":false})
    );
    let start = Local::start(&view);
    local.private(&view, true);
    assert!(
        local
            .owner(
                json!({"type":"confirm","review":view["review"],"operationId":id,
        "action":"session.create","confirmed":true,"developmentOnly":true})
            )
            .is_err()
    );
    assert_eq!(
        local
            .call(json!({"type":"check","review":view["review"]}))
            .unwrap(),
        view
    );
    let ctx = local.context.clone();
    local.context = fresh();
    assert!(local.call(start.clone()).is_err());
    local.context = ctx;
    local
        .call(json!({"type":"dismiss","review":view["review"]}))
        .unwrap();
    assert!(local.call(start).is_err());
    for (field, value) in [
        ("profileOperationId", json!(fresh())),
        ("publicNameOnly", json!(false)),
        ("confirmed", json!(false)),
        ("previewDigest", json!("0".repeat(64))),
    ] {
        let view = local.preview(&id).unwrap();
        let mut bad = Local::start(&view);
        bad[field] = value;
        assert!(local.call(bad).is_err());
        assert!(local.call(Local::start(&view)).is_err());
    }
    let view = local.preview(&id).unwrap();
    let mut swapped = view.clone();
    swapped["projection"]["name"] = json!("Dev · Other");
    assert!(local.call(Local::start(&swapped)).is_err());
    let old = local.preview(&id).unwrap();
    let last = local.preview(&id).unwrap();
    assert!(local.call(Local::start(&old)).is_err());
    assert!(
        local
            .call(json!({"type":"check","review":last["review"]}))
            .is_ok()
    );
    assert!(local.history().as_array().unwrap().is_empty());
}

#[tokio::test]
async fn r766_list_and_get_return_only_operation_status_until_exactly_one_public_name_claim() {
    let local = Local::new(PUBLIC_PROFILE);
    let id = local.save("Atlas local");
    let (offer, op) = local.ready(&id).await;
    assert_ne!(id, op);
    assert!(local.call(Local::start(&offer)).is_err());
    let list = local
        .f
        .invoke(json!({"action":"session.list"}))
        .result
        .unwrap();
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    assert_eq!(list["items"][0]["operationId"], op);
    assert_eq!(list["items"][0]["action"], PUBLIC_PROFILE);
    assert_eq!(list["items"][0]["state"], "ready");
    local.private(&list, false);
    let status = local.status(&op).result.unwrap();
    assert_eq!(list["items"][0], status);
    for obj in [
        json!({"action":"session.list","after":"0"}),
        json!({"action":"session.get","operationId":op,"view":"everything"}),
        json!({"action":"session.get","operationId":op,"view":"publicDevelopment","sessionId":id}),
        json!({"action":PUBLIC_PROFILE,"operationId":op}),
        json!({"action":SNAPSHOT,"operationId":op}),
    ] {
        assert!(!local.f.invoke(obj).ok);
    }
    assert!(!local.get(&id).ok);
    let result = local.get(&op).result.unwrap();
    local.private(&result, true);
    assert_eq!(
        result,
        json!({"action":PUBLIC_PROFILE,"operationId":op,"profile":offer["projection"]})
    );
    drop(result);
    assert!(!local.get(&op).ok);
    assert!(!local.status(&op).ok);
    assert_eq!(
        local
            .f
            .invoke(json!({"action":"session.list"}))
            .result
            .unwrap(),
        json!({"items":[]})
    );
    assert_eq!(local.history()[0]["state"], "consumed");
    local.private(&local.history(), false);
    let s = local.f.owner.store_guard().unwrap();
    let (policy, state, proof): (String, String, String) = s
        .conn
        .query_row(
            "SELECT a.policy,a.result,r.target_digest FROM worker_session_receipts r
         JOIN audit_log a USING(operation_id) WHERE r.operation_id=?1",
            [&op],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(policy, Scope::PublicProfile.policy());
    assert_eq!(state, "consumed");
    assert_eq!(proof.len(), 64);
    assert_ne!(
        proof,
        hex::encode(Sha256::digest(b"Dev \xC2\xB7 Atlas local"))
    );
    local.private(
        &serde_json::to_value(s.events_since("g", 0, 500).unwrap()).unwrap(),
        false,
    );
}

#[path = "public_directory_flows.rs"]
mod directory;
#[path = "public_profile_group.rs"]
mod group;
#[path = "public_profile_hosted.rs"]
mod hosted;
#[path = "public_profile_integrity_tests.rs"]
mod integrity;
