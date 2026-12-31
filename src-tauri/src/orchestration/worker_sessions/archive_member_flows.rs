//! The ZIP bytes, chooser and credentials are synthetic. The checked ZIP
//! directory, lease, event scope, receipts and worker are production paths.
use super::*;
use sha2::{Digest, Sha256};
use zip::{
    CompressionMethod::{Deflated, Stored},
    write::SimpleFileOptions,
};

const PURPOSE: &str = "publicArchive";
const POLICY: &str = "worker.archive.members.v1";
const CONTENTS: &[u8] = b"Member body must never be released!";
fn package(records: &[(&str, &[u8])], method: zip::CompressionMethod) -> Vec<u8> {
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for &(path, data) in records {
        out.start_file(
            path,
            SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        out.write_all(data).unwrap();
    }
    out.finish().unwrap().into_inner()
}
fn fixture(hidden: &[u8]) -> Vec<u8> {
    package(
        &[
            ("docs/status.json", b"{}"),
            ("README.md", CONTENTS),
            ("catalog.csv", hidden),
        ],
        Deflated,
    )
}
fn local() -> Local {
    let mut doc = Local::new(ARCHIVE_MEMBERS);
    doc.file = doc.file.with_file_name("plan.zip");
    sample(&doc.file, &fixture(b"unapproved"));
    doc
}
fn body(doc: &Local, cmd: Value) -> Value {
    let mut req = doc.body(cmd);
    req["purpose"] = json!(PURPOSE);
    req
}
fn call(doc: &Local, cmd: Value) -> Result<Value> {
    doc.run(body(doc, cmd), || {
        panic!("only choose opens the system picker")
    })
}
fn choose(doc: &Local) -> Result<Value> {
    doc.run(body(doc, json!({"type":"choose"})), || {
        Ok(Some(doc.file.clone()))
    })
}
fn review(doc: &Local, chosen: &Value, numbers: Value) -> Result<Value> {
    call(
        doc,
        json!({"type":"reviewArchiveMembers","review":chosen["review"],"memberNumbers":numbers}),
    )
}
fn preview(doc: &Local) -> Value {
    let chosen = choose(doc).unwrap();
    let actual = fs::read(&doc.file).unwrap();
    assert_eq!(
        chosen["file"],
        json!({
        "name":"plan.zip","digest":hex::encode(Sha256::digest(&actual)),"bytes":actual.len(),
        "entries":[{"path":"README.md","bytes":CONTENTS.len()},
            {"path":"catalog.csv","bytes":10},{"path":"docs/status.json","bytes":2}]})
    );
    let v = review(doc, &chosen, json!([1, 3])).unwrap();
    assert_eq!(v["status"], "archiveReview");
    assert_eq!(v["file"], chosen["file"]);
    assert_eq!(v["entries"], expected("id")["entries"]);
    assert_eq!(v["memberNumbers"], json!([1, 3]));
    assert!(v["expiresAtMs"].as_i64().unwrap() <= now_ms() + 60_000);
    assert!(!v.to_string().contains("Member body"));
    v
}
fn consent(view: &Value) -> Value {
    let file = &view["file"];
    let rows = |v: &Value| {
        v["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| json!([entry["path"], entry["bytes"]]))
            .collect::<Vec<_>>()
    };
    let shown = json!([
        "taomni.public-archive.review.v1",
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
        [file["name"], file["digest"], file["bytes"], rows(file)],
        view["memberNumbers"],
        rows(view)
    ]);
    json!({"type":"startArchiveMembers","review":view["review"],"proposal":view["proposal"],
        "projectionDigest":hex::encode(Sha256::digest(shown.to_string().as_bytes())),
        "confirmed":true,"acknowledgePublicNames":true,"acknowledgeRecipient":true})
}
fn claim(doc: &Local, id: &str) -> OrchestrationResponse {
    doc.f
        .invoke(json!({"action":ARCHIVE_MEMBERS,"operationId":id}))
}
fn rows(doc: &Local) -> Value {
    call(doc, json!({"type":"history"})).unwrap()["items"].clone()
}
fn redacted(value: &Value) {
    let text = value.to_string();
    for marker in [
        "plan.zip",
        "docs/status.json",
        "README.md",
        "catalog.csv",
        "Member body",
        "unapproved",
        "\"entries\"",
        "\"memberNumbers\"",
        "\"projectionDigest\"",
    ] {
        assert!(
            !text.contains(marker),
            "archive metadata leaked into status"
        )
    }
}
fn expected(id: &str) -> Value {
    json!({"operationId":id,"action":ARCHIVE_MEMBERS,"entries":[
        {"path":"README.md","bytes":CONTENTS.len()},{"path":"docs/status.json","bytes":2}]})
}
async fn ready(doc: &Local) -> (Value, String) {
    let view = preview(doc);
    let started = call(doc, consent(&view)).unwrap();
    assert_eq!(started["status"], "started");
    assert_eq!(started["purpose"], PURPOSE);
    assert_eq!(started["proposal"], view["proposal"]);
    assert_eq!(started["subscriptionId"], doc.sub);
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
fn audit(doc: &Local, id: &str, state: &str) {
    let db = doc.f.owner.store_guard().unwrap();
    let count: i64 = db
        .conn
        .query_row(
            "SELECT COUNT(*) FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
       WHERE r.operation_id=?1 AND r.state=?2 AND a.result=?2 AND a.policy=?3 AND r.action=?4",
            [id, state, POLICY, ARCHIVE_MEMBERS],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
    redacted(&serde_json::to_value(db.events_since("g", 0, 500).unwrap()).unwrap());
}

#[tokio::test]
async fn r1166_archive_exact_standalone_plan_never_grants_worktree_archive_or_office_access() {
    let doc = local();
    assert!(single_plan("Codex", &[ARCHIVE_MEMBERS.into()]).unwrap());
    assert!(single_plan("builtin-llm", &[ARCHIVE_MEMBERS.into()]).is_err());
    for action in [
        CELLS,
        CELL_DIFFERENCES,
        WORD_TABLE,
        "archive.list",
        "archive.extract",
        "model.request",
        "worktree:write",
    ] {
        assert!(single_plan("Codex", &[ARCHIVE_MEMBERS.into(), action.into()]).is_err());
    }
    assert_eq!(
        doc.f.owner.subscribe("main").unwrap().settings["publicArchive"],
        true
    );
    assert_ne!(
        doc.f.owner.subscribe("other").unwrap().settings["publicArchive"],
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
        json!(["local:workspace", "local:public-archive"]).to_string()
    );
    assert!(doc.choose().is_err());
    for source in [CELLS, CELL_DIFFERENCES, WORD_TABLE, NOTE_READ] {
        let mut other = Local::new(source);
        other.file = doc.file.clone();
        assert!(choose(&other).is_err());
        assert!(call(&other, json!({"type":"history"})).is_err());
    }
}

#[tokio::test]
async fn r1166_archive_ipc_rejects_supplied_paths_cross_subscription_and_borrowed_approval() {
    let doc = local();
    for key in [
        "archivePath",
        "path",
        "memberNumbers",
        "destination",
        "extract",
        "source",
        "file",
        "entries",
    ] {
        let mut cmd = json!({"type":"choose"});
        cmd[key] = json!(true);
        assert!(call(&doc, cmd).is_err());
    }
    let v = preview(&doc);
    for purpose in [
        json!("differences"),
        json!("publicWordTable"),
        json!("Archive"),
        json!(null),
    ] {
        let mut cmd = body(&doc, consent(&v));
        cmd["purpose"] = purpose;
        assert!(doc.run(cmd, || panic!("unrequested picker")).is_err());
    }
    for (key, value) in [
        (
            "subscriptionId",
            json!(doc.f.owner.subscribe("other").unwrap().subscription_id),
        ),
        (
            "subscriptionId",
            json!(doc.f.owner.subscribe("main").unwrap().subscription_id),
        ),
        ("context", json!(fresh())),
        ("generation", json!("other")),
        ("taskId", json!("other")),
        ("dispatchId", json!("other")),
    ] {
        let mut cmd = body(&doc, consent(&v));
        cmd[key] = value;
        assert!(doc.run(cmd, || panic!("unrequested picker")).is_err());
    }
    assert_eq!(
        call(
            &doc,
            json!({"type":"check","review":v["review"],"proposal":v["proposal"]})
        )
        .unwrap()["status"],
        "current"
    );
    let other = json!({"type":"startPublicTable","review":v["review"],"proposal":v["proposal"],
        "projectionDigest":consent(&v)["projectionDigest"],"confirmed":true,"acknowledgePublicTable":true,"acknowledgeRecipient":true});
    assert!(call(&doc, other).is_err());
    assert!(call(&doc, consent(&v)).is_err());
    assert_eq!(rows(&doc), json!([]));
}

#[tokio::test]
async fn r1166_archive_selection_requires_ordered_unique_in_bounds_indices_and_limited_projection()
{
    let mut doc = local();
    let keys = (1..=64)
        .map(|i| format!("entry{i:02}.txt"))
        .collect::<Vec<_>>();
    let data = keys
        .iter()
        .map(|k| (k.as_str(), b"f".as_slice()))
        .collect::<Vec<_>>();
    sample(&doc.file, &package(&data, Stored));
    for numbers in [
        json!([]),
        json!([0]),
        json!([65]),
        json!([1, 1]),
        json!([2, 1]),
        json!((1..=17).collect::<Vec<_>>()),
    ] {
        let picked = choose(&doc).unwrap();
        assert!(review(&doc, &picked, numbers).is_err());
        assert!(review(&doc, &picked, json!([1])).is_err());
        doc.context = fresh();
    }
    let selected = review(
        &doc,
        &choose(&doc).unwrap(),
        json!((49..=64).collect::<Vec<_>>()),
    )
    .unwrap();
    assert_eq!(selected["entries"].as_array().unwrap().len(), 16);
    assert_eq!(selected["entries"][15]["path"], "entry64.txt");
    assert!(rows(&doc).as_array().unwrap().is_empty());
}

#[tokio::test]
async fn r1166_archive_confirmation_seals_all_members_and_original_recipient_and_expiry() {
    let mut doc = local();
    for i in 0..20 {
        let original = preview(&doc);
        let mut v = original.clone();
        match i {
            0 => v["file"]["name"] = json!("other.zip"),
            1 => v["file"]["bytes"] = json!(100),
            2 => v["file"]["digest"] = json!("b".repeat(64)),
            3 => v["file"]["entries"][1]["path"] = json!("other.csv"),
            4 => v["file"]["entries"][2]["bytes"] = json!(12),
            5 => v["file"]["entries"].as_array_mut().unwrap().reverse(),
            6 => v["memberNumbers"] = json!([1, 2]),
            7 => v["entries"][1]["path"] = json!("catalog.csv"),
            8 => v["entries"][0]["bytes"] = json!(19),
            9 => v["entries"].as_array_mut().unwrap().reverse(),
            10 => v["expiresAtMs"] = json!(now_ms() + 100_000),
            11 => v["context"] = json!(fresh()),
            12 => v["subscriptionId"] = json!(fresh()),
            13 => v["agentId"] = json!("other"),
            14 => v["taskId"] = json!("other"),
            15 => v["dispatchId"] = json!("other"),
            16 => v["runId"] = json!("other"),
            _ => (),
        }
        let mut request = consent(&v);
        if i >= 17 {
            request[[
                "confirmed",
                "acknowledgePublicNames",
                "acknowledgeRecipient",
            ][i - 17]] = json!(false);
        }
        assert!(call(&doc, request).is_err(), "{i}");
        assert!(call(&doc, consent(&original)).is_err());
        doc.context = fresh();
    }
    assert_eq!(rows(&doc), json!([]));
}

#[tokio::test]
async fn r1166_archive_original_worker_receives_only_selected_logical_names_and_sizes_once() {
    let doc = local();
    let (view, id) = ready(&doc).await;
    audit(&doc, &id, "ready");
    let list = doc
        .f
        .invoke(json!({"action":"session.list"}))
        .result
        .unwrap();
    let row = doc
        .f
        .invoke(json!({"action":"session.get","operationId":id}))
        .result
        .unwrap();
    assert_eq!(row, list["items"][0]);
    assert_eq!(row["action"], ARCHIVE_MEMBERS);
    redacted(&list);
    for cmd in [
        json!({"action":"archive.list","operationId":id}),
        json!({"action":"archive.extract","operationId":id}),
        json!({"action":WORD_TABLE,"operationId":id}),
        json!({"action":ARCHIVE_MEMBERS,"operationId":id,"memberNumbers":[2]}),
        json!({"action":ARCHIVE_MEMBERS,"operationId":id,"path":"plan.zip"}),
        json!({"action":ARCHIVE_MEMBERS,"operationId":view["proposal"]}),
        json!({"action":"session.get","operationId":id,"view":"archive"}),
    ] {
        assert!(!doc.f.invoke(cmd).ok);
    }
    assert!(doc.call(json!({"type":"cancel","operationId":id})).is_err());
    assert_eq!(doc.rows(), json!([]));
    assert_eq!(claim(&doc, &id).result.unwrap(), expected(&id));
    audit(&doc, &id, "consumed");
    assert!(!claim(&doc, &id).ok);
    assert!(call(&doc, consent(&view)).is_err());
    assert_eq!(rows(&doc)[0]["state"], "consumed");
    assert!(!doc.file.with_file_name("README.md").exists());
    let digest: String = doc
        .f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT target_digest FROM worker_session_receipts WHERE operation_id=?1",
            [&id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(digest.len(), 64);
    assert_ne!(view["file"]["digest"], digest);
    assert_ne!(consent(&view)["projectionDigest"], digest);
}

#[path = "archive_member_hosted.rs"]
mod hosted;
#[path = "archive_member_lifecycle.rs"]
mod lifecycle;
#[path = "archive_member_package.rs"]
mod physical;
