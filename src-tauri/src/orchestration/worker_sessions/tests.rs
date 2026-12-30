use super::*;
use crate::{
    orchestration::{
        billing_admission,
        contract::{
            CreateRunParams, ORCHESTRATION_PROTOCOL_V1, OrchestrationResponse, PrincipalRole,
        },
        ipc::{ProxyLease, cli_pairing, handle_ipc_envelope},
        live_reads::LiveReads,
    },
    vault::Vault,
};
use rusqlite::{Connection, params};
use tempfile::TempDir;

const SESSION: &str = "feab64e5-9bdb-43ec-b9dd-c92a5154e97f";
const CREDENTIAL: &str = "9cb3e4a7-a9f4-4400-88c8-0adb1ec84786";

fn entry() -> Value {
    json!({"id":"shapes","sessionId":SESSION,"credentialId":CREDENTIAL,"engine":"postgresql",
        "environment":"test","classification":"internal","host":"localhost","port":5432,
        "database":"geometry","principal":"shape_reader","serverMajor":16,"schema":"public","table":"shapes",
        "columns":["shape_id","name"]})
}

fn plan() -> CreateRunParams {
    CreateRunParams {
        project_id: "repo".into(),
        base_ref: "main".into(),
        lead_agent: "Codex".into(),
        objective: "inspect metadata".into(),
        policy_ref: None,
    }
}

struct Fixture {
    owner: Arc<OrchestrationService>,
    lease: ProxyLease,
    task: String,
    vault: Arc<Vault>,
    db: Connection,
    temp: TempDir,
}

#[path = "test_receipt_corruption.rs"]
mod test_receipt_corruption;

impl Drop for Fixture {
    fn drop(&mut self) {
        catalog::CATALOG.set(None);
        ssh::CATALOG.set(None);
        objects::CATALOG.set(None);
    }
}

impl Fixture {
    fn new() -> Self {
        catalog::CATALOG.set(Some(json!([entry()]).to_string()));
        Self::setup(entry(), "synthetic-db-value")
    }

    fn setup(target: Value, password: &str) -> Self {
        Self::with_plan(target, password, None)
    }

    fn with_plan(target: Value, password: &str, action: Option<&str>) -> Self {
        // Match a private profile even on hosts with a group-writable umask.
        let temp = crate::orchestration::store::snapshot::temporary(
            &std::env::temp_dir(),
            "agent-session-",
        )
        .unwrap();
        let vault = Arc::new(Vault::open(&temp.path().join("vault.db")).unwrap());
        vault.init("unit-only-vault-key").unwrap();
        Self::in_profile(target, password, action, temp, vault)
    }

