//! Exercise the production plan, review, independent reader, SQL receipt,
//! current lease and local only-once claim using a public checked-in sample.
//! The system dialog and app runtime are deliberately separate hosted gates.
use super::*;
use crate::orchestration::worker_sessions::tests::test_receipt_corruption::corrupt;
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::PathBuf,
};
const SAMPLE: &[u8] =
    include_bytes!("../../../../qa-ui-auto-tests/fixtures/taoffice/quarterly.xlsx");
const HASH: &str = "a90c23459760adafb951109ce2d94fa9bd21ab758d6e86e39f2bed7ca6bbee5f";
struct Local {
    f: Fixture,
    _documents: TempDir,
    file: PathBuf,
    sub: String,
    context: String,
}
fn fresh() -> String {
    Uuid::new_v4().to_string()
}
fn sample(file: &std::path::Path, data: &[u8]) {
    let mut dst = tempfile::NamedTempFile::new_in(file.parent().unwrap()).unwrap();
    dst.write_all(data).unwrap();
    dst.persist(file).unwrap();
}
fn mutate(part: &str, old: &str, new: &str) -> Vec<u8> {
    let mut source = zip::ZipArchive::new(Cursor::new(SAMPLE)).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut changed = false;
    for index in 0..source.len() {
        let mut entry = source.by_index(index).unwrap();
        let name = entry.name().unwrap().into_owned();
        let mut data = String::new();
        entry.read_to_string(&mut data).unwrap();
        if name == part {
            assert!(data.contains(old));
            data = data.replacen(old, new, 1);
            changed = true;
        }
        output
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        output.write_all(data.as_bytes()).unwrap();
    }
    assert!(changed);
    output.finish().unwrap().into_inner()
}
impl Local {
    fn new(scope: &str) -> Self {
        let f = Fixture::with_plan(entry(), "synthetic-db-value", Some(scope));
        let sub = f.owner.subscribe("main").unwrap().subscription_id;
        let docs = tempfile::tempdir().unwrap();
        let file = docs.path().canonicalize().unwrap().join("quarterly.xlsx");
        sample(&file, SAMPLE);
        Self {
            f,
            _documents: docs,
            file,
            sub,
            context: fresh(),
        }
    }
    fn body(&self, command: Value) -> Value {
        json!({"generation":"g","taskId":self.f.task,"dispatchId":self.f.dispatch(),
        "subscriptionId":self.sub,"context":self.context,"command":command})
    }
    fn run(&self, body: Value, chooser: impl FnOnce() -> Result<Option<PathBuf>>) -> Result<Value> {
        let req: workbook::Request = serde_json::from_value(body).map_err(|_| denied())?;
        req.apply(
            &self.f.owner,
            self.f.owner.vault_epoch(),
            workbook::Renderer::Fixture,
            chooser,
        )
    }
    fn call(&self, cmd: Value) -> Result<Value> {
        self.run(self.body(cmd), || panic!("only Choose may open the picker"))
    }
    fn choose(&self) -> Result<Value> {
        self.run(self.body(json!({"type":"choose"})), || {
            Ok(Some(self.file.clone()))
        })
    }
    fn review(&self, selected: &Value, sheet: u32, range: &str) -> Result<Value> {
        self.call(json!({"type":"review","review":selected["review"],"sheet":sheet,"range":range}))
    }
    fn preview(&self) -> Value {
        self.review(&self.choose().unwrap(), 2, "A1:B2").unwrap()
    }
    fn start(review: &Value) -> Value {
        use sha2::{Digest, Sha256};
        let rows = review["cells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| json!([row["address"], row["kind"], row["value"]]))
            .collect::<Vec<_>>();
        let file = &review["file"];
        let data = json!([
            "public-workbook-review-v1",
            review["generation"],
            review["runId"],
            review["taskId"],
            review["dispatchId"],
            review["agentId"],
            review["context"],
            review["review"],
            review["proposal"],
            file["name"],
            file["digest"],
            file["bytes"],
            review["sheet"]["index"],
            review["sheet"]["name"],
            review["range"],
            rows
        ]);
        json!({"type":"start","review":review["review"],"proposal":review["proposal"],
            "projectionDigest":hex::encode(Sha256::digest(data.to_string().as_bytes())),
            "confirmed":true,"acknowledgePublicWorkbook":true})
    }
    fn rows(&self) -> Value {
        self.call(json!({"type":"history"})).unwrap()["items"].clone()
    }
    fn read(&self, id: &str) -> OrchestrationResponse {
        self.f.invoke(json!({"action":CELLS,"operationId":id}))
    }
    async fn ready(&self) -> (Value, String) {
        let offer = self.preview();
        let started = self.call(Self::start(&offer)).unwrap();
        let id = started["operationId"].as_str().unwrap().to_owned();
        tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                let row = &self.rows()[0];
                assert_eq!(row["operationId"], id);
                if row["state"] == "ready" {
                    break;
                }
                assert_eq!(row["state"], "reading");
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        })
        .await
        .unwrap();
        (offer, id)
    }
}
fn private(value: &Value) {
    let raw = value.to_string();
    for secret in [
        "quarterly",
        HASH,
        "Internal",
        "Inventory",
        "Hidden worksheet",
        "Keyboard",
        "上海",
        "A1:B2",
        "Available",
        "Region",
        "46353",
        "A35",
        "Next page",
    ] {
        assert!(!raw.contains(secret), "unexpected workbook content");
    }
}
#[tokio::test]
async fn r701_public_workbook_requires_exclusive_task_scope_and_original_owner_subscription() {
    let book = Local::new(CELLS);
    let f = &book.f;
    let active = f.owner.subscribe("main").unwrap();
    assert_eq!(active.settings["publicWorkbook"], true);
    assert_ne!(
        f.owner.subscribe("other").unwrap().settings["publicWorkbook"],
        true
    );
    let store = f.owner.store_guard().unwrap();
    let destination: String = store
        .conn
        .query_row(
            "SELECT destinations_json FROM grants WHERE dispatch_id=?1",
            [f.dispatch()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        destination,
        json!(["local:workspace", "local:public-workbook"]).to_string()
    );
    drop(store);
    assert!(single_plan("Codex", &[CELLS.into()]).unwrap());
    for other in [
        NOTE_READ,
        "model.request",
        "viewer.read_docx",
        "fs.list",
        "worktree:write",
        "viewer.read_xlsx",
    ] {
        assert!(single_plan("Codex", &[CELLS.into(), other.into()]).is_err());
    }
    assert!(single_plan("builtin-llm", &[CELLS.into()]).is_err());
    assert!(!restricted_action("viewer.read_xlsx"));
    let unavailable = Local::new(NOTE_READ);
    assert!(unavailable.call(json!({"type":"choose"})).is_err());
    for (k, v) in [
        ("subscriptionId", json!("wrong")),
        ("generation", json!("stale")),
        ("taskId", json!("other")),
        ("dispatchId", json!("other")),
        ("context", json!("invalid")),
    ] {
        let mut req = book.body(json!({"type":"choose"}));
        req[k] = v;
        assert!(book.run(req, || panic!("unbound")).is_err());
    }
    for arg in [
        "path",
        "target",
        "requestId",
        "sheet",
        "range",
        "bytes",
        "profile",
        "privateReview",
        "taskId",
    ] {
        let mut request = book.body(json!({"type":"choose"}));
        request["command"][arg] = json!("forged");
        assert!(serde_json::from_value::<workbook::Request>(request).is_err());
    }
    let chosen = book.choose().unwrap();
    assert_eq!(chosen["file"]["digest"], HASH);
    assert!(chosen.get("cells").is_none());
    assert_eq!(chosen["file"]["sheets"].as_array().unwrap().len(), 2);
    let req = book.body(json!({"type":"review","review":chosen["review"],"sheet":2,"range":"A1"}));
    assert!(f.owner.unsubscribe_window(&book.sub, "main"));
    assert!(book.run(req, || panic!("replaced")).is_err());
    assert!(
        !f.invoke(json!({"action":CELLS,"path":"/tmp/input","range":"A1"}))
            .ok
    );
    let registered = include_str!("../../commands/orchestration.rs");
    for name in [WORKBOOK, NOTES, "orchestration_local_workbook"] {
        assert_eq!(registered.matches(&format!("| \"{name}\"")).count(), 1);
        assert_eq!(registered.matches(&format!("::{name},")).count(), 1);
    }
}

#[tokio::test]
async fn r701_native_selection_cancel_dismiss_and_changed_proposals_do_not_reuse_a_private_decision()
 {
    let mut book = Local::new(CELLS);
    let cancelled = book
        .run(book.body(json!({"type":"choose"})), || Ok(None))
        .unwrap();
    assert_eq!(cancelled["status"], "cancelled");
    assert!(book.call(json!({"type":"choose"})).is_err());
    book.context = fresh();
    let delayed = book.run(book.body(json!({"type":"choose"})), || {
        book.call(json!({"type":"dismiss"})).unwrap();
        Ok(Some(book.file.clone()))
    });
    assert!(delayed.is_err());
    book.context = fresh();
    let proposal = book.preview();
    book.call(json!({"type":"dismiss","review":proposal["review"]}))
        .unwrap();
    assert!(book.call(Local::start(&proposal)).is_err());
    for (key, patch) in [
        ("projectionDigest", json!(HASH)),
        ("confirmed", json!(false)),
        ("acknowledgePublicWorkbook", json!(false)),
        ("proposal", proposal["proposal"].clone()),
        ("review", proposal["review"].clone()),
    ] {
        book.context = fresh();
        let target = book.preview();
        let mut start = Local::start(&target);
        start[key] = patch;
        assert!(book.call(start).is_err());
        book.call(json!({"type":"dismiss","review":target["review"]}))
            .unwrap();
        assert!(book.call(Local::start(&target)).is_err());
    }
    book.context = fresh();
    let proposal = book.preview();
    let mut swapped = proposal.clone();
    swapped["cells"][1]["value"] = json!("different");
    assert!(book.call(Local::start(&swapped)).is_err());
    book.context = fresh();
    let proposal = book.preview();
    let mut forged = Local::start(&proposal);
    forged["range"] = json!("B2");
    assert!(book.call(forged).is_err());
    assert!(
        book.call(
            json!({"type":"check","review":proposal["review"],"proposal":proposal["proposal"]})
        )
        .is_ok()
    );
    assert!(
        book.call(json!({"type":"check","review":proposal["review"],"proposal":fresh()}))
            .is_err()
    );
    assert!(book.call(Local::start(&proposal)).is_err());
    assert_eq!(book.rows(), json!([]));
}

#[tokio::test]
async fn r701_worker_review_withholds_formula_caches_hidden_equal_width_columns_and_unapproved_content()
 {
    let mut book = Local::new(CELLS);
    for (sheet, address) in [
        (1, "A1:C2"),
        (2, "C2"),
        (3, "A1"),
        (1, "A1:A9"),
        (1, "A1:I1"),
        (1, "B4:C5"),
    ] {
        let choice = book.choose().unwrap();
        assert!(book.review(&choice, sheet, address).is_err());
        book.context = fresh();
    }
    let example = "xl/worksheets/sheet2.xml";
    for (part, old, new) in [
        (
            example,
            "<sheetData>",
            "<cols><col min=\"1\" max=\"1\" width=\"10\"/><col min=\"2\" max=\"2\" width=\"10\" hidden=\"1\"/></cols><sheetData>",
        ),
        (
            example,
            "<sheetData>",
            "<cols><col min=\"1\" max=\"1\" width=\"10\"/><col min=\"2\" max=\"2\" width=\"10\"/><col min=\"3\" max=\"3\" width=\"10\" hidden=\"1\"/></cols><sheetData>",
        ),
        ("xl/sharedStrings.xml", "<t>Region</t>", "<t>api</t>"),
        (
            "xl/sharedStrings.xml",
            "<t>上海</t>",
            "<t>person@example.invalid</t>",
        ),
        (
            "xl/sharedStrings.xml",
            "<t>上海</t>",
            "<t>../../document</t>",
        ),
    ] {
        let mut bytes = mutate(part, old, new);
        if new.contains(">api<") {
            bytes = mutate(
                "xl/sharedStrings.xml",
                "<si><t>Region</t></si><si><t>Available</t></si>",
                "<si><t>api</t></si><si><t>key</t></si>",
            );
        }
        sample(&book.file, &bytes);
        let choice = book.choose().unwrap();
        let area = if new.contains("max=\"3\"") {
            "A1:C1"
        } else {
            "A1:B2"
        };
        assert!(book.review(&choice, 2, area).is_err());
        book.context = fresh();
    }
    assert_eq!(book.rows(), json!([]));
}

#[tokio::test]
async fn r701_claims_only_the_approved_addresses_and_cannot_replay_a_lost_reply() {
    let book = Local::new(CELLS);
    let (review, id) = book.ready().await;
    assert_eq!(review["agentId"], "Codex");
    assert_eq!(
        review["runId"],
        book.f.lease.run_id.as_ref().unwrap().as_str()
    );
    assert_eq!(review["cells"][2]["value"], "上海");
    assert!(book.call(Local::start(&review)).is_err());
    private(&book.rows());
    let list = book
        .f
        .invoke(json!({"action":"session.list"}))
        .result
        .unwrap();
    assert_eq!(list["items"][0]["operationId"], id);
    private(&list);
    for action in ["viewer.read_xlsx", "viewer.read_docx", NOTE_READ] {
        let other = book.f.invoke(json!({"action":action,"operationId":id}));
        assert!(!other.ok);
    }
    assert!(
        !book
            .f
            .invoke(json!({"action":CELLS,"operationId":id,"range":"A1:B2"}))
            .ok
    );
    assert!(!book.read(&fresh()).ok);
    let response = book.read(&id).result.unwrap();
    assert_eq!(
        response,
        json!({"action":CELLS,"operationId":id,"range":"A1:B2","cells":review["cells"]})
    );
    assert_eq!(book.rows()[0]["state"], "consumed");
    drop(response);
    assert!(!book.read(&id).ok);
    assert_eq!(
        book.f
            .invoke(json!({"action":"session.list"}))
            .result
            .unwrap(),
        json!({"items":[]})
    );
    let s = book.f.owner.store_guard().unwrap();
    let (policy,state,digest):(String,String,String)=s.conn.query_row(
        "SELECT a.policy,a.result,r.target_digest FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
         WHERE r.operation_id=?1",[&id],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
    assert_eq!(policy, "worker.workbook.cells.v1");
    assert_eq!(state, "consumed");
    assert_eq!(digest.len(), 64);
    assert_ne!(digest, HASH);
    private(&serde_json::to_value(s.events_since("g", 0, 500).unwrap()).unwrap());
}

#[tokio::test]
async fn r701_same_bytes_in_a_replacement_or_an_aba_after_review_do_not_retain_authority() {
    let mut book = Local::new(CELLS);
    let offer = book.preview();
    sample(&book.file, SAMPLE);
    assert!(book.call(Local::start(&offer)).is_err());
    assert_eq!(book.rows(), json!([]));
    book.context = fresh();
    let (approved, id) = book.ready().await;
    fs::write(&book.file, b"changed").unwrap();
    fs::write(&book.file, SAMPLE).unwrap();
    assert!(!book.read(&id).ok);
    assert!(book.call(Local::start(&approved)).is_err());
    assert_ne!(book.rows()[0]["state"], "consumed");
    let mut other = Local::new(CELLS);
    let (_, id) = other.ready().await;
    sample(&other.file, SAMPLE);
    assert!(!other.read(&id).ok);
    other.context = fresh();
    let old = other.rows();
    assert_ne!(old[0]["state"], "consumed");
    let stale = other
        .f
        .invoke(json!({"action":"session.get","operationId":id}));
    assert!(!stale.ok);
}

#[tokio::test]
async fn r701_revoked_grant_same_worker_with_new_lease_or_another_task_never_receives_the_sheet() {
    let book = Local::new(CELLS);
    let (_, id) = book.ready().await;
    let other = Local::new(CELLS);
    assert!(!other.read(&id).ok);
    book.f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE grants SET revoked_at=?1 WHERE dispatch_id=?2",
            params![now_ms(), book.f.dispatch()],
        )
        .unwrap();
    assert!(!book.read(&id).ok);
    let (_, id) = other.ready().await;
    let lease = &other.f.lease;
    other
        .f
        .owner
        .leases
        .issue(
            lease.principal.clone(),
            lease.role,
            "g",
            other.f.owner.instance_id(),
            lease.run_id.clone(),
            lease.dispatch_id.clone(),
            lease.epoch,
            "cli",
            now_ms(),
        )
        .unwrap();
    assert!(!other.read(&id).ok);
    assert_ne!(other.rows()[0]["state"], "consumed");
    let book = Local::new(CELLS);
    let choice = book.choose().unwrap();
    book.f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "DELETE FROM settings WHERE key GLOB 'worker.session.plan.*'",
            [],
        )
        .unwrap();
    assert!(book.review(&choice, 1, "A1").is_err());
}

