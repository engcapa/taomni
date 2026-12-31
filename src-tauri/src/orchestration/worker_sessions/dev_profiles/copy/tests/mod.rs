//! Synthetic editor data in the regular temporary session and Agent DBs.
//! No navigation, external services, Vault entries or installed profiles.
use super::super::copy::harness;
use super::*;
use crate::session::models::{AuthMethod, SessionConfig, SessionType};

mod boundary;
mod hosted;
mod integrity;

const ID: &str = "d3085bca-79df-46ce-aa21-08e5928c7f2d";
const OPTIONS: &str = r#"{"customIcon":"","autoConnect":false,"shortcut":"","description":"","tags":"public-development","disableAiWrite":true}"#;
const ADDRESS: &str = "http://127.0.0.1:5173/";
const CREATED: i64 = 1_720_000_000;

fn editor() -> SessionConfig {
    SessionConfig {
        id: ID.into(),
        name: "Dev Atlas".into(),
        session_type: SessionType::Browser,
        group_path: None,
        host: ADDRESS.into(),
        port: 0,
        username: None,
        auth_method: AuthMethod::None,
        options_json: OPTIONS.into(),
        created_at: CREATED,
        updated_at: CREATED,
        last_connected_at: None,
        sort_order: 0,
    }
}

fn source() -> Value {
    json!({"sessionId":ID,"label":"Atlas","port":5173,"createdAt":CREATED})
}

fn inspect() -> Value {
    json!({"type":"inspect","selected":source(),"label":"Preview"})
}

fn approve(first: &Value) -> Value {
    json!({"type":"approveSource","review":first["review"],"operationId":first["receipt"]["operationId"],
        "binding":first["receipt"]["binding"],"publicDevelopment":true,"acknowledgeHistory":true})
}

fn save(second: &Value) -> Value {
    json!({"type":"confirm","review":second["review"],"operationId":second["receipt"]["operationId"],
        "binding":second["receipt"]["binding"],"saveInLibrary":true,"noConnection":true})
}

fn read_back(second: &Value) -> Value {
    json!({"type":"readBack","receipt":second["receipt"],"selected":source(),"label":"Preview"})
}

fn library() -> Fixture {
    let f = setup();
    db::save_session(&f.core, &editor()).unwrap();
    f
}

impl Fixture {
    fn raw_copy(&self, action: Value) -> Value {
        json!({"generation":"demo","subscriptionId":self.subscription,"publicCopy":action})
    }

    fn send_copy(
        &self,
        raw: Value,
        epoch: u64,
        renderer: u64,
        current: u64,
        unlocked: bool,
    ) -> Result<Value> {
        harness::run(
            &self.service,
            &self.core,
            raw,
            epoch,
            renderer,
            current,
            unlocked,
        )
    }

    fn copy(&self, action: Value) -> Result<Value> {
        self.send_copy(
            self.raw_copy(action),
            self.service.vault_epoch(),
            9,
            9,
            true,
        )
    }

    fn proposal(&self) -> Value {
        let first = self.copy(inspect()).unwrap();
        self.copy(approve(&first)).unwrap()
    }

