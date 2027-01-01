//! The source reader, decision, charge, rotated lease and guarded send are
//! real. The desktop picker and process transport run only in hosted tests.
use super::*;

const OTHER: &str = "Different public selection";
const SECOND: &str = "next.txt";

fn gate(r: &Ready, v: &Value, history: &[Value], body: Complete<'_>) -> Result<Permit> {
    let request: Request = serde_json::from_value(r.request(json!({
        "type":"pickTurnWorkspace","review":v["review"],"known":history
    })))
    .unwrap();
    r.source().turn_permit(
        &*r.f.owner.store_guard()?,
        &r.f.owner,
        "main",
        &request,
        body,
    )
}

fn select(r: &Ready, path: &Path, v: &Value, body: Complete<'_>) -> Result<Value> {
    let scope = gate(r, v, &previous(v), body)?;
    let next = path.with_file_name(SECOND);
    fs::write(&next, OTHER).unwrap();
    let draft = scope.capture_workspace(&r.f.owner, &[path.to_owned(), next])?;
    draft.publish(&r.f.owner, &scope, &r.revision)
}

fn approve(v: &Value, draft: &Value) -> Value {
    let entries = draft["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            json!({
                "ordinal":p["ordinal"],"digest":p["digest"],"bytes":p["bytes"],"confirmed":true
            })
        })
        .collect::<Vec<_>>();
    let mut cmd = command(v, &draft["added"], None);
    cmd["type"] = json!("followTurnWorkspace");
    cmd["approval"] = json!({"kind":"workspace","confirmed":true,
        "added":draft["added"],"known":previous(v),"entries":entries});
    cmd
}

fn check_queued(r: &Ready, receipt: &Value, draft: &Value) {
    assert_eq!(receipt["original"]["kind"], "snapshot");
    let s = r.f.owner.store_guard().unwrap();
    let public: String = s
        .conn
        .query_row(
            "SELECT group_concat(data) FROM (
        SELECT result AS data FROM audit_log UNION ALL SELECT projection_json FROM events
        UNION ALL SELECT value_json FROM settings)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    for word in [
        FILE,
        SECOND,
        "A new public note",
        OTHER,
        PROMPT,
        draft["entries"][0]["digest"].as_str().unwrap(),
        draft["entries"][1]["digest"].as_str().unwrap(),
    ] {
        assert!(!public.contains(word));
        assert!(!receipt.to_string().contains(word));
    }
    assert!(!public.contains(draft["added"]["release"].as_str().unwrap()));
}

#[tokio::test]
async fn r801_only_numbered_excerpts_reach_the_original_workspace_after_all_approvals_and_lease_rotation()
 {
    for mode in [WIN_SNAPSHOT, MAC_SNAPSHOT, "linux-bwrap-workspace-v1"] {
        let (mut r, path) = pinned(mode, 2);
        let v = r.preview().unwrap();
        let draft = select(&r, &path, &v, answer()).unwrap();
        assert_eq!(draft["status"], "turnWorkspaceReady");
        assert_eq!(draft["added"]["files"], 2);
        assert_eq!(draft["added"]["bytes"], BODY.len() + OTHER.len());
        assert_eq!(draft["entries"][0]["text"], BODY);
        assert_eq!(draft["entries"][1]["relative"], SECOND);
        assert_eq!(draft["entries"][1]["ordinal"], 2);
        assert!(draft.get("text").is_none() && draft.get("digest").is_none());
        let cmd = approve(&v, &draft);
        assert!(queue(&r, "detached", cmd.clone(), answer()).is_err());
        let (reply, pending) = queue(&r, "main", cmd.clone(), answer()).unwrap();
        check_queued(&r, &reply, &draft);
        assert_eq!(reply["added"], draft["added"]);
        assert!(queue(&r, "main", cmd, answer()).is_err());
        let mut sent = take(&mut r, pending, "private-nonce");
        renew(&r);
        let delivery = sent.file.take().unwrap();
        let received = delivery.receipt.clone();
        {
            let s = r.f.owner.store_guard().unwrap();
            let (input, check) = delivery
                .release(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process)
                .unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&input).unwrap(),
                json!({"untrustedPublicWorkspace":[
                    {"ordinal":1,"text":BODY},{"ordinal":2,"text":OTHER}
                ]})
            );
            assert!(check.check(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process));
        }
        record(&mut r, 4);
        assert!(review(&r, turn(&sent.history)).is_err());
        received.flushed();
        fs::remove_file(path.with_file_name(SECOND)).unwrap();
        fs::remove_file(&path).unwrap();
        let later = review(&r, turn(&sent.history)).unwrap();
        assert_eq!(later["conversation"]["added"], draft["added"]);
        let mut reuse = command(&later, &draft["added"], None);
        assert!(queue(&r, "main", reuse.clone(), turn(&sent.history)).is_err());
        reuse["type"] = json!("followTurnWorkspace");
        let (reply, pending) = queue(&r, "main", reuse, turn(&sent.history)).unwrap();
        let third = take(&mut r, pending, "second-nonce");
        assert!(third.file.is_none());
        assert!(third.history.delivery_context(&r.process, 3, None));
        assert_eq!(reply["added"], draft["added"]);
    }
}

