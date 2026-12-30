//! Contract coverage uses private throwaway stores. No service or server.
use super::super::relation_stats::{Observation, Record};
use super::*;

pub(super) fn selected() -> Value {
    let mut row = entry();
    row.as_object_mut().unwrap().remove("columns");
    row["relationStats"] = json!({
        "databaseOid":19184,"namespaceOid":2200,"relationOid":19008,"fileNode":19008
    });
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
    json!({"confirmed":true,"acceptApproximation":true,"noBusinessAccess":true,
           "targetRef":row["targetRef"],"statsOwner":review["statsOwner"],
           "database":row["database"],"schema":row["schema"],"table":row["table"],
           "relationStats":row["relationStats"]})
}

fn record() -> Record {
    Record {
        database_oid: 19184,
        namespace_oid: 2200,
        relation_oid: 19008,
        file_node: 19008,
        tuples: 2607.0,
        pages: 39,
        block_bytes: 8192,
    }
}

fn sample(op: &Operation) -> Projection {
    Projection::RelationStats(
        Observation::checked(&op.approval.token, &target(), record()).unwrap(),
    )
}

fn claim(op: &Operation) -> Value {
    json!({"action":PG_STATS,"operationId":op.id})
}

pub(super) fn expected(id: &str, known: bool) -> Value {
    let rows = known.then(|| json!({"from":2000,"below":3000}));
    let heap = known.then(|| json!({"from":0,"below":1}));
    json!({"action":PG_STATS,"operationId":id,"schema":"public","table":"shapes",
           "source":"pgClassPlanner","estimatedRows":rows,"estimatedHeapMiB":heap})
}

#[test]
fn r1056_pg_stats_accepts_only_the_pinned_heap_without_any_column_or_other_projection() {
    let accepts = |row| catalog::parse(&json!([row]).to_string()).is_ok();
    assert!(accepts(selected()));
    let mut custom = selected();
    custom["relationStats"]["namespaceOid"] = json!(27044);
    custom["schema"] = json!("other");
    assert!(accepts(custom));
    for patch in [
        json!({"columns":["id"]}),
        json!({"indexes":["by_name"]}),
        json!({"engine":"mysql"}),
        json!({"serverMajor":17}),
        json!({"serverMajor":13}),
        json!({"environment":"production"}),
        json!({"classification":"public"}),
        json!({"database":"postgres"}),
        json!({"schema":"pg_catalog"}),
        json!({"schema":"other"}),
        json!({"table":"a.b"}),
        json!({"principal":"postgres"}),
        json!({"sql":"select *"}),
        json!({"relationStats":null}),
        json!({"foreignKey":foreign_key_flows::selected()["foreignKey"]}),
    ] {
        let mut candidate = selected();
        candidate
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(!accepts(candidate), "{patch}");
    }
    for key in ["databaseOid", "namespaceOid", "relationOid", "fileNode"] {
        let mut absent = selected();
        absent["relationStats"].as_object_mut().unwrap().remove(key);
        assert!(!accepts(absent));
        for value in [
            json!(0),
            json!(123),
            json!(4294967296_u64),
            json!("19008"),
            Value::Null,
        ] {
            let mut candidate = selected();
            candidate["relationStats"][key] = value;
            assert!(!accepts(candidate), "{key}");
        }
        let mut changed = selected();
        changed["relationStats"][key] = json!(22512);
        let changed: catalog::Target = serde_json::from_value(changed).unwrap();
        assert_ne!(target().digest(), changed.digest());
    }
    let mut injected = selected();
    injected["relationStats"]["column"] = json!("hidden");
    assert!(!accepts(injected));
    assert_eq!(serde_json::to_value(target()).unwrap(), selected());
    assert_eq!(
        target().scope().policy(),
        "worker.session.postgres.relation-stats.v1"
    );
    assert_eq!(target().preview()["columns"], json!([]));
    assert_eq!(
        target().preview()["relationStats"],
        selected()["relationStats"]
    );
    for original in [entry(), foreign_key_flows::selected()] {
        let legacy: catalog::Target = serde_json::from_value(original.clone()).unwrap();
        assert_eq!(serde_json::to_value(&legacy).unwrap(), original);
        assert!(legacy.preview().get("relationStats").is_none());
        assert!(Observation::checked("ticket", &legacy, record()).is_err());
    }
}

