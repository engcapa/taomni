use super::*;

fn selected() -> Value {
    json!({"id":"feature_status","engine":"hbase","environment":"test","classification":"internal",
        "sessionId":SESSION,"credentialId":CREDENTIAL,"host":"reader.example.test","port":8443,"principal":"worker_ro",
        "hbase":{"serviceId":"a".repeat(32),"namespace":"qa","table":"rollout","row":"builds",
            "family":"config","qualifier":"active","certificateSha256":"b".repeat(64)}})
}

fn parse(row: &Value) -> Result<Vec<catalog::Target>> {
    catalog::parse(&json!([row]).to_string())
}

fn setup() -> Fixture {
    let entry = selected();
    catalog::CATALOG.set(Some(json!([entry]).to_string()));
    Fixture::setup(entry, &"s".repeat(43))
}

fn flag(op: &Operation) -> Projection {
    hbase::sample(&parse(&selected()).unwrap()[0], &op.approval.token, true)
}

#[test]
fn r541_separate_status_permission_denies_wider_plans_and_unqualified_catalogs() {
    let entry = selected();
    let t = parse(&entry).unwrap().remove(0);
    assert_eq!(t.scope(), Scope::HbaseFlag);
    assert_eq!(t.scope().destination(), "session:hbase");
    assert_eq!(t.scope().command(), COMMAND);
    catalog::CATALOG.set(Some(json!([entry]).to_string()));
    assert!(single_plan("Codex", &[HBASE_GET.into()]).unwrap());
    for other in [
        REDIS_GET,
        MYSQL,
        ACTION,
        "hbase.shell",
        "hbase.scan",
        "hbase.put",
    ] {
        assert!(single_plan("Codex", &[HBASE_GET.into(), other.into()]).is_err());
    }
    catalog::CATALOG.set(None);
    for (key, value) in [
        ("/environment", json!("production")),
        ("/classification", json!("confidential")),
        ("/principal", json!("hbase")),
        ("/engine", json!("redis")),
        ("/hbase/row", json!("a/b")),
        ("/hbase/table", json!("qa:rollout")),
        ("/hbase/qualifier", json!("*")),
        ("/hbase/family", json!("config:other")),
        ("/hbase/namespace", json!("default")),
        ("/hbase/serviceId", json!("0".repeat(32))),
        ("/hbase/certificateSha256", json!("A".repeat(64))),
    ] {
        let mut bad = entry.clone();
        *bad.pointer_mut(key).unwrap() = value;
        assert!(parse(&bad).is_err());
    }
    for key in [
        "url",
        "path",
        "command",
        "operation",
        "keytab",
        "scanner",
        "token",
    ] {
        let mut bad = entry.clone();
        bad["hbase"][key] = json!("other");
        assert!(parse(&bad).is_err());
    }
    let mut other = entry.clone();
    other["id"] = json!("other");
    other["hbase"]["qualifier"] = json!("disabled");
    assert_ne!(parse(&other).unwrap()[0].digest(), t.digest());
    assert!(catalog::parse(&json!([entry, other]).to_string()).is_err());
}

#[tokio::test]
async fn r541_exact_approval_releases_only_one_boolean_to_the_named_worker() {
    let f = setup();
    let plan = f.command(json!({"type":"list"})).unwrap();
    assert_eq!(
        plan["targets"],
        json!([parse(&selected()).unwrap()[0].preview()])
    );
    redacted(&plan);
    let op = f.operation();
    let t = parse(&selected()).unwrap().remove(0);
    assert!(op.publish(Projection::Flag(true)).is_err());
    assert!(op.publish(hbase::sample(&t, "unrelated", true)).is_err());
    let mut wrong = t.clone();
    wrong.hbase.as_mut().unwrap().qualifier = "unapproved".into();
    assert!(
        op.publish(hbase::sample(&wrong, &op.approval.token, true))
            .is_err()
    );
    op.publish(flag(&op)).unwrap();
    let read = json!({"action":HBASE_GET,"operationId":op.id});
    for option in [
        "table",
        "row",
        "key",
        "family",
        "qualifier",
        "command",
        "url",
        "credential",
    ] {
        let mut other = read.clone();
        other[option] = json!("override");
        assert!(!f.invoke(other).ok);
    }
    for action in [REDIS_GET, ACTION, "hbase.shell", "hbase.scan"] {
        assert!(!f.invoke(json!({"action":action,"operationId":op.id})).ok);
    }
    let result = f.invoke(read.clone()).result.unwrap();
    assert_eq!(
        result,
        json!({"action":HBASE_GET,"operationId":op.id,"value":true})
    );
    redacted(&result);
    assert!(!f.invoke(read).ok);
    let history = f.history();
    assert_eq!(history[0]["state"], "consumed");
    for hidden in [
        "worker_ro",
        "rollout",
        "builds",
        "qualifier",
        "config",
        "certificate",
        "value",
    ] {
        assert!(!history.to_string().contains(hidden));
    }
}

