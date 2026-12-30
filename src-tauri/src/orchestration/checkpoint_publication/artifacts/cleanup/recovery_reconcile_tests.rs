//! The public sources and private destinations in these unit fixtures use
//! synthetic bytes and the real in-process SQLite decision boundaries.
use super::*;

pub(in super::super) fn block(f: &Fixture, policy: &str, step: &str) {
    assert!(matches!(
        policy,
        "worktree.staged.private.v1" | "worktree.conflict.private.v1"
    ));
    assert!(matches!(step, "stored" | "flushed" | "reconciled"));
    f.set(&format!(
        "CREATE TRIGGER refuse_receipt BEFORE INSERT ON audit_log
         WHEN NEW.policy='{policy}' AND NEW.decision='{step}'
         BEGIN SELECT RAISE(ABORT,'interrupted private receipt'); END"
    ));
}

pub(in super::super) fn resume(f: &Fixture) {
    f.set("DROP TRIGGER refuse_receipt");
}

pub(in super::super) fn action(original: &Value, decision: Value) -> Value {
    json!({"type":"reconcile","worktreeId":ID,"operationId":original["operationId"],"decision":decision})
}

pub(in super::super) fn probe(original: &Value) -> Value {
    action(original, json!({"type":"inspect"}))
}

pub(in super::super) fn examine(scope: &Value) -> Value {
    action(
        scope,
        json!({"type":"review","review":scope["review"],"position":scope["position"],
        "confirmed":true,"acknowledgeExisting":true}),
    )
}

pub(in super::super) fn confirm(scope: &Value, view: &Value) -> Value {
    let digest = digest(&json!([
        "private-copy-readback.v1",
        [scope["generation"], scope["runId"], scope["subscriptionId"]],
        [
            scope["worktreeId"],
            scope["taskId"],
            scope["dispatchId"],
            scope["operationId"],
            scope["side"],
            scope["format"],
            scope["position"]
        ],
        [
            scope["preservedAtMs"],
            scope["authorizedAtMs"],
            scope["flushedAtMs"],
            scope["expiresAtMs"]
        ],
        [
            view["inspection"],
            view["review"],
            view["onlyStaged"],
            view["bytes"],
            hex::encode(Sha256::digest(view["text"].as_str().unwrap().as_bytes()))
        ]
    ]))
    .unwrap();
    action(
        scope,
        json!({"type":"register","review":view["review"],"position":view["position"],
        "confirmed":true,"acknowledgePublic":true,"acknowledgeReceiptOnly":true,"displayDigest":digest}),
    )
}

pub(in super::super) fn dismiss(current: &Value) -> Value {
    action(
        current,
        json!({"type":"dismiss","review":current["review"]}),
    )
}

pub(in super::super) fn identity(path: &Path) -> (u64, u64, u64, u32, i64, i64, i64, i64) {
    let m = fs::symlink_metadata(path).unwrap();
    (
        m.dev(),
        m.ino(),
        m.len(),
        m.mode(),
        m.ctime(),
        m.ctime_nsec(),
        m.mtime(),
        m.mtime_nsec(),
    )
}

fn interrupted(format: u8, step: &str, disk: Option<&[u8]>) -> (Fixture, Value) {
    let f = source(format, disk);
    let sub = account(&f);
    let draft = preview(&f, &sub);
    block(&f, POLICY, step);
    assert!(send(&f, &sub, save_copy(&draft)).is_err());
    resume(&f);
    assert_eq!(fs::read_to_string(destination(&f, &draft)).unwrap(), TEXT);
    let row = record(&f).unwrap();
    assert!(row["stored"].is_null());
    assert_eq!(row["flushed"].is_object(), step == "stored");
    assert!(send(&f, &sub, save_copy(&draft)).is_err());
    (f, draft)
}

fn unknown(f: &Fixture, sub: &str, draft: &Value) -> Value {
    let answer = inspect_copy(f, sub);
    assert_eq!(answer["status"], "uncertain");
    assert_eq!(answer["operationId"], draft["operationId"]);
    assert!(answer.get("text").is_none());
    assert!(answer.get("review").is_none());
    answer
}

fn metadata(f: &Fixture, sub: &str, draft: &Value) -> Value {
    let prior = unknown(f, sub, draft);
    let scope = send(f, sub, probe(&prior)).unwrap();
    assert_eq!(scope["status"], "receiptScope");
    assert_eq!(scope["operationId"], prior["operationId"]);
    assert_eq!(scope["format"], draft["format"]);
    assert_eq!(scope["position"], draft["position"]);
    assert_eq!(scope["limitBytes"], 8192);
    assert_eq!(scope["quarantined"], true);
    assert_eq!(scope["flushedAtMs"], record(f).unwrap()["flushed"]["at"]);
    assert_ne!(scope["review"], draft["review"]);
    assert!(scope.get("text").is_none());
    scope
}