#[tokio::test]
async fn r701_withdrawal_missing_ambiguous_or_modified_authorization_prevents_claim() {
    for mutation in [
        "DELETE FROM audit_log WHERE operation_id=?1",
        "UPDATE audit_log SET decision='withdrawn' WHERE operation_id=?1",
        "UPDATE audit_log SET actor='desktop:other' WHERE operation_id=?1",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE operation_id=?1",
        "DELETE FROM worker_session_receipts WHERE operation_id=?1",
    ]{
        let book=Local::new(CELLS);
        let (_,id)=book.ready().await;
        let old=book.f.owner.worker_sessions.find(book.f.dispatch()).unwrap().unwrap();
        assert_eq!(corrupt(&book.f.owner.store_guard().unwrap().conn, mutation, [&id]).unwrap(),1);
        assert!(old.ensure_current().is_err());
        assert!(!book.read(&id).ok);
    }
    let book = Local::new(CELLS);
    let (_, id) = book.ready().await;
    assert!(
        book.call(json!({"type":"cancel","operationId":fresh()}))
            .is_err()
    );
    assert_eq!(
        book.call(json!({"type":"cancel","operationId":id}))
            .unwrap()["status"],
        "revoked"
    );
    assert_eq!(book.rows()[0]["state"], "revoked");
    assert!(!book.read(&id).ok);
}

