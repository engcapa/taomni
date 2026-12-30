//! Signed-in app and CLI session contracts using disposable local stores.
//! No database socket, OS process or external role is used here.
use super::super::foreign_key::{Observation, Record};
use super::*;

pub(super) fn selected() -> Value {
    let mut row = entry();
    row["foreignKey"] = json!({"name":"shapes_palette_fk","table":"palettes","columns":["external_id","label"],
        "sourceOid":21000,"targetOid":21001,"constraintOid":21002});
    row
}
fn target() -> catalog::Target {
    serde_json::from_value(selected()).unwrap()
}
fn setup() -> Fixture {
    let row = selected();
    catalog::CATALOG.set(Some(json!([row]).to_string()));
    Fixture::setup(row, "synthetic-db-value")
}

pub(super) fn consent(review: &Value) -> Value {
    let row = &review["target"];
    json!({"confirmed":true,"bothTables":true,"targetRef":row["targetRef"],"foreignKeyOwner":review["foreignKeyOwner"],
       "schema":row["schema"],"table":row["table"],"columns":row["columns"],"foreignKey":row["foreignKey"]})
}
fn record() -> Record {
    Record {
        source_oid: 21000,
        target_oid: 21001,
        constraint_oid: 21002,
        name: "shapes_palette_fk".into(),
        columns: vec!["shape_id".into(), "name".into()],
        target_columns: vec!["external_id".into(), "label".into()],
        method: "f".into(),
        on_delete: "r".into(),
        on_update: "c".into(),
        deferrable: true,
        initially_deferred: false,
    }
}
fn sample(op: &Operation) -> Projection {
    Projection::ForeignKey(Observation::checked(&op.approval.token, &target(), record()).unwrap())
}
fn claim(op: &Operation) -> Value {
    json!({"action":PG_FOREIGN_KEY,"operationId":op.id})
}
pub(super) fn expected(id: &str) -> Value {
    json!({"action":PG_FOREIGN_KEY,"operationId":id,"schema":"public","table":"shapes",
        "constraint":"shapes_palette_fk","references":"palettes","pairs":[
          {"column":"shape_id","referencedColumn":"external_id"},
          {"column":"name","referencedColumn":"label"}],
        "match":"full","onUpdate":"cascade","onDelete":"restrict","deferrable":true,"initiallyDeferred":false})
}

#[test]
fn r946_pg_foreign_key_catalog_requires_disjoint_exact_oids_columns_and_supported_tables() {
    let accepted = |rows: Value| catalog::parse(&rows.to_string()).is_ok();
    assert!(accepted(json!([selected()])));
    for major in [13, 14, 15, 16, 17, 18] {
        let mut row = selected();
        row["serverMajor"] = json!(major);
        assert_eq!(accepted(json!([row])), (14..=16).contains(&major));
    }
    for change in [
        json!({"name":"bad.name"}),
        json!({"name":"Key"}),
        json!({"table":"public.palettes"}),
        json!({"table":"shapes"}),
        json!({"schema":"other"}),
        json!({"columns":[]}),
        json!({"columns":["label"]}),
        json!({"columns":["x","x"]}),
        json!({"columns":["external_id","*"]}),
        json!({"sourceOid":16383}),
        json!({"targetOid":21000}),
        json!({"targetOid":"21001"}),
        json!({"constraintOid":4294967296_u64}),
        json!({"constraintOid":21001}),
        json!({"foreignTable":"leak"}),
    ] {
        let mut row = selected();
        row["foreignKey"]
            .as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        assert!(!accepted(json!([row])), "{change}");
    }
    for wrong in [Value::Null, json!({}), json!([]), json!("all")] {
        let mut row = selected();
        row["foreignKey"] = wrong;
        assert!(!accepted(json!([row])));
    }
    for change in [
        json!({"indexes":["shapes_pkey"]}),
        json!({"schema":"pg_catalog"}),
        json!({"environment":"production"}),
        json!({"classification":"public"}),
        json!({"columns":["name","name"]}),
        json!({"table":"*"}),
        json!({"engine":"mysql"}),
    ] {
        let mut row = selected();
        row.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        assert!(!accepted(json!([row])));
    }
    for count in [1, 16, 17] {
        let mut row = selected();
        let cols = json!((0..count).map(|n| format!("v_{n}")).collect::<Vec<_>>());
        row["columns"] = cols.clone();
        row["foreignKey"]["columns"] = cols;
        assert_eq!(accepted(json!([row])), count <= 16);
    }
}