#[tokio::test]
async fn r541_changed_certificate_or_saved_connection_withdraws_the_original_result() {
    let f = setup();
    let op = f.operation();
    op.publish(flag(&op)).unwrap();
    let mut changed = selected();
    changed["hbase"]["certificateSha256"] = json!("4".repeat(64));
    catalog::CATALOG.set(Some(json!([changed]).to_string()));
    assert!(!f.invoke(json!({"action":HBASE_GET,"operationId":op.id})).ok);
    op.finish("revoked");
    catalog::CATALOG.set(Some(json!([selected()]).to_string()));
    let op = f.operation();
    f.db.execute(
        "UPDATE sessions SET options_json=json_set(options_json,'$.hbaseRestPath','/')",
        [],
    )
    .unwrap();
    assert!(op.publish(flag(&op)).is_err());
    op.finish("revoked");
    assert!(f.review().is_err());
}

#[tokio::test]
async fn r541_late_credentials_cancellation_and_relock_never_release_a_cell() {
    let f = setup();
    let op = f.operation();
    let digest = parse(&selected()).unwrap()[0].digest();
    f.vault
        .delete(&format!("agent.hbase.flag.{digest}"))
        .unwrap();
    f.vault
        .bind_hbase_reader(&digest, &"t".repeat(43), || Some(()))
        .unwrap();
    assert!(op.publish(flag(&op)).is_err());
    op.finish("revoked");
    let op = f.operation();
    assert_eq!(
        f.command(json!({"type":"cancel","operationId":op.id}))
            .unwrap()["status"],
        "cancelling"
    );
    assert!(op.publish(flag(&op)).is_err());
    op.finish("unconfirmed");
    let op = f.operation();
    op.publish(flag(&op)).unwrap();
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(op.data.lock().unwrap().is_none());
    assert!(!f.invoke(json!({"action":HBASE_GET,"operationId":op.id})).ok);
}