fn checked(f: &Fixture, sub: &str, draft: &Value) -> (Value, Value) {
    let scope = metadata(f, sub, draft);
    let view = send(f, sub, examine(&scope)).unwrap();
    assert_eq!(view["status"], "receiptPreview");
    assert_eq!(view["operationId"], draft["operationId"]);
    assert_eq!(view["inspection"], scope["review"]);
    assert_eq!(view["text"], TEXT);
    assert_eq!(view["expiresAtMs"], scope["expiresAtMs"]);
    assert_ne!(view["review"], view["inspection"]);
    (scope, view)
}

#[test]
fn r926_current_owner_can_confirm_a_verified_unacknowledged_copy_once_across_restart() {
    for version in [2, 3, 4] {
        for disk in [None, Some(b"working version".as_slice())] {
            let (f, draft) = interrupted(version, "stored", disk);
            let file = destination(&f, &draft);
            let dir = file.parent().unwrap();
            let initial = (identity(&file), identity(dir));
            let archived = f.state();
            let f = reopen(f);
            let sub = account(&f);
            let (scope, view) = checked(&f, &sub, &draft);
            let request = confirm(&scope, &view);
            let saved = send(&f, &sub, request.clone()).unwrap();
            assert_eq!(saved["status"], "registered");
            assert_eq!(saved["operationId"], draft["operationId"]);
            assert_eq!(saved["review"], view["review"]);
            assert_eq!(saved["flushedAtMs"], scope["flushedAtMs"]);
            assert_eq!(saved["filesChanged"], false);
            assert_eq!(saved["quarantined"], true);
            assert_eq!(saved["onlyStaged"], disk.is_none());
            assert!(saved.get("text").is_none());
            assert!(send(&f, &sub, request).is_err());
            assert!(send(&f, &sub, probe(&draft)).is_err());
            assert!(send(&f, &sub, save_copy(&draft)).is_err());
            let final_row = record(&f).unwrap();
            assert_eq!(final_row["stored"]["at"], saved["registeredAtMs"]);
            assert_eq!(
                final_row["stored"]["seal"],
                final_row["flushed"]["file"]["seal"]
            );
            assert_eq!(final_row["stored"]["decision"].as_str().unwrap().len(), 64);
            let audit:String=f.owner.store_guard().unwrap().conn.query_row(
                "SELECT group_concat(decision) FROM (SELECT decision FROM audit_log WHERE policy=?1 ORDER BY id)",
                [POLICY],|row|row.get(0)).unwrap();
            assert_eq!(audit, "authorized,flushed,stored,reconciled");
            let f = reopen(f);
            let owner = account(&f);
            let stored = inspect_copy(&f, &owner);
            assert_eq!(stored["stored"], draft["operationId"]);
            let opened = send(&f, &owner, read_copy(&stored)).unwrap();
            assert_eq!(opened["status"], "opened");
            assert_eq!(opened["text"], TEXT);
            assert_eq!(opened["storedAtMs"], saved["registeredAtMs"]);
            assert_eq!(record(&f).unwrap(), final_row);
            assert_eq!((identity(&file), identity(dir)), initial);
            assert_eq!(fs::read(f.origin.checkout.join(NOTE)).ok().as_deref(), disk);
            assert_eq!(f.state(), archived);
            active(&f);
        }
    }
}

#[test]
fn r926_successful_flush_without_a_committed_original_witness_is_permanently_unproven() {
    let (f, draft) = interrupted(3, "flushed", None);
    let path = destination(&f, &draft);
    let initial = identity(&path);
    let f = reopen(f);
    let sub = account(&f);
    let uncertain = unknown(&f, &sub, &draft);
    let old = record(&f);
    for _ in 0..2 {
        let state = send(&f, &sub, probe(&uncertain)).unwrap();
        assert_eq!(state["status"], "unproven");
        assert_eq!(state["quarantined"], true);
        assert_eq!(state["operationId"], draft["operationId"]);
        assert!(state.get("review").is_none() && state.get("text").is_none());
        assert!(send(&f, &sub, examine(&draft)).is_err());
        assert!(send(&f, &sub, save_copy(&draft)).is_err());
    }
    assert_eq!(record(&f), old);
    assert_eq!(identity(&path), initial);
    assert_eq!(fs::read_to_string(path).unwrap(), TEXT);
    active(&f);
}