#[test]
fn r1056_pg_stats_requires_a_dedicated_catalog_principal_and_an_isolated_worker_plan() {
    let mut other = entry();
    other["id"] = json!("other");
    other["sessionId"] = json!(Uuid::new_v4().to_string());
    other["credentialId"] = json!(Uuid::new_v4().to_string());
    let pair = |other: &Value| catalog::parse(&json!([selected(), other]).to_string()).is_ok();
    assert!(!pair(&other));
    other["principal"] = json!("independent_reader");
    assert!(pair(&other));
    for field in ["sessionId", "credentialId"] {
        for id in [SESSION, CREDENTIAL] {
            let mut conflict = other.clone();
            conflict[field] = json!(id);
            assert!(!pair(&conflict));
        }
    }
    catalog::CATALOG.set(Some(json!([entry()]).to_string()));
    assert!(single_plan("Codex", &[PG_STATS.into()]).is_err());
    catalog::CATALOG.set(Some(json!([selected()]).to_string()));
    assert!(single_plan("Codex", &[PG_STATS.into()]).unwrap());
    assert!(single_plan("Taomni Built-in", &[PG_STATS.into()]).is_err());
    for action in [
        ACTION,
        PG_FOREIGN_KEY,
        PG_INDEXES,
        MYSQL,
        REDIS_GET,
        "model.request",
        "worktree:write",
    ] {
        assert!(single_plan("Codex", &[PG_STATS.into(), action.into()]).is_err());
    }
    catalog::CATALOG.set(None);
}

#[test]
fn r1056_pg_stats_preserves_unknown_and_half_open_boundaries_without_exact_counts() {
    let evaluate = |tuples: f64, pages, block_bytes| {
        let value = Record {
            tuples,
            pages,
            block_bytes,
            ..record()
        };
        Observation::checked("token", &target(), value)
            .unwrap()
            .response(&target(), "op")
            .unwrap()
    };
    assert_eq!(evaluate(-1.0, 0, 8192), expected("op", false));
    assert_eq!(evaluate(-1.0, 13, 8192), expected("op", false));
    assert_eq!(
        evaluate(0.0, 0, 8192)["estimatedRows"],
        json!({"from":0,"below":1000})
    );
    for tuples in [2000.0, 2000.5, 2607.0, 2999.75] {
        assert_eq!(evaluate(tuples, 127, 8192), expected("op", true));
    }
    for block in [1024, 2048, 4096, 8192, 16384, 32768] {
        let value = evaluate(3000.0, 1048576 / block, block);
        assert_eq!(value["estimatedRows"], json!({"from":3000,"below":4000}));
        assert_eq!(value["estimatedHeapMiB"], json!({"from":1,"below":2}));
    }
    let top = evaluate(999_999_999_999.0, 134_217_727, 8192);
    assert_eq!(top["estimatedHeapMiB"]["below"], 1048576);
    assert_eq!(top["estimatedRows"]["below"], 1_000_000_000_000_u64);
}

#[test]
fn r1056_pg_stats_rejects_any_wrong_oid_rewrite_invalid_number_and_oversized_heap() {
    let target = target();
    assert!(Observation::checked("", &target, record()).is_err());
    for fault in 0..15 {
        let mut raw = record();
        match fault {
            0 => raw.database_oid += 1,
            1 => raw.namespace_oid = i64::MAX,
            2 => raw.relation_oid = -1,
            3 => raw.file_node += 1,
            4 => raw.tuples = -2.0,
            5 => raw.tuples = -0.5,
            6 => raw.tuples = f64::NAN,
            7 => raw.tuples = f64::NEG_INFINITY,
            8 => raw.tuples = f64::INFINITY,
            9 => raw.tuples = 1_000_000_000_000.0,
            10 => raw.pages = -1,
            11 => raw.pages = 0,
            12 => raw.pages = 134_217_728,
            13 => raw.block_bytes = 3072,
            _ => raw.block_bytes = -1024,
        }
        assert!(
            Observation::checked("ticket", &target, raw).is_err(),
            "{fault}"
        );
    }
    let observation = Observation::checked("ticket", &target, record()).unwrap();
    let mut rewritten = target.clone();
    rewritten.relation_stats.as_mut().unwrap().file_node += 1;
    assert!(observation.response(&rewritten, "op").is_err());
}

