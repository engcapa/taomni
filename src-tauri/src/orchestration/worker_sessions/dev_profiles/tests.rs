//! Temporary profiles and local SQLite only. No navigation or session launch.
use super::*;
use crate::{orchestration::store::snapshot::Directory, session::db};
use std::{fs, path::PathBuf};

struct Fixture {
    service: Arc<OrchestrationService>,
    subscription: String,
    core: Connection,
    root: PathBuf,
    _temp: tempfile::TempDir,
}

fn setup() -> Fixture {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap().join("profile");
    Directory::create(&root).unwrap();
    let core = Connection::open(root.join("taomni.db")).unwrap();
    db::init_session_tables(&core).unwrap();
    let service = Arc::new(OrchestrationService::open_persistent(&root, "demo").unwrap());
    let home = service.subscribe("main").unwrap();
    assert!(home.capabilities.iter().any(|s| s == "session.devBrowser"));
    Fixture {
        service,
        subscription: home.subscription_id,
        core,
        root,
        _temp: temp,
    }
}

fn create(label: &str, port: u16) -> Value {
    json!({"type":"session.create","label":label,"port":port})
}

fn apply(view: &Value) -> Value {
    json!({"type":"confirm","review":view["review"],"action":view["action"],
        "operationId":view["operationId"],"confirmed":true,"developmentOnly":true})
}

fn duplicate(profile: &Value, label: &str) -> Value {
    json!({"type":"session.duplicate","operationId":profile["operationId"],
        "source":profile["source"],"label":label})
}

impl Fixture {
    fn request(&self, action: Value) -> Request {
        serde_json::from_value(
            json!({"generation":"demo","subscriptionId":self.subscription,"profile":action}),
        )
        .unwrap()
    }
    fn call(&self, action: Value) -> Result<Value> {
        self.request(action)
            .apply(&self.service, capture(&self.service, "main")?, &self.core)
    }
    fn save(&self, label: &str) -> Value {
        let view = self.call(create(label, 5173)).unwrap();
        let receipt = self.call(apply(&view)).unwrap();
        assert_eq!(receipt["status"], "saved");
        assert_eq!(receipt["review"], view["review"]);
        assert_eq!(receipt["profile"]["entry"], view["entry"]);
        assert_eq!(receipt["opened"], false);
        assert_eq!(receipt["overwroteExisting"], false);
        assert!(self.call(apply(&view)).is_err());
        receipt["profile"].clone()
    }
    fn get(&self, profile: &Value) -> Result<Value> {
        self.call(json!({"type":"session.get","operationId":profile["operationId"]}))
    }
    fn list(&self) -> Value {
        self.call(json!({"type":"session.list"})).unwrap()
    }
    fn restart(&mut self) {
        self.service = Arc::new(OrchestrationService::open_in_memory("temporary").unwrap());
        self.service = Arc::new(OrchestrationService::open_persistent(&self.root, "demo").unwrap());
        self.subscription = self.service.subscribe("main").unwrap().subscription_id;
    }
    fn count(&self) -> i64 {
        self.core
            .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
            .unwrap()
    }
}

#[tokio::test]
async fn r621_create_get_duplicate_and_reopen_use_real_session_rows_without_opening_a_client() {
    let mut f = setup();
    assert_eq!(f.list()["items"], json!([]));
    let one = f.save("Atlas UI");
    assert_eq!(
        one["entry"],
        json!({"name":"Dev · Atlas UI","protocol":"Browser",
        "address":"http://127.0.0.1:5173/","developmentOnly":true,"hasCredentials":false,"port":5173})
    );
    assert!(one["originalOperationId"].is_null());
    let summary = f.list();
    assert_eq!(summary["items"][0]["name"], "Dev · Atlas UI");
    assert!(!summary.to_string().contains("127.0.0.1"));
    assert_eq!(f.get(&one).unwrap()["profile"], one);
    let review = f.call(duplicate(&one, "本机预览 B")).unwrap();
    assert_eq!(review["original"], one);
    assert_eq!(review["action"], DUPLICATE);
    assert_eq!(review["entry"]["address"], one["entry"]["address"]);
    let two = f.call(apply(&review)).unwrap()["profile"].clone();
    assert_eq!(two["originalOperationId"], one["operationId"]);
    assert_ne!(two["operationId"], one["operationId"]);
    assert_ne!(two["source"], one["source"]);
    let rows = db::list_sessions(&f.core, None).unwrap();
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0].id, rows[1].id);
    for row in rows {
        assert_eq!(row.session_type.as_str(), "Browser");
        assert_eq!(row.host, "http://127.0.0.1:5173/");
        assert_eq!(row.port, 0);
        assert_eq!(row.auth_method.as_str(), "None");
        assert_eq!(row.options_json, "{}");
        assert!(
            row.last_connected_at.is_none() && row.username.is_none() && row.group_path.is_none()
        );
        assert!(!one.to_string().contains(&row.id));
    }
    f.restart();
    assert_eq!(f.get(&one).unwrap()["profile"], one);
    assert_eq!(f.get(&two).unwrap()["profile"], two);
    assert!(f.call(apply(&review)).is_err());
    assert_eq!(f.count(), 2);
}