#[tokio::test]
async fn r801_each_entry_needs_its_own_ordered_confirmation_and_no_ordinary_action_can_authorize_the_set()
 {
    let (r, path) = pinned(MAC_SNAPSHOT, 3);
    let v = r.preview().unwrap();
    let draft = select(&r, &path, &v, answer()).unwrap();
    let cmd = approve(&v, &draft);
    for i in 0..10 {
        let mut bad = cmd.clone();
        let e = &mut bad["approval"]["entries"];
        let malformed = matches!(i, 0..=3 | 9);
        match i {
            0 => e[0]["confirmed"] = json!(false),
            1 => e[1]["ordinal"] = json!(1),
            2 => e[1]["relative"] = json!(SECOND),
            3 => {
                e.as_array_mut().unwrap().pop();
            }
            4 => e[1]["bytes"] = json!(1),
            5 => e[0]["digest"] = e[1]["digest"].clone(),
            6 => bad["type"] = json!("followTurnFile"),
            7 => bad["approval"]["added"]["files"] = json!(3),
            8 => bad["approval"]["confirmed"] = json!(false),
            _ => bad["approval"]["added"]["files"] = Value::Null,
        }
        if malformed {
            assert!(
                serde_json::from_value::<Request>(r.request(bad)).is_err(),
                "{i}"
            );
        } else {
            assert!(queue(&r, "main", bad, answer()).is_err(), "{i}");
        }
    }
    let mut legacy = command(&v, &draft["added"], Some(&draft["entries"][0]["digest"]));
    assert!(queue(&r, "main", legacy.clone(), answer()).is_err());
    legacy["approval"]["added"]
        .as_object_mut()
        .unwrap()
        .remove("files");
    assert!(queue(&r, "main", legacy, answer()).is_err());
    assert_eq!(counts(&r), (0, 0));
    assert!(queue(&r, "main", cmd, answer()).is_ok());
}

#[tokio::test]
async fn r801_opening_a_set_requires_a_workspace_transport_and_the_complete_previous_history() {
    for (mode, count) in [(WIN, 0), (MAC, 1)] {
        let (r, _) = pinned(mode, count);
        let v = r.preview().unwrap();
        assert!(gate(&r, &v, &[], answer()).is_err());
        assert_eq!(counts(&r), (0, 0));
    }
    let (mut r, path, sent, v) = first_file(WIN_SNAPSHOT, 2);
    fs::write(&path, "A new version").unwrap();
    assert!(gate(&r, &v, &[], turn(&sent.history)).is_err());
    let draft = select(&r, &path, &v, turn(&sent.history)).unwrap();
    let mut bad = approve(&v, &draft);
    bad["approval"]["known"] = json!([]);
    assert!(queue(&r, "main", bad, turn(&sent.history)).is_err());
    let (ack, pending) = queue(&r, "main", approve(&v, &draft), turn(&sent.history)).unwrap();
    assert_eq!(
        ack["documents"],
        json!([v["conversation"]["added"], draft["added"]])
    );
    let mut third = take(&mut r, pending, "second-nonce");
    renew(&r);
    let file = third.file.take().unwrap();
    let s = r.f.owner.store_guard().unwrap();
    let (body, _) = file
        .release(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process)
        .unwrap();
    assert!(body.contains("A new version") && body.contains(OTHER));
    assert!(!body.contains("A new public note"));
}