    fn no_write(&self) {
        assert_eq!(self.count(), 1);
        let n: i64 = self
            .service
            .store_guard()
            .unwrap()
            .conn
            .query_row(
                "SELECT count(*) FROM audit_log WHERE policy='session.library_copy.v1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(n, 0);
    }
}

#[tokio::test]
async fn r1366_editor_source_and_public_target_are_each_approved_once_and_read_back_exactly() {
    let f = library();
    let first = f.copy(inspect()).unwrap();
    assert_eq!(first["status"], "source");
    assert_eq!(
        first["source"],
        json!({"protocol":"Browser","sessionId":ID,
        "name":"Dev Atlas","createdAt":CREATED,"address":ADDRESS,"port":5173,
        "lastConnectedAt":null,"tag":"public-development"})
    );
    assert_eq!(first["entry"]["name"], "Dev · Preview");
    assert_eq!(first["entry"]["address"], ADDRESS);
    assert_eq!(first["entry"]["hasCredentials"], false);
    assert_eq!(first["aiWriteDisabled"], true);
    assert_eq!(first["workerGrant"], false);
    assert_eq!(first["generation"], "demo");
    assert_eq!(first["subscriptionId"], f.subscription);
    assert_eq!(
        first["expiresAtMs"].as_i64().unwrap() - first["receipt"]["issuedAtMs"].as_i64().unwrap(),
        TTL
    );
    let second = f.copy(approve(&first)).unwrap();
    assert_eq!(second["status"], "copy");
    assert_eq!(second["receipt"], first["receipt"]);
    assert_eq!(second["expiresAtMs"], first["expiresAtMs"]);
    assert_ne!(second["review"], first["review"]);
    assert!(f.copy(approve(&first)).is_err());
    f.no_write();
    let saved = f.copy(save(&second)).unwrap();
    assert_eq!(saved["status"], "saved");
    assert_eq!(saved["receipt"], second["receipt"]);
    assert_eq!(saved["review"], second["review"]);
    assert_eq!(saved["opened"], false);
    assert_eq!(saved["overwroteExisting"], false);
    assert!(f.copy(save(&second)).is_err());
    assert_eq!(f.count(), 2);
    assert_eq!(
        json!(db::get_session(&f.core, ID).unwrap()),
        json!(editor())
    );
    let copy = db::get_session(&f.core, saved["receipt"]["copyId"].as_str().unwrap()).unwrap();
    let at = second["receipt"]["issuedAtMs"].as_i64().unwrap() / 1000;
    assert_ne!(copy.id, ID);
    assert_eq!(
        json!(copy),
        json!(SessionConfig {
            id: copy.id.clone(),
            name: "Dev · Preview".into(),
            options_json: r#"{"disableAiWrite":true}"#.into(),
            created_at: at,
            updated_at: at,
            ..editor()
        })
    );
}

#[tokio::test]
async fn r1366_copy_never_yields_a_shareable_profile_or_carries_private_material_into_the_journal()
{
    let f = library();
    let proposal = f.proposal();
    let saved = f.copy(save(&proposal)).unwrap();
    let operation = saved["receipt"]["operationId"].as_str().unwrap();
    assert!(
        f.call(json!({"type":"session.get","operationId":operation}))
            .is_err()
    );
    assert!(
        f.call(json!({"type":"session.duplicate","operationId":operation,
        "source":saved["receipt"]["binding"],"label":"Again"}))
            .is_err()
    );
    assert_eq!(f.list()["items"], json!([]));
    let store = f.service.store_guard().unwrap();
    let settings: i64 = store
        .conn
        .query_row(
            "SELECT count(*) FROM settings WHERE key GLOB 'browser.profile.v1.*'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(settings, 0);
    let row:String=store.conn.query_row(
        "SELECT result FROM audit_log WHERE actor='desktop:main' AND policy='session.library_copy.v1'
         AND decision='authorized' AND operation_id=?1",[operation],|r|r.get(0)).unwrap();
    assert!(row.contains(saved["receipt"]["binding"].as_str().unwrap()));
    for secret in [
        ID,
        ADDRESS,
        "Atlas",
        "Preview",
        "options",
        "public-development",
        saved["receipt"]["copyId"].as_str().unwrap(),
    ] {
        assert!(!row.contains(secret));
    }
}

#[tokio::test]
async fn r1366_lost_receipt_checks_both_current_rows_and_the_original_approval_without_retrying() {
    let f = library();
    let approval = f.proposal();
    assert!(f.copy(read_back(&approval)).is_err());
    drop(f.copy(save(&approval)).unwrap());
    for _ in 0..2 {
        let matched = f.copy(read_back(&approval)).unwrap();
        assert_eq!(matched["status"], "matched");
        assert!(matched.get("review").is_none());
        assert_eq!(matched["receipt"], approval["receipt"]);
    }
    assert_eq!(f.count(), 2);
    db::delete_session(&f.core, approval["receipt"]["copyId"].as_str().unwrap()).unwrap();
    assert!(f.copy(read_back(&approval)).is_err());
    assert!(f.copy(save(&approval)).is_err());
    assert_eq!(f.count(), 1);
}

#[tokio::test]
async fn r1366_authorization_only_is_not_a_completed_write_and_does_not_allow_recreation() {
    let f = library();
    let second = f.proposal();
    let result = f.copy(save(&second)).unwrap();
    f.core
        .execute(
            "UPDATE sessions SET options_json='{}' WHERE id=?1",
            [result["receipt"]["copyId"].as_str().unwrap()],
        )
        .unwrap();
    assert!(f.copy(read_back(&second)).is_err());
    assert!(f.copy(inspect()).is_err());
    assert_eq!(f.count(), 2);
}

#[tokio::test]
async fn r1366_original_user_profiles_and_original_agent_profiles_remain_distinct() {
    let f = library();
    let legacy = f.save("Old");
    let mut mixed = inspect();
    mixed["selected"]["sessionId"] = json!(
        db::list_sessions(&f.core, None)
            .unwrap()
            .into_iter()
            .find(|v| v.name == "Dev · Old")
            .unwrap()
            .id
    );
    assert!(f.copy(mixed).is_err());
    let preview = f.call(duplicate(&legacy, "Old copy")).unwrap();
    let saved = f.call(apply(&preview)).unwrap();
    assert_eq!(
        saved["profile"]["originalOperationId"],
        legacy["operationId"]
    );
    let second = f.proposal();
    f.copy(save(&second)).unwrap();
    assert_eq!(f.list()["items"].as_array().unwrap().len(), 2);
    assert_eq!(f.count(), 4);
}