#[test]
fn r926_preexisting_same_bytes_at_the_expected_name_never_prove_the_file_was_created() {
    let f = source(4, None);
    let sub = account(&f);
    let draft = preview(&f, &sub);
    let output = destination(&f, &draft);
    let dir = output.parent().unwrap();
    fs::create_dir(dir).unwrap();
    private(dir, 0o700);
    create(&output, TEXT.as_bytes(), 0o600);
    let initial = identity(&output);
    assert!(send(&f, &sub, save_copy(&draft)).is_err());
    let request = unknown(&f, &sub, &draft);
    let result = send(&f, &sub, probe(&request)).unwrap();
    assert_eq!(result["status"], "unproven");
    assert_eq!(identity(&output), initial);
    assert!(record(&f).unwrap().get("flushed").is_none());
    active(&f);
}

#[test]
fn r926_lost_reconciliation_audit_rolls_back_both_rows_and_a_fresh_review_can_retry_only_the_receipt()
 {
    let (f, draft) = interrupted(2, "stored", None);
    let sub = account(&f);
    let before = record(&f);
    let (scope, view) = checked(&f, &sub, &draft);
    let request = confirm(&scope, &view);
    let output = destination(&f, &draft);
    let initial = identity(&output);
    block(&f, POLICY, "reconciled");
    assert!(send(&f, &sub, request.clone()).is_err());
    resume(&f);
    assert!(send(&f, &sub, request).is_err());
    assert_eq!(record(&f), before);
    assert_eq!(
        f.owner
            .store_guard()
            .unwrap()
            .conn
            .query_row(
                "SELECT count(*) FROM audit_log WHERE policy=?1",
                [POLICY],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        2
    );
    let (scope, view) = checked(&f, &sub, &draft);
    drop(send(&f, &sub, confirm(&scope, &view)).unwrap());
    let f = reopen(f);
    let latest = account(&f);
    assert_eq!(inspect_copy(&f, &latest)["stored"], draft["operationId"]);
    assert!(send(&f, &latest, confirm(&scope, &view)).is_err());
    assert_eq!(identity(&output), initial);
    active(&f);
}

#[test]
fn r926_matching_legacy_completed_record_still_opens_without_gaining_reconciliation_authority() {
    #[derive(Serialize)]
    struct Original<'a> {
        operation: &'a Value,
        created: &'a Value,
        source: &'a Value,
        content: &'a Value,
        stored: OriginalStored<'a>,
    }
    #[derive(Serialize)]
    struct OriginalStored<'a> {
        at: &'a Value,
        seal: &'a Value,
    }
    let f = source(2, None);
    let sub = account(&f);
    let draft = preview(&f, &sub);
    send(&f, &sub, save_copy(&draft)).unwrap();
    let row = record(&f).unwrap();
    assert!(row["stored"].get("decision").is_none());
    let old = Original {
        operation: &row["operation"],
        created: &row["created"],
        source: &row["source"],
        content: &row["content"],
        stored: OriginalStored {
            at: &row["stored"]["at"],
            seal: &row["stored"]["seal"],
        },
    };
    let proof = digest(&(POLICY, "stored", &old)).unwrap();
    {
        let db = f.owner.store_guard().unwrap();
        let conn = &db.conn;
        assert_eq!(
            conn.execute(
                "DELETE FROM audit_log WHERE policy=?1 AND decision='flushed'",
                [POLICY]
            )
            .unwrap(),
            1
        );
        assert_eq!(
            conn.execute(
                "UPDATE audit_log SET result=?1 WHERE policy=?2 AND decision='stored'",
                params![proof, POLICY]
            )
            .unwrap(),
            1
        );
        assert_eq!(
            conn.execute(
                "UPDATE settings SET value_json=?1 WHERE key=?2",
                params![json!(old).to_string(), RECEIPT]
            )
            .unwrap(),
            1
        );
    }
    let f = reopen(f);
    let sub = account(&f);
    let scope = inspect_copy(&f, &sub);
    assert_eq!(scope["stored"], draft["operationId"]);
    assert_eq!(send(&f, &sub, read_copy(&scope)).unwrap()["text"], TEXT);
    assert!(send(&f, &sub, probe(&draft)).is_err());
    active(&f);
}

#[path = "recovery_reconcile_edges.rs"]
mod edges;