    fn in_profile(
        target: Value,
        password: &str,
        action: Option<&str>,
        temp: TempDir,
        vault: Arc<Vault>,
    ) -> Self {
        let source: catalog::Target = serde_json::from_value(target.clone()).unwrap();
        if source.engine == Engine::Hbase {
            if !password.is_empty() {
                vault
                    .bind_hbase_reader(&source.digest(), password, || Some(()))
                    .unwrap();
            }
        } else {
            vault
                .put_fixed(
                    CREDENTIAL,
                    match source.engine {
                        Engine::Ssh | Engine::Sftp => "ssh-password",
                        Engine::S3 => "s3-secret-key",
                        Engine::Azure => "azure-bearer",
                        _ => "db-password",
                    },
                    "session",
                    password,
                )
                .unwrap();
        }
        let path = temp.path().join("sessions.db");
        let db = Connection::open(&path).unwrap();
        crate::session::db::init_db(&db).unwrap();
        db.execute("INSERT INTO sessions(id,name,session_type,host,port,username,options_json,created_at,updated_at)
                    VALUES(?1,'Private profile',?6,?2,?3,?4,?5,1,1)",
            params![SESSION,target["host"].as_str(),target["port"].as_i64(),target["principal"].as_str(),
                json!({"dbSsl":true,"dbDatabase":source.database,"dbRedisIndex":"0","passwordRef":format!("vault:{CREDENTIAL}"),
                    "networkSettings":{"proxyKind":"none","localForwards":[],"jumpSessionId":""}}).to_string(),source.engine.session_type()]).unwrap();
        if let Some(pin) = &source.hbase {
            let options = json!({"dbSsl":true,"hbaseConnectionMode":"rest","hbaseRestPath":"/taomni/hbase/v1/flag",
                "hbaseNamespace":pin.namespace,"hbaseAuthMethod":"simple",
                "networkSettings":{"proxyKind":"none","localForwards":[],"jumpSessionId":""}});
            db.execute(
                "UPDATE sessions SET options_json=?1 WHERE id=?2",
                params![options.to_string(), SESSION],
            )
            .unwrap();
        }
        if source.engine.storage() {
            let options = object_flows::options(&target);
            db.execute(
                "UPDATE sessions SET options_json=?1,host='',port=0,username=NULL WHERE id=?2",
                params![options.to_string(), SESSION],
            )
            .unwrap();
        }
        let mut service = OrchestrationService::open_persistent(temp.path(), "g").unwrap();
        service.live_reads = Some(LiveReads {
            db: Weak::new(),
            storage: Weak::new(),
            sftp: Weak::new(),
            lsp: Weak::new(),
            dap: Weak::new(),
            vault: Arc::downgrade(&vault),
            proxy_db: Some(path),
            settings_proxy_path: temp.path().join("proxy.json"),
        });
        let owner = Arc::new(service);
        let now = now_ms();
        let claim = owner
            .commit(|s| {
                let scope = [
                    "worktree:read".into(),
                    action.unwrap_or_else(|| source.scope().action()).into(),
                ];
                let (run, task, _) =
                    s.create_scoped_plan("desktop-human", &plan(), &scope[1..], now)?;
                s.approve_or_cancel_plan(
                    &run,
                    "desktop-human",
                    "approve",
                    Some("repo"),
                    Some("main"),
                    Some(&scope),
                    now,
                )?;
                let (claim, _) = billing_admission::claim(s, true, now)?.unwrap();
                assert_eq!(claim.task_id, task);
                s.mark_dispatch_active(&claim.dispatch_id, now)?;
                Ok(claim)
            })
            .unwrap();
        let lease = owner
            .leases
            .issue(
                format!("worker:{}", claim.task_id),
                PrincipalRole::Worker,
                "g",
                owner.instance_id(),
                Some(claim.run_id),
                Some(claim.dispatch_id),
                claim.epoch as u64,
                "cli",
                now,
            )
            .unwrap();
        Self {
            owner,
            task: claim.task_id,
            lease,
            vault,
            db,
            temp,
        }
    }

    fn dispatch(&self) -> &str {
        self.lease.dispatch_id.as_deref().unwrap()
    }

    fn request(&self, cmd: Value) -> Request {
        serde_json::from_value(
            json!({"generation":"g","taskId":self.task,"dispatchId":self.dispatch(),"command":cmd}),
        )
        .unwrap()
    }

    fn command(&self, cmd: Value) -> Result<Value> {
        self.request(cmd)
            .apply(&self.owner, self.owner.vault_epoch())
    }