#[test]
fn r946_pg_foreign_key_cannot_alias_the_single_table_login_or_its_session_and_vault_entry() {
    let mut legacy = entry();
    legacy["id"] = json!("legacy");
    assert!(catalog::parse(&json!([legacy, selected()]).to_string()).is_err());
    legacy["sessionId"] = json!(Uuid::new_v4().to_string());
    legacy["credentialId"] = json!(Uuid::new_v4().to_string());
    assert!(catalog::parse(&json!([legacy, selected()]).to_string()).is_err());
    legacy["principal"] = json!("other_reader");
    assert!(catalog::parse(&json!([legacy, selected()]).to_string()).is_ok());
    for (key, id) in [
        ("sessionId", SESSION),
        ("sessionId", CREDENTIAL),
        ("credentialId", CREDENTIAL),
        ("credentialId", SESSION),
    ] {
        let mut alias = legacy.clone();
        alias[key] = json!(id);
        assert!(catalog::parse(&json!([alias, selected()]).to_string()).is_err());
    }
    let cols: catalog::Target = serde_json::from_value(entry()).unwrap();
    assert_eq!(serde_json::to_value(&cols).unwrap(), entry());
    assert!(cols.preview().get("foreignKey").is_none());
    assert_eq!(cols.scope().action(), ACTION);
    assert_ne!(target().digest(), cols.digest());
    let mut changed = target();
    changed.foreign_key.as_mut().unwrap().columns.reverse();
    assert_ne!(target().digest(), changed.digest());
    assert_eq!(
        target().scope().policy(),
        "worker.session.postgres.foreign-key.v1"
    );
    catalog::CATALOG.set(Some(json!([entry()]).to_string()));
    assert!(single_plan("Codex", &[PG_FOREIGN_KEY.into()]).is_err());
    catalog::CATALOG.set(Some(json!([selected()]).to_string()));
    assert!(single_plan("Codex", &[PG_FOREIGN_KEY.into()]).unwrap());
    for action in [
        ACTION,
        PG_INDEXES,
        MYSQL_INDEXES,
        "model.request",
        "worktree:write",
        REDIS_GET,
    ] {
        assert!(single_plan("Codex", &[PG_FOREIGN_KEY.into(), action.into()]).is_err());
    }
    assert!(single_plan("Taomni Built-in", &[PG_FOREIGN_KEY.into()]).is_err());
    catalog::CATALOG.set(None);
}

#[test]
fn r946_pg_foreign_key_wire_record_rejects_wrong_identity_dropped_pairs_and_unapproved_rules() {
    let target = target();
    for bad in 0..13 {
        let mut row = record();
        match bad {
            0 => row.source_oid += 3,
            1 => row.target_oid = -1,
            2 => row.constraint_oid = i64::MAX,
            3 => row.name = "other".into(),
            4 => row.columns.reverse(),
            5 => row.target_columns.reverse(),
            6 => {
                row.target_columns.pop();
            }
            7 => row.target_columns[0] = "hidden".into(),
            8 => row.method = "p".into(),
            9 => row.on_delete = "n".into(),
            10 => row.on_update = "d".into(),
            11 => {
                row.deferrable = false;
                row.initially_deferred = true;
            }
            _ => row.columns[1] = "shape_id".into(),
        }
        assert!(
            Observation::checked("ticket", &target, row).is_err(),
            "{bad}"
        );
    }
    let observed = Observation::checked("ticket", &target, record()).unwrap();
    assert_eq!(observed.response(&target, "op").unwrap(), expected("op"));
    let mut changed = target.clone();
    changed.foreign_key.as_mut().unwrap().constraint_oid += 1;
    assert!(observed.response(&changed, "op").is_err());
    let mut row = record();
    row.method = "s".into();
    row.on_update = "a".into();
    row.initially_deferred = true;
    let other = Observation::checked("ticket", &target, row)
        .unwrap()
        .response(&target, "op")
        .unwrap();
    assert_eq!(other["match"], "simple");
    assert_eq!(other["onUpdate"], "noAction");
    assert_eq!(other["initiallyDeferred"], true);
}

