use super::super::indexes::Index;
use super::*;

fn indexed() -> Value {
    let mut row = entry();
    row["indexes"] = json!(["by_name", "shapes_pkey"]);
    row
}

fn target() -> catalog::Target {
    serde_json::from_value(indexed()).unwrap()
}

fn setup() -> Fixture {
    let source = indexed();
    catalog::CATALOG.set(Some(json!([source]).to_string()));
    Fixture::setup(source, "synthetic-db-value")
}

fn rows() -> Vec<Index> {
    let t = target();
    vec![
        Index::btree(
            &t,
            0,
            "by_name".into(),
            2,
            vec!["name".into(), "shape_id".into()],
            false,
            false,
        )
        .unwrap(),
        Index::btree(
            &t,
            1,
            "shapes_pkey".into(),
            1,
            vec!["shape_id".into()],
            true,
            true,
        )
        .unwrap(),
    ]
}

#[test]
fn r466_pg_indexes_require_a_bounded_exact_selection_and_one_reviewed_action() {
    for names in [
        Value::Null,
        json!([]),
        json!("by_name"),
        json!(["other.shape"]),
        json!(["lower(name)"]),
        json!(["*"]),
        json!(["bad name"]),
        json!(["a", "a"]),
        json!((0..17).map(|i| format!("key_{i}")).collect::<Vec<_>>()),
    ] {
        let mut row = indexed();
        row["indexes"] = names;
        assert!(catalog::parse(&json!([row]).to_string()).is_err());
    }
    let mut other = mysql::entry();
    other["indexes"] = indexed()["indexes"].clone();
    assert!(catalog::parse(&json!([other]).to_string()).is_err());
    let mut row = indexed();
    row["indexes"] = json!((0..16).map(|i| format!("key_{i}")).collect::<Vec<_>>());
    assert!(catalog::parse(&json!([row]).to_string()).is_ok());
    catalog::CATALOG.set(Some(json!([indexed()]).to_string()));
    assert!(configured(PG_INDEXES));
    assert!(!configured(ACTION));
    assert!(single_plan("Codex", &[PG_INDEXES.into()]).unwrap());
    assert!(single_plan("Codex", &[ACTION.into(), PG_INDEXES.into()]).is_err());
    assert!(single_plan("Taomni Built-in", &[PG_INDEXES.into()]).is_err());
    catalog::CATALOG.set(None);
}

#[test]
fn r466_legacy_column_scope_digest_and_projected_fields_stay_independent() {
    use sha2::{Digest, Sha256};
    let cols: catalog::Target = serde_json::from_value(entry()).unwrap();
    let t = target();
    assert_eq!(serde_json::to_value(&cols).unwrap(), entry());
    assert!(cols.preview().get("indexes").is_none());
    assert_eq!(
        cols.digest(),
        hex::encode(Sha256::digest(
            json!(["worker.session.pg.v1", cols]).to_string()
        ))
    );
    assert_eq!(cols.scope().action(), ACTION);
    assert_eq!(t.scope().action(), PG_INDEXES);
    assert_eq!(t.scope().policy(), "worker.session.postgres.indexes.v1");
    assert_ne!(cols.digest(), t.digest());
    let mut changed = t.clone();
    changed.indexes.reverse();
    assert_ne!(changed.digest(), t.digest());
    assert!(projection().response(&t, "id").is_err());
    assert!(Projection::Indexes(rows()).response(&cols, "id").is_err());
    assert!(
        Projection::Indexes(rows())
            .response(&changed, "id")
            .is_err()
    );
}

#[test]
fn r466_index_names_columns_counts_and_key_order_must_match_the_approved_projection() {
    let t = target();
    for (ordinal, name, count, keys, unique, primary) in [
        (0, "unapproved", 1, vec!["shape_id"], false, false),
        (1, "by_name", 1, vec!["shape_id"], false, false),
        (0, "by_name", 2, vec!["name"], false, false),
        (0, "by_name", 0, vec![], false, false),
        (0, "by_name", 1, vec!["name"], false, true),
        (0, "by_name", 2, vec!["name", "name"], true, false),
        (0, "by_name", 2, vec!["name", "hidden"], true, false),
    ] {
        assert!(
            Index::btree(
                &t,
                ordinal,
                name.into(),
                count,
                keys.into_iter().map(str::to_owned).collect(),
                unique,
                primary
            )
            .is_err()
        );
    }
    let mut duplicate_primary = rows();
    duplicate_primary[0] =
        Index::btree(&t, 0, "by_name".into(), 1, vec!["name".into()], true, true).unwrap();
    assert!(
        Projection::Indexes(duplicate_primary)
            .response(&t, "id")
            .is_err()
    );
    let mut partial = rows();
    partial.pop();
    assert!(Projection::Indexes(partial).response(&t, "id").is_err());
    let mut reversed = rows();
    reversed.reverse();
    assert!(Projection::Indexes(reversed).response(&t, "id").is_err());
    assert_eq!(
        Projection::Indexes(rows()).response(&t, "id").unwrap()["indexes"][0]["columns"],
        json!(["name", "shape_id"])
    );
}

#[tokio::test]
async fn r466_column_and_index_plans_on_the_same_postgres_login_only_list_their_targets() {
    let mut column = entry();
    column["id"] = json!("columns");
    let source = json!([column, indexed()]).to_string();
    for action in [ACTION, PG_INDEXES] {
        catalog::CATALOG.set(Some(source.clone()));
        let f = Fixture::with_plan(indexed(), "synthetic-db-value", Some(action));
        let list = f.command(json!({"type":"list"})).unwrap();
        redacted(&list);
        assert_eq!(list["targets"].as_array().unwrap().len(), 1);
        let shown = &list["targets"][0];
        let foreign = if action == ACTION {
            assert!(shown.get("indexes").is_none());
            target()
        } else {
            assert_eq!(shown["indexes"], indexed()["indexes"]);
            serde_json::from_value(column.clone()).unwrap()
        };
        assert!(
            f.command(json!({"type":"review","targetRef":foreign.digest(),"route":list["route"]}))
                .is_err()
        );
        assert_eq!(f.review().unwrap()["target"], *shown);
        assert_eq!(f.history(), json!([]));
    }
}