#[tokio::test]
async fn r801_each_writer_poll_rechecks_every_original_file_and_vault_even_after_approval() {
    for phase in 0..6 {
        let (mut r, path) = pinned(MAC_SNAPSHOT, 3);
        let v = r.preview().unwrap();
        let draft = select(&r, &path, &v, answer()).unwrap();
        let second = path.with_file_name(SECOND);
        if phase == 0 {
            fs::write(&second, "edited").unwrap();
            assert!(queue(&r, "main", approve(&v, &draft), answer()).is_err());
            fs::write(&second, OTHER).unwrap();
            assert!(queue(&r, "main", approve(&v, &draft), answer()).is_err());
            continue;
        }
        let pending = queue(&r, "main", approve(&v, &draft), answer()).unwrap().1;
        let mut sent = take(&mut r, pending, "private-nonce");
        renew(&r);
        let file = sent.file.take().unwrap();
        let witness = file.receipt.clone();
        let (_, frame) = file
            .release(
                &r.f.owner,
                &*r.f.owner.store_guard().unwrap(),
                &r.f.claim,
                &r.f.pin,
                &r.process,
            )
            .unwrap();
        let check = || {
            frame.check(
                &r.f.owner,
                &*r.f.owner.store_guard().unwrap(),
                &r.f.claim,
                &r.f.pin,
                &r.process,
            )
        };
        assert!(check());
        match phase {
            1 => fs::write(&path, "different").unwrap(),
            2 => {
                fs::rename(&second, path.with_file_name("kept.md")).unwrap();
                fs::write(&second, OTHER).unwrap();
            }
            3 => renew(&r),
            4 => r.process.store(true, Ordering::Release),
            _ => {
                r.f.owner.on_vault_locked(now_ms()).unwrap();
            }
        }
        assert!(!check(), "{phase}");
        assert!(!witness.current(&r.process, 2));
    }
}

#[tokio::test]
async fn r801_no_paths_duplicates_private_files_or_overlarge_batches_may_be_reviewed() {
    let (r, path) = pinned(WIN_SNAPSHOT, 3);
    let v = r.preview().unwrap();
    let scope = gate(&r, &v, &[], answer()).unwrap();
    let owner = &r.f.owner;
    let mut paths = vec![path.clone()];
    assert!(scope.capture_workspace(owner, &paths).is_err());
    assert!(
        scope
            .capture_workspace(owner, &[path.clone(), path.clone()])
            .is_err()
    );
    for i in 1..8 {
        let next = path.with_file_name(format!("entry-{i}.txt"));
        fs::write(&next, "a".repeat(2048)).unwrap();
        paths.push(next);
    }
    fs::write(&path, "a".repeat(2048)).unwrap();
    let selected = scope.capture_workspace(owner, &paths).unwrap();
    let draft = selected.publish(owner, &scope, &r.revision).unwrap();
    assert_eq!(draft["added"]["files"], 8);
    assert_eq!(draft["added"]["bytes"], 16384);
    fs::write(&path, "a".repeat(2049)).unwrap();
    assert!(scope.capture_workspace(owner, &paths).is_err());
    fs::write(&path, "a").unwrap();
    let ninth = path.with_file_name("last.md");
    fs::write(&ninth, "a").unwrap();
    paths.push(ninth);
    assert!(scope.capture_workspace(owner, &paths).is_err());
    for text in [
        "password=do-not-share".to_owned(),
        "\\\\".repeat(2048),
        "x".repeat(4097),
    ] {
        fs::write(&path, &text).unwrap();
        let mut files = paths[..2].to_vec();
        if text.starts_with('\\') {
            for file in &paths[1..4] {
                fs::write(file, &text).unwrap();
            }
            files = paths[..4].to_vec();
        }
        assert!(scope.capture_workspace(owner, &files).is_err());
    }
    let outside = path.parent().unwrap().parent().unwrap().join("other.txt");
    fs::write(&outside, "unselected").unwrap();
    assert!(
        scope
            .capture_workspace(owner, &[paths[1].clone(), outside])
            .is_err()
    );
}

#[path = "acp_output_source_tests.rs"]
mod sources;

#[path = "acp_output_jsonl_tests.rs"]
mod jsonl;
#[path = "acp_output_ndjson_tests.rs"]
mod ndjson;
#[path = "acp_output_tsv_tests.rs"]
mod tsv;

#[path = "acp_output_record_tests.rs"]
mod records;

#[path = "acp_output_column_tests.rs"]
mod columns;

#[path = "acp_output_object_tests.rs"]
mod objects;

#[path = "acp_output_quoted_table_tests.rs"]
mod quoted_tables;

#[path = "acp_output_table_tests.rs"]
mod tables;