#[tokio::test]
async fn r621_no_general_catalog_or_production_record_can_be_adopted_or_overwritten() {
    let f = setup();
    f.core.execute_batch(
        "INSERT INTO sessions(id,name,session_type,host,username,auth_method,options_json,created_at,updated_at)
         VALUES('original','Dev · Sample','SSH','internal.example.invalid','private','\"Password\"',
          '{\"password\":\"vault:private\"}',1,1),
           ('untrusted','Dev · Hidden','Browser','http://127.0.0.1:5173/',NULL,'\"None\"','{}',1,1)"
    ).unwrap();
    assert!(f.call(create("sample", 5555)).is_err());
    assert!(f.get(&json!({"operationId":"original"})).is_err());
    assert_eq!(f.list()["items"], json!([]));
    let visible = f.save("Visible");
    assert_eq!(f.list()["items"].as_array().unwrap().len(), 1);
    let mut wrong = duplicate(&visible, "New");
    wrong["source"] = json!("0".repeat(64));
    assert!(f.call(wrong).is_err());
    let profile = db::get_session(&f.core, "original").unwrap();
    assert_eq!(profile.host, "internal.example.invalid");
    assert!(profile.options_json.contains("vault:private"));
    let output = f.list().to_string();
    for secret in [
        "private",
        "vault:",
        "original",
        "Hidden",
        "internal.example.invalid",
        "Sample",
    ] {
        assert!(!output.contains(secret));
    }
    assert_eq!(f.count(), 3);
}

#[tokio::test]
async fn r621_invalid_ports_labels_fields_and_wire_operations_cannot_request_a_connection() {
    let f = setup();
    for label in [
        "",
        " ",
        "  A",
        "A ",
        "1  2",
        "---",
        "_",
        "x\u{202e}y",
        "title\nvalue",
        "/admin",
        "http://localhost",
        "127.0.0.1",
        "vault:secret",
        "api_key=value",
        "ghp_0123456789",
        "AIza01234567",
        &"a".repeat(41),
        &"文".repeat(33),
    ] {
        assert!(f.call(create(label, 1080)).is_err(), "{label}");
    }
    for port in [0, 1, 80, 443, 1023] {
        assert!(f.call(create("sample", port)).is_err());
    }
    for port in [1024, 65535] {
        assert!(f.call(create("本机", port)).is_ok());
    }
    let bad = |action| {
        serde_json::from_value::<Request>(json!({
            "generation":"demo","subscriptionId":f.subscription,"profile":action
        }))
        .is_err()
    };
    for action in [
        json!({"type":"session.create","label":"A","port":65536}),
        json!({"type":"session.create","label":"A","port":"5173"}),
        json!({"type":"session.list","includeAll":true}),
        json!({"type":"session.update"}),
        json!({"type":"session.delete"}),
        json!({"type":"session.quick_connect"}),
        json!({"type":"browser.navigate"}),
    ] {
        assert!(bad(action));
    }
    for key in [
        "host",
        "url",
        "path",
        "id",
        "options",
        "username",
        "authMethod",
        "credential",
        "sessionId",
        "vault",
    ] {
        let mut changed = create("One", 5173);
        changed[key] = json!("other");
        assert!(bad(changed));
    }
    assert_eq!(f.count(), 0);
}

#[tokio::test]
async fn r621_original_window_subscription_and_vault_must_survive_through_personal_confirmation() {
    let mut f = setup();
    assert!(capture(&f.service, "detached").is_err());
    let side = f.service.subscribe("side").unwrap();
    assert!(!side.capabilities.iter().any(|s| s == "session.devBrowser"));
    let mut foreign = f.request(create("copy", 3030));
    foreign.subscription_id = side.subscription_id;
    assert!(
        foreign
            .apply(&f.service, f.service.vault_epoch(), &f.core)
            .is_err()
    );
    let view = f.call(create("One", 3030)).unwrap();
    let old_epoch = f.service.vault_epoch();
    f.service.on_vault_locked(now_ms()).unwrap();
    assert!(f.call(apply(&view)).is_err());
    f.service.on_vault_unlocked();
    assert!(
        f.request(apply(&view))
            .apply(&f.service, old_epoch, &f.core)
            .is_err()
    );
    f.subscription = f.service.subscribe("main").unwrap().subscription_id;
    let view = f.call(create("One", 3030)).unwrap();
    assert!(f.service.unsubscribe_window(&f.subscription, "main"));
    assert!(f.call(apply(&view)).is_err());
    f.subscription = f.service.subscribe("main").unwrap().subscription_id;
    assert!(f.call(apply(&view)).is_err());
    let active = f.call(create("Two", 3030)).unwrap();
    f.restart();
    assert!(f.call(apply(&active)).is_err());
    let current = f.call(create("Three", 3030)).unwrap();
    f.service.shutdown();
    assert!(f.call(apply(&current)).is_err());
    assert_eq!(f.count(), 0);
}

#[tokio::test]
async fn r621_decline_expiry_wrong_decision_and_replacement_never_create_a_shortcut() {
    let f = setup();
    let review = || f.call(create("One", 1024)).unwrap();
    let first = review();
    let replacement = review();
    assert!(f.call(apply(&first)).is_err());
    let close = json!({"type":"dismiss","review":replacement["review"]});
    assert_eq!(f.call(close.clone()).unwrap()["status"], "dismissed");
    assert!(f.call(close).is_err());
    assert!(f.call(apply(&replacement)).is_err());
    for key in ["developmentOnly", "confirmed", "operationId", "action"] {
        let view = review();
        let mut wrong = apply(&view);
        wrong[key] = match key {
            "operationId" => json!(Uuid::new_v4().to_string()),
            "action" => json!(DUPLICATE),
            _ => json!(false),
        };
        assert!(f.call(wrong).is_err());
        assert!(f.call(apply(&view)).is_err());
    }
    let expired = review();
    f.service
        .worker_sessions
        .dev_profiles
        .review
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .opened -= TTL + 1;
    assert!(f.call(apply(&expired)).is_err());
    let current = review();
    let _ = f.list();
    assert!(f.call(apply(&current)).is_err());
    assert_eq!(f.count(), 0);
}

#[path = "copy/tests/mod.rs"]
mod copy_tests;
#[path = "hosted.rs"]
mod hosted;
#[path = "integrity_tests.rs"]
mod integrity;
