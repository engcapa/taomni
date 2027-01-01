//! A JSON Lines approval never covers a separate NDJSON selection.
use super::*;
use jsonl::approve_jsonl;

const ROWS: &str = "{\"x\":1.0400,\"valid\":true}\r\n{\"valid\":false,\"x\":0}\r\n";
const TOTAL: &str = "{\"count\":2,\"ratio\":0.50}\n";

fn permission(r: &Ready, v: &Value, body: Complete<'_>) -> Result<Permit> {
    let req = serde_json::from_value(r.request(json!({
        "type":"pickTurnNdjson","review":v["review"],"known":previous(v)
    })))
    .unwrap();
    r.source()
        .turn_permit(&*r.f.owner.store_guard()?, &r.f.owner, "main", &req, body)
}

fn select_pair(r: &Ready, path: &Path, v: &Value) -> Value {
    let paths = [
        path.with_file_name("series.ndjson"),
        path.with_file_name("total.ndjson"),
    ];
    fs::write(&paths[0], ROWS).unwrap();
    fs::write(&paths[1], TOTAL).unwrap();
    let scope = permission(r, v, answer()).unwrap();
    let draft = scope.capture_ndjson(&r.f.owner, &paths).unwrap();
    draft.publish(&r.f.owner, &scope, &r.revision).unwrap()
}

fn approve_ndjson(cmd: Value) -> Value {
    let mut cmd = approve_jsonl(cmd);
    cmd["type"] = json!("followTurnNdjson");
    cmd["reviewedJsonl"] = json!(false);
    cmd["reviewedNdjson"] = json!(true);
    cmd
}

#[tokio::test]
async fn r1972_ndjson_denies_unterminated_mixed_and_relabelled_groups_and_inexact_consent() {
    for mode in [WIN, MAC, "linux-bwrap-text-v1"] {
        let (r, _) = pinned(mode, 1);
        assert!(permission(&r, &r.preview().unwrap(), answer()).is_err());
    }
    let (r, path) = pinned(MAC_SNAPSHOT, 2);
    let v = r.preview().unwrap();
    let scope = permission(&r, &v, answer()).unwrap();
    let owner = &r.f.owner;
    let first = path.with_file_name("series.ndjson");
    fs::write(&first, ROWS).unwrap();
    for (name, text) in [
        ("total.jsonl", TOTAL),
        ("total.NDJSON", TOTAL),
        ("total.ndjson", TOTAL.trim_end()),
    ] {
        let other = path.with_file_name(name);
        fs::write(&other, text).unwrap();
        assert!(
            scope
                .capture_ndjson(owner, &[first.clone(), other])
                .is_err()
        );
    }
    let draft = select_pair(&r, &path, &v);
    let action = approve_ndjson(approve(&v, &draft));
    assert!(queue(&r, "main", approve_jsonl(approve(&v, &draft)), answer()).is_err());
    for field in [
        "reviewedSources",
        "reviewedTables",
        "reviewedRecords",
        "reviewedTsv",
        "reviewedJsonl",
        "reviewedNdjson",
    ] {
        let mut wrong = action.clone();
        wrong[field] = json!(!action[field].as_bool().unwrap());
        assert!(queue(&r, "main", wrong.clone(), answer()).is_err());
        wrong.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<Request>(r.request(wrong)).is_err());
    }
    for key in ["jsonl", "tsv", "records", "tables", "sources"] {
        let mut wrong = action.clone();
        wrong["approval"]["added"][key] = json!(true);
        assert!(queue(&r, "main", wrong, answer()).is_err());
    }
    for value in [json!(false), Value::Null, json!("true")] {
        let mut wrong = action.clone();
        wrong["approval"]["added"]["ndjson"] = value;
        assert!(serde_json::from_value::<Request>(r.request(wrong)).is_err());
    }
    let mut wrong = action.clone();
    wrong["approval"]["added"]
        .as_object_mut()
        .unwrap()
        .remove("ndjson");
    wrong["approval"]["added"]["jsonl"] = json!(true);
    assert!(
        queue(
            &r,
            "main",
            approve_jsonl(approve(
                &v,
                &json!({
                    "added":wrong["approval"]["added"], "entries":draft["entries"]
                })
            )),
            answer()
        )
        .is_err()
    );
    assert!(queue(&r, "detached", action, answer()).is_err());
    assert_eq!(counts(&r), (0, 0));
}

#[tokio::test]
async fn r1973_ndjson_reuses_only_the_approved_history_and_preserves_exact_line_endings() {
    for mode in [WIN_SNAPSHOT, MAC_SNAPSHOT, "linux-bwrap-workspace-v1"] {
        let (mut r, path) = pinned(mode, 2);
        let v = r.preview().unwrap();
        let draft = select_pair(&r, &path, &v);
        assert_eq!(draft["status"], "turnNdjsonReady");
        assert_eq!(draft["added"]["ndjson"], true);
        assert_eq!(draft["entries"][0]["text"], ROWS);
        assert_eq!(draft["entries"][1]["text"], TOTAL);
        let (reply, pending) =
            queue(&r, "main", approve_ndjson(approve(&v, &draft)), answer()).unwrap();
        check_queued(&r, &reply, &draft);
        for word in ["series.ndjson", "total.ndjson", "1.0400", "0.50"] {
            assert!(!reply.to_string().contains(word));
        }
        let mut sent = take(&mut r, pending, "private-nonce");
        renew(&r);
        let delivery = sent.file.take().unwrap();
        let ticket = delivery.receipt.clone();
        {
            let store = r.f.owner.store_guard().unwrap();
            let (text, guard) = delivery
                .release(&r.f.owner, &store, &r.f.claim, &r.f.pin, &r.process)
                .unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&text).unwrap(),
                json!({"untrustedPublicWorkspace":[
                    {"ordinal":1,"text":ROWS},{"ordinal":2,"text":TOTAL}
                ]})
            );
            assert!(guard.check(&r.f.owner, &store, &r.f.claim, &r.f.pin, &r.process));
        }
        record(&mut r, 4);
        ticket.flushed();
        fs::remove_file(path.with_file_name("total.ndjson")).unwrap();
        let latest = review(&r, turn(&sent.history)).unwrap();
        assert_eq!(latest["conversation"]["added"], draft["added"]);
        let reuse = command(&latest, &draft["added"], None);
        assert!(
            queue(
                &r,
                "main",
                approve_jsonl(reuse.clone()),
                turn(&sent.history)
            )
            .is_err()
        );
        let (_, pending) = queue(&r, "main", approve_ndjson(reuse), turn(&sent.history)).unwrap();
        assert!(take(&mut r, pending, "second-nonce").file.is_none());
    }
}

#[tokio::test]
async fn r1973_ndjson_rechecks_the_final_separator_before_a_frame_can_be_sent() {
    let (mut r, path) = pinned("linux-bwrap-workspace-v1", 2);
    let v = r.preview().unwrap();
    let draft = select_pair(&r, &path, &v);
    let (_, pending) = queue(&r, "main", approve_ndjson(approve(&v, &draft)), answer()).unwrap();
    let mut sent = take(&mut r, pending, "private-nonce");
    renew(&r);
    let delivery = sent.file.take().unwrap();
    let s = r.f.owner.store_guard().unwrap();
    let (_, guard) = delivery
        .release(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process)
        .unwrap();
    fs::write(path.with_file_name("total.ndjson"), TOTAL.trim_end()).unwrap();
    assert!(!guard.check(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process));
}
