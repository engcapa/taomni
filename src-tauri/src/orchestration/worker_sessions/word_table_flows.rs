//! Use the real Office parser, admission, storage, in-memory Worker and
//! original main-window subscription. Only the OS picker is substituted.
use super::*;
use sha2::{Digest, Sha256};
const DOC: &[u8] =
    include_bytes!("../../../../qa-ui-auto-tests/fixtures/taoffice/planning-notes.docx");
const SOURCE: &str = "35c10a4762e536a56fb0c6d031b28ab7a9698b24faaea65600bb83c0b622fef8";
const PURPOSE: &str = "publicWordTable";
const POLICY: &str = "worker.word-table.cells.v1";
fn local() -> Local {
    let mut doc = Local::new(WORD_TABLE);
    doc.file = doc.file.with_file_name("planning-notes.docx");
    sample(&doc.file, DOC);
    doc
}
fn body(doc: &Local, cmd: Value) -> Value {
    let mut req = doc.body(cmd);
    req["purpose"] = json!(PURPOSE);
    req
}
fn call(doc: &Local, cmd: Value) -> Result<Value> {
    doc.run(body(doc, cmd), || panic!("picker only runs on choose"))
}
fn choose(doc: &Local) -> Result<Value> {
    doc.run(body(doc, json!({"type":"choose"})), || {
        Ok(Some(doc.file.clone()))
    })
}
fn review(doc: &Local, selected: &Value, table: u32, range: &str) -> Result<Value> {
    call(
        doc,
        json!({"type":"reviewPublicTable","review":selected["review"],"table":table,"range":range}),
    )
}
fn preview(doc: &Local) -> Value {
    review(doc, &choose(doc).unwrap(), 1, "B1:B2").unwrap()
}
fn consent(view: &Value) -> Value {
    let file = &view["file"];
    let triple = |t: &Value| json!([t["index"], t["rows"], t["columns"]]);
    let tables = file["tables"]
        .as_array()
        .unwrap()
        .iter()
        .map(triple)
        .collect::<Vec<_>>();
    let rows = view["cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| json!([v["address"], v["kind"], v["value"]]))
        .collect::<Vec<_>>();
    let shown = json!([
        "taomni.public-word-table.review.v1",
        [
            view["generation"],
            view["runId"],
            view["taskId"],
            view["dispatchId"],
            view["agentId"],
            view["subscriptionId"],
            view["context"],
            view["review"],
            view["proposal"],
            view["expiresAtMs"]
        ],
        [file["name"], file["digest"], file["bytes"], tables],
        triple(&view["table"]),
        view["range"],
        rows
    ]);
    json!({"type":"startPublicTable","review":view["review"],"proposal":view["proposal"],
        "projectionDigest":hex::encode(Sha256::digest(shown.to_string().as_bytes())),
        "confirmed":true,"acknowledgePublicTable":true,"acknowledgeRecipient":true})
}
fn claim(doc: &Local, id: &str) -> OrchestrationResponse {
    doc.f.invoke(json!({"action":WORD_TABLE,"operationId":id}))
}
fn rows(doc: &Local) -> Value {
    call(doc, json!({"type":"history"})).unwrap()["items"].clone()
}
fn redacted(value: &Value) {
    let raw = value.to_string();
    for marker in [
        "planning-notes.docx",
        SOURCE,
        "Pilot",
        "Ready",
        "B1:B2",
        "Keep the next page",
        "\"cells\"",
        "\"tables\"",
        "\"projectionDigest\"",
    ] {
        assert!(!raw.contains(marker), "DOCX selection leaked into status");
    }
}
fn expected(id: &str) -> Value {
    json!({"action":WORD_TABLE,"operationId":id,"range":"B1:B2","cells":[
        {"address":"B1","kind":"text","value":"Status"},
        {"address":"B2","kind":"text","value":"Ready"}
    ]})
}
async fn ready(doc: &Local) -> (Value, String) {
    let view = preview(doc);
    let started = call(doc, consent(&view)).unwrap();
    assert_eq!(started["status"], "started");
    assert_eq!(started["purpose"], PURPOSE);
    assert_eq!(started["subscriptionId"], doc.sub);
    assert_eq!(started["proposal"], view["proposal"]);
    assert!(started["expiresAtMs"].as_i64().unwrap() <= view["expiresAtMs"].as_i64().unwrap());
    redacted(&started);
    let id = started["operationId"].as_str().unwrap().to_owned();
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let list = rows(doc);
            redacted(&list);
            assert_eq!(list[0]["operationId"], id);
            if list[0]["state"] == "ready" {
                break;
            }
            assert_eq!(list[0]["state"], "reading");
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();
    (view, id)
}

#[tokio::test]
async fn r1036_docx_public_scope_never_inherits_owner_private_or_workbook_access() {
    let doc = local();
    assert!(single_plan("Codex", &[WORD_TABLE.into()]).unwrap());
    assert!(single_plan("builtin-llm", &[WORD_TABLE.into()]).is_err());
    for other in [
        CELLS,
        CELL_DIFFERENCES,
        "viewer.read_docx_table",
        "viewer.read_docx",
        "session.list",
        "model.request",
        "worktree:write",
        NOTE_READ,
    ] {
        assert!(single_plan("Codex", &[WORD_TABLE.into(), other.into()]).is_err());
    }
    assert_eq!(
        doc.f.owner.subscribe("main").unwrap().settings["publicWordTable"],
        true
    );
    assert_ne!(
        doc.f.owner.subscribe("other").unwrap().settings["publicWordTable"],
        true
    );
    let target: String = doc
        .f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT destinations_json FROM grants WHERE dispatch_id=?1",
            [doc.f.dispatch()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        target,
        json!(["local:workspace", "local:public-word-table"]).to_string()
    );
    assert!(doc.choose().is_err());
    for permission in [CELLS, CELL_DIFFERENCES, NOTE_READ] {
        let mut wrong = Local::new(permission);
        wrong.file = doc.file.clone();
        assert!(choose(&wrong).is_err());
        assert!(call(&wrong, json!({"type":"history"})).is_err());
    }
}
#[tokio::test]
async fn r1036_docx_owner_and_ordinary_cell_commands_cannot_change_the_public_destination() {
    let doc = local();
    let v = preview(&doc);
    assert!(doc.call(consent(&v)).is_err());
    for purpose in [
        json!("differences"),
        json!("wordTable"),
        json!("private"),
        json!(null),
        json!("PublicWordTable"),
        json!({"publicWordTable":{}}),
    ] {
        let mut req = body(&doc, consent(&v));
        req["purpose"] = purpose;
        assert!(doc.run(req, || panic!("wrong purpose")).is_err());
    }
    for key in [
        "file",
        "path",
        "dispatchId",
        "sheet",
        "table",
        "cells",
        "replay",
        "cache",
        "privateOnly",
        "target",
        "share",
    ] {
        let mut bad = consent(&v);
        bad[key] = json!(true);
        assert!(call(&doc, bad).is_err());
    }
    let probe = json!({"type":"check","review":v["review"],"proposal":v["proposal"]});
    assert_eq!(call(&doc, probe).unwrap()["status"], "current");
    let wrong = json!({"type":"start","review":v["review"],"proposal":v["proposal"],
        "projectionDigest":consent(&v)["projectionDigest"],"confirmed":true,"acknowledgePublicWorkbook":true});
    assert!(call(&doc, wrong).is_err());
    assert!(call(&doc, consent(&v)).is_err());
    assert_eq!(rows(&doc), json!([]));
}
#[tokio::test]
async fn r1036_docx_requires_one_existing_table_and_canonical_in_bounds_rectangle() {
    let mut doc = local();
    for (n, range) in [
        (0, "A1"),
        (2, "B1"),
        (1, "c1"),
        (1, "A01"),
        (1, "A1:A1"),
        (1, "B2:A1"),
        (1, "A1:A3"),
        (1, "C2"),
        (1, "A1:B1,C2"),
        (1, "A1:B9"),
        (1, "B1:Z1"),
        (1, "1!A1"),
    ] {
        let picked = choose(&doc).unwrap();
        assert_eq!(
            picked["file"],
            json!({"name":"planning-notes.docx","digest":SOURCE,"bytes":37997,
            "tables":[{"index":1,"rows":2,"columns":2}]})
        );
        assert!(review(&doc, &picked, n, range).is_err(), "{range}");
        assert!(review(&doc, &picked, 1, "A1").is_err());
        doc.context = fresh();
    }
    let v = preview(&doc);
    assert_eq!(v["status"], "tableReview");
    assert_eq!(v["table"], v["file"]["tables"][0]);
    assert_eq!(v["cells"], expected("id")["cells"]);
    assert!(!v.to_string().contains("Pilot"));
    assert!(!v.to_string().contains("Follow-up"));
    assert!(v["expiresAtMs"].as_i64().unwrap() <= now_ms() + 60000);
}
#[tokio::test]
async fn r1036_docx_consent_binds_every_disclosed_cell_recipient_and_table_in_order() {
    let mut doc = local();
    for i in 0..20 {
        let original = preview(&doc);
        let mut v = original.clone();
        match i {
            0 => v["cells"][0]["value"] = json!("Changed"),
            1 => v["cells"][1]["kind"] = json!("blank"),
            2 => v["cells"][0]["address"] = json!("A1"),
            3 => v["cells"].as_array_mut().unwrap().reverse(),
            4 => v["table"]["rows"] = json!(7),
            5 => v["file"]["tables"][0]["columns"] = json!(3),
            6 => v["file"]["tables"]
                .as_array_mut()
                .unwrap()
                .push(json!({"index":2,"rows":1,"columns":1})),
            7 => v["file"]["name"] = json!("other.docx"),
            8 => v["file"]["bytes"] = json!(123),
            9 => v["file"]["digest"] = json!("a".repeat(64)),
            10 => v["expiresAtMs"] = json!(now_ms() + 120000),
            11 => v["taskId"] = json!("other"),
            12 => v["dispatchId"] = json!("elsewhere"),
            13 => v["subscriptionId"] = json!(fresh()),
            14 => v["agentId"] = json!("another"),
            15 => v["context"] = json!(fresh()),
            16 => v["range"] = json!("B2"),
            _ => (),
        }
        let mut cmd = consent(&v);
        if i >= 17 {
            cmd[[
                "confirmed",
                "acknowledgePublicTable",
                "acknowledgeRecipient",
            ][i - 17]] = json!(false);
        }
        assert!(call(&doc, cmd).is_err(), "{i}");
        assert!(call(&doc, consent(&original)).is_err());
        doc.context = fresh();
    }
    assert_eq!(rows(&doc), json!([]));
}
#[tokio::test]
async fn r1036_docx_original_worker_receives_exactly_the_public_text_once_after_status_queries() {
    let doc = local();
    let (view, id) = ready(&doc).await;
    let list = doc
        .f
        .invoke(json!({"action":"session.list"}))
        .result
        .unwrap();
    let status = doc
        .f
        .invoke(json!({"action":"session.get","operationId":id}))
        .result
        .unwrap();
    assert_eq!(list["items"][0], status);
    assert_eq!(status["action"], WORD_TABLE);
    redacted(&list);
    for bad in [
        json!({"action":WORD_TABLE,"operationId":view["proposal"]}),
        json!({"action":WORD_TABLE,"operationId":id,"table":1}),
        json!({"action":WORD_TABLE,"operationId":id,"range":"A1"}),
        json!({"action":WORD_TABLE,"operationId":id,"path":"other.docx"}),
        json!({"action":CELL_DIFFERENCES,"operationId":id}),
        json!({"action":"viewer.read_docx_table","operationId":id}),
        json!({"action":"session.get","operationId":id,"view":"publicWordTable"}),
    ] {
        assert!(!doc.f.invoke(bad).ok);
    }
    assert!(!doc.read(&id).ok);
    assert!(doc.call(json!({"type":"cancel","operationId":id})).is_err());
    assert_eq!(doc.rows(), json!([]));
    assert_eq!(claim(&doc, &id).result.unwrap(), expected(&id));
    assert!(!claim(&doc, &id).ok);
    assert_eq!(rows(&doc)[0]["state"], "consumed");
    assert!(call(&doc, consent(&view)).is_err());
    let db = doc.f.owner.store_guard().unwrap();
    let (policy,result,digest):(String,String,String)=db.conn.query_row(
        "SELECT a.policy,a.result,r.target_digest FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
         WHERE r.operation_id=?1",[&id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(policy, POLICY);
    assert_eq!(result, "consumed");
    assert_eq!(digest.len(), 64);
    assert_ne!(digest, SOURCE);
    assert_ne!(digest, consent(&view)["projectionDigest"].as_str().unwrap());
    redacted(&serde_json::to_value(db.events_since("g", 0, 500).unwrap()).unwrap());
}
fn assert_preserved(doc: &Local, id: &str, expected_state: &str) {
    let store = doc.f.owner.store_guard().unwrap();
    let db = &store.conn;
    for (sql, reason) in [
        (
            "INSERT OR REPLACE INTO worker_session_receipts
            SELECT operation_id,generation,task_id,dispatch_id,epoch,action,target_digest,
                   'reading',started_at,started_at,expires_at
            FROM worker_session_receipts WHERE operation_id=?1",
            "invalid worker session start",
        ),
        (
            "DELETE FROM worker_session_receipts WHERE operation_id=?1",
            "retain worker session",
        ),
    ] {
        let error = db.execute(sql, [id]).unwrap_err();
        assert!(error.to_string().contains(reason), "{error}");
    }
    let count: i64 = db
        .query_row(
            "SELECT count(*) FROM worker_session_receipts r
        JOIN audit_log a USING(operation_id)
        WHERE r.operation_id=?1 AND r.state=?2 AND a.policy=?3 AND a.result=r.state",
            [id, expected_state, POLICY],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn r1361_original_docx_receipt_and_audit_survive_replacement_before_and_after_claim() {
    let doc = local();
    let (_, id) = ready(&doc).await;
    assert_preserved(&doc, &id, "ready");
    assert_eq!(claim(&doc, &id).result.unwrap(), expected(&id));
    assert_preserved(&doc, &id, "consumed");
    assert!(!claim(&doc, &id).ok);
    let history = rows(&doc);
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(history[0]["state"], "consumed");
    redacted(&history);
}

#[path = "word_table_hosted.rs"]
mod hosted;
#[path = "word_table_lifecycle.rs"]
mod lifecycle;