#[tokio::test]
async fn r946_pg_foreign_key_only_a_fresh_main_subscription_and_the_exact_pair_order_can_approve() {
    let f = setup();
    let main = f.owner.subscribe("main").unwrap();
    assert_eq!(main.settings["postgresForeignKey"], true);
    assert_eq!(main.settings["postgresIndexes"], false);
    assert_ne!(
        f.owner.subscribe("other").unwrap().settings["postgresForeignKey"],
        true
    );
    let list = f.command(json!({"type":"list"})).unwrap();
    assert_eq!(list["targets"], json!([target().preview()]));
    redacted(&list);
    let review = json!({"type":"review","targetRef":target().digest(),"route":list["route"]});
    assert!(f.command(review.clone()).is_err());
    for key in ["setOwner", "hashOwner"] {
        let mut wrong = review.clone();
        wrong[key] = json!(main.subscription_id);
        assert!(f.command(wrong).is_err());
    }
    for fault in 0..12 {
        let current = f.review().unwrap();
        redacted(&current);
        let mut expected = consent(&current);
        match fault {
            0 => expected["bothTables"] = json!(false),
            1 => expected["foreignKeyOwner"] = json!(main.subscription_id),
            2 => expected["columns"].as_array_mut().unwrap().reverse(),
            3 => expected["foreignKey"]["columns"]
                .as_array_mut()
                .unwrap()
                .reverse(),
            4 => expected["table"] = json!("other"),
            5 => expected["foreignKey"]["constraintOid"] = json!(21003),
            6 => expected["targetRef"] = json!("0".repeat(64)),
            7 => expected["confirmed"] = json!(false),
            8 => expected["schema"] = json!("private"),
            9 => expected["foreignKey"]["name"] = json!("other"),
            10 => assert!(
                f.owner
                    .unsubscribe(current["foreignKeyOwner"].as_str().unwrap())
            ),
            _ => {}
        }
        let mut start = json!({"type":"start","confirmed":true,"review":current["review"]});
        if fault != 11 {
            start["acknowledgeForeignKey"] = expected;
        }
        assert!(f.command(start).is_err(), "{fault}");
        assert_eq!(f.history(), json!([]));
    }
    let current = f.review().unwrap();
    for malformed in [
        Value::Null,
        json!({"sql":"select"}),
        json!({"confirmed":true}),
    ] {
        assert!(serde_json::from_value::<Request>(json!({"generation":"g","taskId":f.task,"dispatchId":f.dispatch(),
            "command":{"type":"start","review":current["review"],"confirmed":true,"acknowledgeForeignKey":malformed}})).is_err());
    }
}

#[tokio::test]
async fn r946_pg_foreign_key_missing_double_or_retired_consent_never_opens_an_operation() {
    let f = setup();
    for approve in [false, true] {
        let review = f.review().unwrap();
        let cached = f
            .owner
            .worker_sessions
            .take(
                f.dispatch(),
                &f.task,
                review["review"].as_str().unwrap(),
                f.owner.vault_epoch(),
            )
            .unwrap();
        if approve {
            let value = serde_json::from_value(consent(&review)).unwrap();
            let accept = || foreign_key::confirm(&f.owner, &cached, Some(&value));
            assert_eq!(accept().unwrap().unwrap(), target().digest());
            assert!(accept().is_err());
            assert!(
                f.owner
                    .unsubscribe(review["foreignKeyOwner"].as_str().unwrap())
            );
        }
        let op = Operation::new(cached).unwrap();
        assert!(op.start(&f.owner).is_err());
        assert!(
            f.owner
                .worker_sessions
                .find(f.dispatch())
                .unwrap()
                .is_none()
        );
        assert_eq!(f.history(), json!([]));
    }
}

#[tokio::test]
async fn r946_pg_foreign_key_only_the_original_lease_can_claim_ordered_metadata_once() {
    let f = setup();
    let op = f.operation();
    let command = claim(&op);
    assert!(!f.invoke(command.clone()).ok);
    assert!(op.publish(projection()).is_err());
    assert!(op.publish(Projection::Indexes(Vec::new())).is_err());
    assert!(
        op.publish(Projection::ForeignKey(
            Observation::checked("wrong", &target(), record()).unwrap()
        ))
        .is_err()
    );
    op.publish(sample(&op)).unwrap();
    for denied in [
        json!({"action":ACTION,"operationId":op.id}),
        json!({"action":PG_INDEXES,"operationId":op.id}),
        json!({"action":PG_FOREIGN_KEY,"operationId":op.id,"sql":"select 1"}),
        json!({"action":PG_FOREIGN_KEY,"operationId":op.id,"table":"other"}),
        json!({"action":PG_FOREIGN_KEY,"operationId":Uuid::new_v4().to_string()}),
    ] {
        assert!(!f.invoke(denied).ok);
    }
    let list = f.invoke(json!({"action":"session.list"})).result.unwrap();
    let status = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(list["items"][0], status);
    assert_eq!(status["action"], PG_FOREIGN_KEY);
    assert_eq!(status["state"], "ready");
    let received = f.invoke(command.clone()).result.unwrap();
    assert_eq!(received, expected(&op.id));
    assert!(!f.invoke(command).ok);
    assert!(op.data.lock().unwrap().is_none());
    let history = f.history();
    assert_eq!(history[0]["state"], "consumed");
    for item in [status, history] {
        redacted(&item);
        for denied in [
            "palettes",
            "external_id",
            "shapes_palette_fk",
            "shape_id",
            "shape_reader",
            "localhost",
            "constraintOid",
        ] {
            assert!(!item.to_string().contains(denied));
        }
    }
}

#[path = "foreign_key_lifecycle.rs"]
mod lifecycle;