#[tokio::test]
async fn r466_only_the_bound_worker_can_consume_validated_indexes_once_without_extra_parameters() {
    let f = setup();
    let op = f.operation();
    let read = json!({"action":PG_INDEXES,"operationId":op.id});
    assert!(!f.invoke(read.clone()).ok);
    assert!(op.publish(projection()).is_err());
    let mut incomplete = rows();
    incomplete.pop();
    assert!(op.publish(Projection::Indexes(incomplete)).is_err());
    assert_eq!(f.history()[0]["state"], "reading");
    op.publish(Projection::Indexes(rows())).unwrap();
    for wrong in [
        json!({"action":ACTION,"operationId":op.id}),
        json!({"action":MYSQL,"operationId":op.id}),
        json!({"action":PG_INDEXES,"operationId":op.id,"indexes":["by_name"]}),
        json!({"action":PG_INDEXES,"operationId":op.id,"sql":"select 1"}),
        json!({"action":PG_INDEXES,"operationId":Uuid::new_v4().to_string()}),
    ] {
        assert!(!f.invoke(wrong).ok);
    }
    let list = f.invoke(json!({"action":"session.list"})).result.unwrap();
    assert_eq!(list["items"][0]["action"], PG_INDEXES);
    assert_eq!(list["items"][0]["state"], "ready");
    assert!(!list.to_string().contains("by_name"));
    let one = f.invoke(read.clone()).result.unwrap();
    assert_eq!(
        one,
        Projection::Indexes(rows())
            .response(&target(), &op.id)
            .unwrap()
    );
    redacted(&one);
    assert!(!f.invoke(read).ok);
    assert!(op.data.lock().unwrap().is_none());
    let history = f.history();
    assert_eq!(history[0]["state"], "consumed");
    redacted(&history);
    for private in [
        "shape_id",
        "shapes_pkey",
        "by_name",
        "localhost",
        "shape_reader",
    ] {
        assert!(!history.to_string().contains(private));
    }
}

#[tokio::test]
async fn r466_selection_or_saved_session_change_invalidates_an_unconsumed_operation() {
    let f = setup();
    let old = f.review().unwrap();
    let mut next = indexed();
    next["indexes"] = json!(["shapes_pkey", "by_name"]);
    catalog::CATALOG.set(Some(json!([next]).to_string()));
    assert!(
        f.command(json!({"type":"start","review":old["review"],"confirmed":true}))
            .is_err()
    );
    assert!(f.history().as_array().unwrap().is_empty());
    catalog::CATALOG.set(Some(json!([indexed()]).to_string()));
    let op = f.operation();
    op.publish(Projection::Indexes(rows())).unwrap();
    catalog::CATALOG.set(Some(json!([next]).to_string()));
    assert!(op.ensure_current().is_err());
    assert!(
        !f.invoke(json!({"action":PG_INDEXES,"operationId":op.id}))
            .ok
    );
    op.finish("revoked");
    catalog::CATALOG.set(Some(json!([indexed()]).to_string()));
    let op = f.operation();
    f.db.execute_batch("UPDATE sessions SET host='other'; UPDATE sessions SET host='localhost';")
        .unwrap();
    assert!(op.publish(Projection::Indexes(rows())).is_err());
    op.finish("revoked");
}

#[tokio::test]
async fn r466_cancellation_and_vault_lock_withdraw_both_pending_and_ready_index_metadata() {
    let f = setup();
    let op = f.operation();
    assert_eq!(
        f.command(json!({"type":"cancel","operationId":op.id}))
            .unwrap()["status"],
        "cancelling"
    );
    assert!(op.stop.is_cancelled());
    assert!(op.publish(Projection::Indexes(rows())).is_err());
    op.finish("cancelled");
    let second = f.operation();
    second.publish(Projection::Indexes(rows())).unwrap();
    let old = f.owner.vault_epoch();
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(second.stop.is_cancelled());
    assert!(second.data.lock().unwrap().is_none());
    assert!(
        !f.invoke(json!({"action":PG_INDEXES,"operationId":second.id}))
            .ok
    );
    assert!(
        f.request(json!({"type":"history"}))
            .apply(&f.owner, old)
            .is_err()
    );
}

#[tokio::test]
async fn r466_restart_and_backup_close_index_receipts_together_with_their_audit_rows() {
    let f = setup();
    let op = f.operation();
    op.publish(Projection::Indexes(rows())).unwrap();
    let snapshot = f.temp.path().join("backup.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&snapshot)
        .unwrap();
    let backup = Connection::open(&snapshot).unwrap();
    let store = f.owner.store_guard().unwrap();
    recover(&store.conn, now_ms()).unwrap();
    for db in [&backup, &store.conn] {
        let row:(String,String,String,String)=db.query_row(
            "SELECT r.action,r.state,a.policy,a.result FROM worker_session_receipts r JOIN audit_log a USING(operation_id) WHERE r.operation_id=?1",
            [&op.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap();
        assert_eq!(
            row,
            (
                PG_INDEXES.into(),
                "revoked".into(),
                "worker.session.postgres.indexes.v1".into(),
                "revoked".into()
            )
        );
    }
    drop(store);
    assert!(
        !f.invoke(json!({"action":PG_INDEXES,"operationId":op.id}))
            .ok
    );
}