    fn review(&self) -> Result<Value> {
        let list = self.command(json!({"type":"list"}))?;
        let target = &list["targets"][0];
        let mut command =
            json!({"type":"review","targetRef":target["targetRef"],"route":list["route"]});
        if target["engine"] == "redis" && target["redis"]["projection"] == "hashFlags" {
            command["hashOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target["engine"] == "redis" && target["redis"]["projection"] == "setMembers" {
            command["setOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target.get("mariadb").is_some() {
            command["mariadbOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target.get("relationStats").is_some() {
            command["statsOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        if target.get("foreignKey").is_some() {
            command["foreignKeyOwner"] = json!(self.owner.subscribe("main")?.subscription_id);
        }
        self.command(command)
    }

    fn operation(&self) -> Arc<Operation> {
        let review = self.review().unwrap();
        let cached = self
            .owner
            .worker_sessions
            .take(
                self.dispatch(),
                &self.task,
                review["review"].as_str().unwrap(),
                self.owner.vault_epoch(),
            )
            .unwrap();
        if cached.access.scope == Scope::RedisHashFlags {
            let target = &review["target"];
            let decision = serde_json::from_value(json!({"confirmed":true,
                "hashOwner":review["hashOwner"],"targetRef":target["targetRef"],
                "key":target["redis"]["keys"][0],"fields":target["redis"]["publicHash"]["fields"]
            }))
            .unwrap();
            redis::hash_approval::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::MariaColumns {
            let decision = serde_json::from_value(maria_flows::consent(&review)).unwrap();
            mariadb::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::PostgresStats {
            let decision = serde_json::from_value(stats_flows::consent(&review)).unwrap();
            relation_stats::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::PostgresForeignKey {
            let decision = serde_json::from_value(foreign_key_flows::consent(&review)).unwrap();
            foreign_key::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        if cached.access.scope == Scope::RedisSetMembers {
            let decision = serde_json::from_value(redis_set_flows::decision(&review)).unwrap();
            redis::set_approval::confirm(&self.owner, &cached, Some(&decision)).unwrap();
        }
        let op = Operation::new(cached).unwrap();
        op.start(&self.owner).unwrap();
        op
    }

    fn invoke(&self, params: Value) -> OrchestrationResponse {
        handle_ipc_envelope(
            &self.owner,
            &self.owner.leases,
            &json!({
                "handshake":{"protocol":ORCHESTRATION_PROTOCOL_V1,"generation":"g","instanceId":self.owner.instance_id(),
                    "leaseToken":self.lease.token,"capabilities":["cli",cli_pairing()]},
                "request":{"requestId":"a".repeat(64),"command":"domain.execute","protocol":ORCHESTRATION_PROTOCOL_V1,"params":params}
            }),
            "cli",
        )
    }

    fn history(&self) -> Value {
        self.command(json!({"type":"history"})).unwrap()["items"].clone()
    }
}

fn projection() -> Projection {
    Projection::Columns(vec![
        metadata::Column::new("shape_id", "shape_id".into(), "int4", false).unwrap(),
        metadata::Column::new("name", "name".into(), "varchar", true).unwrap(),
    ])
}

fn redacted(value: &Value) {
    let raw = value.to_string();
    for marker in [
        SESSION,
        CREDENTIAL,
        "synthetic-db-value",
        "vault:",
        "Private profile",
        "passwordRef",
        "credentialId",
    ] {
        assert!(!raw.contains(marker), "prohibited field in response");
    }
}

#[test]
fn r129_catalog_is_exact_bounded_and_pins_credential_origin() {
    let valid = entry();
    let list = catalog::parse(&json!([valid]).to_string()).unwrap();
    redacted(&list[0].preview());
    for patch in [
        json!({"database":"a;select"}),
        json!({"classification":"public"}),
        json!({"environment":"production"}),
        json!({"host":"example.com/foo"}),
        json!({"port":0}),
        json!({"principal":"postgres"}),
        json!({"schema":"pg_catalog"}),
        json!({"table":"*" }),
        json!({"columns":[]}),
        json!({"columns":["a","a"]}),
        json!({"columns":["a.b"]}),
        json!({"sessionId":CREDENTIAL}),
        json!({"credentialId":"ref"}),
        json!({"serverMajor":12}),
        json!({"sql":"SELECT 1"}),
        json!({"engine":"redis"}),
        json!({"password":"bad"}),
    ] {
        let mut row = valid.clone();
        row.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(
            catalog::parse(&json!([row]).to_string()).is_err(),
            "{patch}"
        );
    }
    let mut other = valid.clone();
    other["id"] = json!("other");
    other["table"] = json!("points");
    let rows = catalog::parse(&json!([valid, other]).to_string()).unwrap();
    assert_ne!(rows[0].digest(), rows[1].digest());
    other["host"] = json!("other.example");
    assert!(catalog::parse(&json!([valid, other]).to_string()).is_err());
    assert!(catalog::parse(&json!([valid, valid]).to_string()).is_err());
    assert!(catalog::parse(&" ".repeat(131073)).is_err());
}

#[tokio::test]
async fn r129_personal_review_target_is_short_lived_single_use_main_only() {
    let f = Fixture::new();
    let owner = &f.owner;
    assert!(
        execute(
            owner.clone(),
            "detached",
            f.request(json!({"type":"history"}))
        )
        .await
        .is_err()
    );
    let list = f.command(json!({"type":"list"})).unwrap();
    redacted(&list);
    assert_eq!(list["route"], json!({"mode":"settings"}));
    assert_eq!(list["targets"].as_array().unwrap().len(), 1);
    let first = f.review().unwrap();
    let current = f.review().unwrap();
    redacted(&first);
    assert_eq!(first["target"], list["targets"][0]);
    assert_ne!(first["review"], current["review"]);
    assert!(
        f.command(json!({"type":"start","review":first["review"],"confirmed":true}))
            .is_err()
    );
    assert!(
        f.command(json!({"type":"start","review":current["review"],"confirmed":false}))
            .is_err()
    );
    let dismiss = json!({"type":"dismiss","review":current["review"]});
    assert!(f.command(dismiss.clone()).is_ok());
    assert!(f.command(dismiss).is_err());
    assert_eq!(f.history(), json!([]));
    assert!(
        f.command(json!({"type":"review","targetRef":"stale","route":{"mode":"direct"}}))
            .is_err()
    );
    for cmd in [
        json!({"type":"start","review":first["review"]}),
        json!({"type":"list","sql":"select 1"}),
        json!({"type":"history","dispatch":"other"}),
        json!({"type":"review","targetRef":"x","route":{"mode":"direct","url":"http://unapproved"}}),
        json!({"type":"review","targetRef":"x","route":{"mode":"custom","url":"x","proxyPass":"x"}}),
    ] {
        assert!(
            serde_json::from_value::<Request>(
                json!({"taskId":f.task,"generation":"g","command":cmd})
            )
            .is_err()
        );
    }
    let old = f.review().unwrap();
    f.db.execute_batch("UPDATE sessions SET host='other'; UPDATE sessions SET host='localhost';")
        .unwrap();
    assert!(
        f.command(json!({"type":"start","review":old["review"],"confirmed":true}))
            .is_err()
    );
    assert_eq!(f.history(), json!([]));
    let old = f.review().unwrap();
    f.vault.update(CREDENTIAL, "other").unwrap();
    f.vault.update(CREDENTIAL, "synthetic-db-value").unwrap();
    assert!(
        f.command(json!({"type":"start","review":old["review"],"confirmed":true}))
            .is_err()
    );
    assert_eq!(f.history(), json!([]));
}

#[tokio::test]
async fn r129_only_bound_worker_can_read_one_projection_and_never_replay() {
    let f = Fixture::new();
    let list = json!({"action":"session.list"});
    assert_eq!(f.invoke(list.clone()).result.unwrap(), json!({"items":[]}));
    let op = f.operation();
    assert_eq!(f.history()[0]["state"], "reading");
    let get = json!({"action":"session.get","operationId":op.id});
    let read = json!({"action":ACTION,"operationId":op.id});
    assert_eq!(f.invoke(get.clone()).result.unwrap()["state"], "reading");
    assert!(!f.invoke(read.clone()).ok);
    assert!(
        !f.invoke(json!({"action":"session.list","runId":"elsewhere"}))
            .ok
    );
    assert!(
        !f.invoke(json!({"action":ACTION,"operationId":op.id,"sql":"SELECT 1"}))
            .ok
    );
    assert!(
        !f.invoke(json!({"action":ACTION,"operationId":Uuid::new_v4().to_string()}))
            .ok
    );
    op.publish(projection()).unwrap();
    assert!(op.publish(projection()).is_err());
    let state = f.invoke(get).result.unwrap();
    assert_eq!(state["state"], "ready");
    assert_eq!(
        f.invoke(list.clone()).result.unwrap()["items"],
        json!([state])
    );
    assert!(state.get("columns").is_none());
    assert!(!state.to_string().contains("localhost"));
    let response = f.invoke(read.clone());
    assert!(response.ok, "{:?}", response.error);
    let v = response.result.unwrap();
    assert_eq!(
        v,
        json!({"action":ACTION,"operationId":op.id,"schema":"public","table":"shapes",
        "columns":[{"name":"shape_id","category":"integer","nullable":false},{"name":"name","category":"text","nullable":true}]})
    );
    redacted(&v);
    assert!(op.stop.is_cancelled());
    assert!(op.data.lock().unwrap().is_none());
    assert!(!f.invoke(read).ok);
    assert_eq!(f.invoke(list).result.unwrap(), json!({"items":[]}));
    op.finish("revoked");
    let log = f.history();
    redacted(&log);
    assert_eq!(log[0]["state"], "consumed");
    assert!(!log.to_string().contains("shape_id"));
    assert!(!log.to_string().contains("localhost"));
    let s = f.owner.store_guard().unwrap();
    assert!(
        s.conn
            .execute("UPDATE worker_session_receipts SET state='ready'", [])
            .is_err()
    );
    assert!(
        s.conn
            .execute("UPDATE worker_session_receipts SET epoch=epoch+1", [])
            .is_err()
    );
    assert_eq!(
        s.conn
            .query_row(
                "SELECT result FROM audit_log WHERE operation_id=?1",
                [&op.id],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "consumed"
    );
}

#[tokio::test]
async fn r129_cancel_revoke_backup_restart_and_vault_lock_keep_terminal_evidence() {
    let f = Fixture::new();
    let first = f.operation();
    assert!(
        f.command(json!({"type":"cancel","operationId":"other"}))
            .is_err()
    );
    assert_eq!(
        f.command(json!({"type":"cancel","operationId":first.id}))
            .unwrap()["status"],
        "cancelling"
    );
    assert!(first.stop.is_cancelled());
    assert!(first.publish(projection()).is_err());
    first.finish("unconfirmed");
    assert_eq!(f.history()[0]["state"], "unconfirmed");
    let op = f.operation();
    op.publish(projection()).unwrap();
    let snapshot = f.temp.path().join("backup.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&snapshot)
        .unwrap();
    let backed = Connection::open(&snapshot).unwrap();
    for db in [&backed, &f.owner.store_guard().unwrap().conn] {
        if std::ptr::eq(db, &backed) {
            assert_eq!(
                db.query_row(
                    "SELECT COUNT(*) FROM settings WHERE key GLOB 'worker.session.*'",
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
                0
            );
        } else {
            recover(db, now_ms()).unwrap();
        }
        assert_eq!(db.query_row("SELECT state,result FROM worker_session_receipts JOIN audit_log USING(operation_id)
            WHERE operation_id=?1",[&op.id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).unwrap(),("revoked".into(),"revoked".into()));
    }
    assert!(!f.invoke(json!({"action":ACTION,"operationId":op.id})).ok);
    op.finish("revoked");
    let ready = f.operation();
    ready.publish(projection()).unwrap();
    assert_eq!(
        f.command(json!({"type":"cancel","operationId":ready.id}))
            .unwrap()["status"],
        "revoked"
    );
    assert!(ready.data.lock().unwrap().is_none());
    ready.finish("revoked");
    let op = f.operation();
    op.publish(projection()).unwrap();
    let epoch = f.owner.vault_epoch();
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(op.stop.is_cancelled());
    assert!(op.data.lock().unwrap().is_none());
    assert!(
        f.request(json!({"type":"history"}))
            .apply(&f.owner, epoch)
            .is_err()
    );
    assert!(!f.invoke(json!({"action":ACTION,"operationId":op.id})).ok);
}

#[tokio::test]
async fn r129_stale_settings_vault_kind_invalid_session_and_plan_fail_closed() {
    let f = Fixture::new();
    let source = Source::capture(&f.owner, &catalog::configured().unwrap()[0].digest()).unwrap();
    assert_eq!(source.credential().unwrap().as_str(), "synthetic-db-value");
    let op = f.operation();
    let path = f.temp.path().join("proxy.json");
    crate::proxy::AppProxyConfig::default().save(&path).unwrap();
    assert!(op.publish(projection()).is_err());
    op.finish("revoked");
    f.vault
        .put_fixed(CREDENTIAL, "ssh-password", "test", "wrong kind")
        .unwrap();
    let src = Source::capture(&f.owner, &catalog::configured().unwrap()[0].digest()).unwrap();
    assert!(src.credential().is_err());
    f.db.execute("UPDATE sessions SET options_json=json_set(options_json,'$.networkSettings.proxyKind','ssh-tunnel')",[]).unwrap();
    assert!(f.review().is_err());
    f.db.execute("UPDATE sessions SET options_json=json_set(options_json,'$.networkSettings.proxyKind','none','$.dbSsl',json('false'))",[]).unwrap();
    assert!(f.review().is_err());
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "DELETE FROM settings WHERE key GLOB 'worker.session.plan.*'",
            [],
        )
        .unwrap();
    assert!(f.command(json!({"type":"list"})).is_err());
}

#[tokio::test]
async fn r129_changed_grant_and_rotated_lease_invalidate_old_release() {
    let f = Fixture::new();
    let op = f.operation();
    op.publish(projection()).unwrap();
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE grants SET revoked_at=?1 WHERE dispatch_id=?2",
            params![now_ms(), f.dispatch()],
        )
        .unwrap();
    assert!(op.ensure_current().is_err());
    assert!(!f.invoke(json!({"action":ACTION,"operationId":op.id})).ok);
    op.finish("revoked");
    let f = Fixture::new();
    let op = f.operation();
    let lease = &f.lease;
    f.owner
        .leases
        .issue(
            lease.principal.clone(),
            lease.role,
            "g",
            f.owner.instance_id(),
            lease.run_id.clone(),
            lease.dispatch_id.clone(),
            lease.epoch,
            "cli",
            now_ms(),
        )
        .unwrap();
    assert!(op.ensure_current().is_err());
    assert!(op.publish(projection()).is_err());
    assert!(!f.invoke(json!({"action":"session.list"})).ok);
}

#[path = "hosted.rs"]
mod hosted;

#[path = "mysql_flows.rs"]
mod mysql_flows;

#[path = "redis_flows.rs"]
mod redis_flows;

#[path = "redis_counter_flows.rs"]
mod redis_counter_flows;
#[cfg(target_os = "linux")]
#[path = "redis_hash_flows.rs"]
mod redis_hash_flows;

#[path = "redis_set_flows.rs"]
mod redis_set_flows;

#[path = "hbase_flows.rs"]
mod hbase_flows;

#[tokio::test]
async fn r139_only_terminal_failures_can_carry_a_fixed_reason_and_recovery_preserves_it() {
    let f = Fixture::new();
    for outcome in ["route", "permissions", "failed"] {
        let op = f.operation();
        let early = f.owner.store_guard().unwrap().conn.execute(
            "INSERT INTO worker_session_failures(operation_id,reason) VALUES(?1,'permissions')",
            [&op.id],
        );
        assert!(early.is_err());
        op.finish(outcome);
        assert_eq!(f.history()[0]["state"], outcome);
        let saved = f.owner.store_guard().unwrap();
        let saved_state: String = saved
            .conn
            .query_row(
                "SELECT state FROM worker_session_receipts WHERE operation_id=?1",
                [&op.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(saved_state, "failed");
        let reason = saved.conn.query_row(
            "SELECT reason FROM worker_session_failures WHERE operation_id=?1",
            [&op.id],
            |r| r.get::<_, String>(0),
        );
        if outcome == "failed" {
            assert!(matches!(reason, Err(rusqlite::Error::QueryReturnedNoRows)));
            assert!(
                saved
                    .conn
                    .execute(
                        "INSERT INTO worker_session_failures VALUES(?1,'arbitrary-detail')",
                        [&op.id]
                    )
                    .is_err()
            );
        } else {
            assert_eq!(reason.unwrap(), outcome);
            assert!(
                saved
                    .conn
                    .execute(
                        "UPDATE worker_session_failures SET reason='route' WHERE operation_id=?1",
                        [&op.id]
                    )
                    .is_err()
            );
        }
        recover(&saved.conn, now_ms()).unwrap();
        drop(saved);
        assert_eq!(f.history()[0]["state"], outcome);
    }
    let history = f.history();
    redacted(&history);
    assert_eq!(history.as_array().unwrap().len(), 3);
}

#[path = "note_flows.rs"]
mod note_flows;
#[path = "object_flows.rs"]
mod object_flows;
#[path = "public_profile_flows.rs"]
mod public_profile_flows;
#[path = "workbook_flows.rs"]
mod workbook_flows;

#[path = "object_hosted.rs"]
mod object_hosted;

#[path = "ssh_flows.rs"]
mod ssh_flows;

#[tokio::test]
async fn r190_lease_extension_does_not_extend_a_database_approval() {
    let f = Fixture::new();
    let operation = f.operation();
    use crate::orchestration::ipc::{DEFAULT_LEASE_TTL_MS, renewal::Issuance};
    use sha2::{Digest, Sha256};
    let lease = &f.lease;
    let now = lease.expires_at_ms - 60_000;
    let issuance = Issuance {
        subject: &lease.principal,
        role: lease.role,
        run: lease.run_id.as_deref().unwrap(),
        dispatch: f.dispatch(),
        epoch: lease.epoch,
        generation: f.owner.generation(),
        instance: f.owner.instance_id(),
        cli: Sha256::digest(format!("{}\n", lease.token).as_bytes()).into(),
        delegate: None,
        expires: lease.expires_at_ms,
    };
    let updated = now + DEFAULT_LEASE_TTL_MS;
    let extension = f
        .owner
        .leases
        .prepare_extension(&issuance, now, updated)
        .unwrap();
    assert_eq!(extension.publish(now).unwrap(), updated);
    assert_eq!(operation.approval.access.deadline, lease.expires_at_ms);
    let listed = f.invoke(json!({"action":"session.list"})).result.unwrap();
    assert_eq!(listed["items"][0]["operationId"], operation.id);
    assert!(listed["items"][0]["expiresAtMs"].as_i64().unwrap() <= lease.expires_at_ms);
    operation.publish(projection()).unwrap();
    let read = json!({"action":ACTION,"operationId":operation.id});
    assert!(f.invoke(read.clone()).ok);
    assert!(!f.invoke(read).ok);
    let mut original = operation.approval.access.clone();
    let store = f.owner.store_guard().unwrap();
    original.verify(&f.owner, &store).unwrap();
    original.deadline = now_ms();
    assert!(original.verify(&f.owner, &store).is_err());
}

#[path = "chat_flows.rs"]
mod chat_flows;

#[path = "web_flows.rs"]
mod web_flows;

#[path = "index_flows.rs"]
mod index_flows;

#[path = "foreign_key_flows.rs"]
mod foreign_key_flows;
#[path = "maria_flows.rs"]
mod maria_flows;
#[path = "relation_stats_flows.rs"]
mod stats_flows;

#[path = "mysql_index_flows.rs"]
mod mysql_index_flows;