#[tokio::test]
async fn r1056_pg_stats_requires_owner_subscription_and_exact_acknowledgement_of_estimate_limits() {
    let f = setup();
    let owner = f.owner.subscribe("main").unwrap();
    assert_eq!(owner.settings["postgresStats"], true);
    assert_eq!(owner.settings["postgresForeignKey"], false);
    assert_ne!(
        f.owner.subscribe("detached").unwrap().settings["postgresStats"],
        true
    );
    assert!(
        execute(
            f.owner.clone(),
            "detached",
            f.request(json!({"type":"list"}))
        )
        .await
        .is_err()
    );
    let list = f.command(json!({"type":"list"})).unwrap();
    assert_eq!(list["targets"], json!([target().preview()]));
    redacted(&list);
    let cmd = json!({"type":"review","targetRef":target().digest(),"route":list["route"]});
    assert!(f.command(cmd.clone()).is_err());
    for other in ["setOwner", "hashOwner", "foreignKeyOwner"] {
        let mut invalid = cmd.clone();
        invalid[other] = json!(owner.subscription_id);
        assert!(f.command(invalid).is_err());
    }
    for fault in 0..14 {
        let review = f.review().unwrap();
        redacted(&review);
        let mut choice = consent(&review);
        match fault {
            0 => choice["confirmed"] = json!(false),
            1 => choice["acceptApproximation"] = json!(false),
            2 => choice["noBusinessAccess"] = json!(false),
            3 => choice["statsOwner"] = json!("other"),
            4 => choice["targetRef"] = json!("0".repeat(64)),
            5 => choice["database"] = json!("new_db"),
            6 => choice["schema"] = json!("stale"),
            7 => choice["table"] = json!("replacement"),
            8 => choice["relationStats"]["databaseOid"] = json!(19185),
            9 => choice["relationStats"]["namespaceOid"] = json!(19185),
            10 => choice["relationStats"]["relationOid"] = json!(19185),
            11 => choice["relationStats"]["fileNode"] = json!(19185),
            12 => assert!(f.owner.unsubscribe(review["statsOwner"].as_str().unwrap())),
            _ => {}
        }
        let mut start = json!({"type":"start","confirmed":true,"review":review["review"]});
        if fault != 13 {
            start["acknowledgeRelationStats"] = choice;
        }
        assert!(f.command(start).is_err(), "{fault}");
        assert_eq!(f.history(), json!([]));
    }
    let review = f.review().unwrap();
    let mut added = consent(&review);
    added["sql"] = json!("query");
    for malformed in [Value::Null, added, json!({"confirmed":true})] {
        assert!(
            serde_json::from_value::<Request>(json!({"generation":"g","taskId":f.task,
            "dispatchId":f.dispatch(),"command":{"type":"start","review":review["review"],
            "confirmed":true,"acknowledgeRelationStats":malformed}}))
            .is_err()
        );
    }
    let dismiss = json!({"type":"dismiss","review":review["review"]});
    assert!(f.command(dismiss.clone()).is_ok());
    assert!(f.command(dismiss).is_err());
    assert_eq!(f.history(), json!([]));
}

#[tokio::test]
async fn r1056_pg_stats_one_lease_gets_only_bands_after_publication_and_no_history_replay() {
    let f = setup();
    let op = f.operation();
    assert!(!f.invoke(claim(&op)).ok);
    assert!(op.publish(projection()).is_err());
    assert!(op.publish(Projection::Indexes(Vec::new())).is_err());
    assert!(
        op.publish(Projection::RelationStats(
            Observation::checked("other", &target(), record()).unwrap()
        ))
        .is_err()
    );
    op.publish(sample(&op)).unwrap();
    for bad in [
        json!({"action":ACTION,"operationId":op.id}),
        json!({"action":PG_INDEXES,"operationId":op.id}),
        json!({"action":PG_FOREIGN_KEY,"operationId":op.id}),
        json!({"action":PG_STATS,"operationId":op.id,"table":"other"}),
        json!({"action":PG_STATS,"operationId":op.id,"exact":true}),
        json!({"action":PG_STATS,"operationId":op.id,"sql":"select 1"}),
        json!({"action":PG_STATS,"operationId":Uuid::new_v4().to_string()}),
    ] {
        assert!(!f.invoke(bad).ok);
    }
    let listing = f.invoke(json!({"action":"session.list"})).result.unwrap();
    let status = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(listing["items"][0], status);
    assert_eq!(status["action"], PG_STATS);
    assert_eq!(status["state"], "ready");
    let result = f.invoke(claim(&op)).result.unwrap();
    assert_eq!(result, expected(&op.id, true));
    assert!(!f.invoke(claim(&op)).ok);
    assert!(op.data.lock().unwrap().is_none());
    assert_eq!(f.history()[0]["state"], "consumed");
    for item in [status, listing, f.history()] {
        redacted(&item);
        for key in [
            "shape_reader",
            "shapes",
            "shape_id",
            "geometry",
            "localhost",
            "relationOid",
            "pgClassPlanner",
            "estimatedRows",
            "estimatedHeapMiB",
        ] {
            assert!(!item.to_string().contains(key));
        }
    }
}

#[path = "relation_stats_lifecycle.rs"]
mod lifecycle;