#[tokio::test]
async fn r701_lost_start_ack_is_recoverable_only_as_history_and_backups_cannot_confer_cell_access()
{
    let book = Local::new(CELLS);
    let (approved, id) = book.ready().await;
    let new = book.f.owner.subscribe("main").unwrap();
    let mut req = book.body(json!({"type":"history"}));
    req["subscriptionId"] = json!(new.subscription_id);
    let receipt = book.run(req, || panic!("history")).unwrap();
    assert_eq!(receipt["items"][0]["state"], "ready");
    assert_eq!(receipt["items"][0]["operationId"], id);
    private(&receipt);
    assert!(book.call(Local::start(&approved)).is_err());
    let path = book.f.temp.path().join("backup.db");
    let db = book.f.owner.store_guard().unwrap();
    db.backup_to_path(&path).unwrap();
    let raw = fs::read(&path).unwrap();
    for text in [
        "quarterly.xlsx",
        HASH,
        "Inventory",
        "A1:B2",
        "Available",
        "上海",
        approved["review"].as_str().unwrap(),
        approved["proposal"].as_str().unwrap(),
    ] {
        assert!(!raw.windows(text.len()).any(|w| w == text.as_bytes()));
    }
    let copied = Connection::open(&path).unwrap();
    assert_eq!(
        copied
            .query_row(
                "SELECT COUNT(*) FROM settings WHERE key GLOB 'worker.session.*'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    recover(&db.conn, now_ms()).unwrap();
    for conn in [&db.conn, &copied] {
        assert_eq!(conn.query_row("SELECT r.state,a.result FROM worker_session_receipts r INNER JOIN audit_log a USING(operation_id) WHERE r.operation_id=?1",
        [&id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).unwrap(),("revoked".to_owned(),"revoked".to_owned()));
    }
    drop(db);
    assert!(!book.read(&id).ok);
    assert_eq!(book.rows()[0]["state"], "revoked");
}

#[tokio::test]
async fn r701_live_lock_revokes_both_incomplete_reviews_and_unread_authorized_cells() {
    for started in [false, true] {
        let book = Local::new(CELLS);
        let (review, id) = if started {
            book.ready().await
        } else {
            (book.preview(), fresh())
        };
        let before = book
            .f
            .owner
            .worker_sessions
            .find(book.f.dispatch())
            .unwrap();
        book.f.owner.on_vault_locked(now_ms()).unwrap();
        assert!(book.call(Local::start(&review)).is_err());
        assert!(book.call(json!({"type":"history"})).is_err());
        assert!(!book.read(&id).ok);
        if let Some(op) = before {
            assert!(op.stop.is_cancelled());
            assert!(op.data.lock().unwrap().is_none());
        } else {
            assert!(!started);
        }
    }
}

#[tokio::test]
#[ignore = "Hosted Linux only with a matching CLI and an isolated Unix socket"]
async fn orchestration_native_public_workbook_pairs_the_real_cli_and_refuses_replacement_or_replay()
{
    use crate::orchestration::{cli_test::invoke_cli, listener::Listener};
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let binary = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for replaced in [false, true] {
        let book = Local::new(CELLS);
        let socket = Listener::start(&book.f.owner).unwrap();
        let (review, id) = book.ready().await;
        let run = |args: &[&str]| {
            invoke_cli(
                &binary,
                Some(book.f.temp.path()),
                args,
                Some(&book.f.lease.token),
            )
        };
        let (status, list, _) = run(&["session-list"]);
        assert_eq!(status, 0);
        assert_eq!(list["result"]["items"][0]["operationId"], id);
        private(&list);
        if replaced {
            sample(&book.file, SAMPLE);
        }
        let args = ["workbook-cells", "--operation-id", &id];
        let (status, response, stderr) = run(&args);
        assert!(
            !stderr.contains("上海") && !stderr.contains("Inventory") && !stderr.contains(HASH)
        );
        if replaced {
            assert_ne!(status, 0);
            private(&response);
        } else {
            assert_eq!(status, 0);
            assert_eq!(
                response["result"],
                json!({"operationId":id,"range":"A1:B2","action":CELLS,"cells":review["cells"]})
            );
            assert_eq!(book.rows()[0]["state"], "consumed");
        }
        let (status, replay, _) = run(&args);
        assert_ne!(status, 0);
        private(&replay);
        socket.stop();
        assert!(
            !book
                .f
                .temp
                .path()
                .join("orchestration.discovery.json")
                .exists()
        );
    }
}

#[path = "workbook_compare_tests.rs"]
mod comparisons;

#[path = "word_table_flows.rs"]
mod word_table;

#[path = "archive_member_flows.rs"]
mod archive_members;

#[path = "workbook_sequences.rs"]
mod public_sequences;