#[tokio::test]
async fn r541_recovery_and_backup_revoke_the_receipt_and_audit_without_values() {
    let f = setup();
    let op = f.operation();
    op.publish(flag(&op)).unwrap();
    let backup = f.temp.path().join("snapshot.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&backup)
        .unwrap();
    let archived = Connection::open(&backup).unwrap();
    let store = f.owner.store_guard().unwrap();
    recover(&store.conn, now_ms()).unwrap();
    for db in [&archived, &store.conn] {
        let (state,policy,result):(String,String,String)=db.query_row(
            "SELECT state,policy,result FROM worker_session_receipts INNER JOIN audit_log USING(operation_id) WHERE operation_id=?1",
            [&op.id],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
        assert_eq!(
            (state.as_str(), policy.as_str(), result.as_str()),
            ("revoked", "worker.session.hbase.flag.v1", "revoked")
        );
    }
}

fn provision() -> Fixture {
    let entry = selected();
    catalog::CATALOG.set(Some(json!([entry]).to_string()));
    Fixture::setup(entry, "")
}

fn bind_token(review: &Value, token: &str) -> Value {
    json!({"type":"bindHbaseReader","review":review["review"],
        "targetRef":review["target"]["targetRef"],"token":token,"confirmed":true})
}

#[tokio::test]
async fn r541_creating_a_vault_binding_never_starts_a_read_or_exposes_a_session_password() {
    let f = provision();
    let token = "secret_".repeat(8);
    let ticket = f.review().unwrap();
    assert_eq!(ticket["status"], "readerTokenRequired");
    let op = json!({"type":"start","review":ticket["review"],"confirmed":true});
    assert!(f.command(op).is_err());
    let ticket = f.review().unwrap();
    let digest = ticket["target"]["targetRef"].as_str().unwrap();
    let id = format!("agent.hbase.flag.{digest}");
    let request = bind_token(&ticket, &token);
    let reply = f.command(request.clone()).unwrap();
    assert_eq!(reply["status"], "readerBound");
    redacted(&reply);
    assert!(!reply.to_string().contains(&token));
    assert!(f.command(request).is_err());
    assert!(f.history().as_array().unwrap().is_empty());
    assert!(f.vault.has_hbase_reader(digest).unwrap());
    assert!(f.vault.resolve(&format!("vault:{id}")).is_err());
    assert!(
        f.vault
            .resolve_for_kind(&format!("vault:{id}"), "hbase-password")
            .is_err()
    );
    assert!(f.vault.get_fixed(&id).is_err());
    assert!(
        f.vault
            .put_fixed(&id, "hbase-password", "not allowed", "bad")
            .is_err()
    );
    assert!(f.vault.update(&id, "other").is_err());
    assert!(
        f.vault
            .bind_hbase_reader(digest, &"x".repeat(50), || Some(()))
            .is_err()
    );
    let new = f.review().unwrap();
    assert_eq!(new["status"], "review");
    assert!(f.command(bind_token(&new, &"a".repeat(50))).is_err());
    let op = f.operation();
    assert!(
        op.approval
            .remote()
            .unwrap()
            .source
            .credential()
            .unwrap()
            .as_str()
            == token
    );
    f.vault.delete(&id).unwrap();
    assert!(op.publish(flag(&op)).is_err());
    op.finish("revoked");
    assert_eq!(f.review().unwrap()["status"], "readerTokenRequired");
}

#[tokio::test]
async fn r541_binding_requires_live_personal_consent_and_unchanged_session_and_vault() {
    let f = provision();
    let token = "t".repeat(64);
    let id = parse(&selected()).unwrap()[0].digest();
    for (field, value) in [
        ("token", json!("a".repeat(42))),
        ("token", json!("z".repeat(129))),
        ("token", json!(format!("{token}\n"))),
        ("confirmed", json!(false)),
        ("targetRef", json!("e".repeat(64))),
    ] {
        let review = f.review().unwrap();
        let mut request = bind_token(&review, &token);
        request[field] = value;
        assert!(f.command(request).is_err());
        if field == "confirmed" {
            f.command(json!({"type":"dismiss","review":review["review"]}))
                .unwrap();
        }
        assert!(!f.vault.has_hbase_reader(&id).unwrap());
    }
    let ticket = f.review().unwrap();
    let request = bind_token(&ticket, &token);
    assert!(
        execute(f.owner.clone(), "other", f.request(request.clone()))
            .await
            .is_err()
    );
    f.vault.put("unrelated", "other", "unrelated").unwrap();
    assert!(f.command(request).is_err());
    let ticket = f.review().unwrap();
    f.db.execute(
        "UPDATE sessions SET options_json=json_set(options_json,'$.passwordRef','vault:another')",
        [],
    )
    .unwrap();
    assert!(f.command(bind_token(&ticket, &token)).is_err());
    assert!(f.review().is_err());
    f.db.execute(
        "UPDATE sessions SET options_json=json_remove(options_json,'$.passwordRef')",
        [],
    )
    .unwrap();
    let ticket = f.review().unwrap();
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(f.command(bind_token(&ticket, &token)).is_err());
    assert!(!f.vault.has_hbase_reader(&id).unwrap());
}

#[tokio::test]
async fn r541_a_changed_service_identity_needs_a_distinct_token_and_never_reuses_an_opening() {
    let f = setup();
    let original = f.review().unwrap();
    let mut other = selected();
    other["hbase"]["serviceId"] = json!("b".repeat(32));
    catalog::CATALOG.set(Some(json!([other]).to_string()));
    let start = json!({"type":"start","review":original["review"],"confirmed":true});
    assert!(f.command(start).is_err());
    let current = f.review().unwrap();
    assert_ne!(
        original["target"]["targetRef"],
        current["target"]["targetRef"]
    );
    assert_eq!(current["status"], "readerTokenRequired");
    let mut command = bind_token(&current, &"x".repeat(64));
    command["targetRef"] = original["target"]["targetRef"].clone();
    assert!(f.command(command).is_err());
    assert_eq!(f.review().unwrap()["status"], "readerTokenRequired");
}
