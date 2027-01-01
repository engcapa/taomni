//! A single public measurement per .json file. A JSON array is a separate
//! disclosure even though both native pickers filter on the same extension.
use super::*;
use std::path::PathBuf;

const FIRST: &str = "{\r\n  \"ratio\": -0.4000,\r\n  \"ok\": true\r\n}\r\n";
const SECOND_OBJECT: &str = "{\n\t\"count\": 12, \"valid\": false\n}";
const ARRAY: &str = "[{\"x\":2.00,\"y\":3}]\n";

fn permit(r: &Ready, v: &Value, body: Complete<'_>, kind: &str) -> Result<Permit> {
    let request = serde_json::from_value(r.request(json!({
        "type":kind, "review":v["review"], "known":previous(v)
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

fn inputs(path: &Path) -> [PathBuf; 2] {
    let files = [
        path.with_file_name("before.json"),
        path.with_file_name("after.json"),
    ];
    fs::write(&files[0], FIRST).unwrap();
    fs::write(&files[1], SECOND_OBJECT).unwrap();
    files
}

fn preview(r: &Ready, path: &Path, v: &Value) -> Value {
    let p = permit(r, v, answer(), "pickTurnObjects").unwrap();
    p.capture_objects(&r.f.owner, &inputs(path))
        .unwrap()
        .publish(&r.f.owner, &p, &r.revision)
        .unwrap()
}

fn objects(mut cmd: Value, arrays: bool) -> Value {
    cmd["type"] = json!("followTurnObjects");
    cmd["reviewedObjects"] = json!(true);
    cmd["reviewedRecords"] = json!(arrays);
    for key in [
        "reviewedSources",
        "reviewedTables",
        "reviewedQuotedTables",
        "reviewedTsv",
        "reviewedJsonl",
        "reviewedNdjson",
    ] {
        cmd[key] = json!(false);
    }
    cmd
}

fn arrays(mut cmd: Value) -> Value {
    cmd["type"] = json!("followTurnRecords");
    cmd["reviewedRecords"] = json!(true);
    cmd["reviewedTables"] = json!(false);
    cmd["reviewedSources"] = json!(false);
    cmd
}

#[tokio::test]
async fn r2432_standalone_json_requires_a_workspace_and_a_homogeneous_batch() {
    for mode in [WIN, MAC, "linux-bwrap-text-v1"] {
        let (r, _) = pinned(mode, 1);
        assert!(permit(&r, &r.preview().unwrap(), answer(), "pickTurnObjects").is_err());
    }
    let (r, path) = pinned(MAC_SNAPSHOT, 2);
    let v = r.preview().unwrap();
    let p = permit(&r, &v, answer(), "pickTurnObjects").unwrap();
    let owner = &r.f.owner;
    let files = inputs(&path);
    assert!(p.capture_workspace(owner, &files).is_err());
    assert!(p.capture_records(owner, &files).is_err());
    assert!(p.capture_objects(owner, &files[..1]).is_err());
    assert!(
        p.capture_objects(owner, &[files[0].clone(), files[0].clone()])
            .is_err()
    );
    for (name, text) in [
        ("second.jsonl", SECOND_OBJECT),
        ("second.JSON", FIRST),
        ("second.json", ARRAY),
        ("second.json", r#"{"x":1,"y":2,"y":3}"#),
        ("second.json", r#"{"x":1,"y":"not a measurement"}"#),
    ] {
        let other = path.with_file_name(name);
        fs::write(&other, text).unwrap();
        assert!(
            p.capture_objects(owner, &[files[0].clone(), other])
                .is_err()
        );
    }
    let mut padded = Vec::new();
    for n in 0..3 {
        let file = path.with_file_name(format!("padded{n}.json"));
        fs::write(&file, format!("{FIRST}{}", "\t".repeat(3000))).unwrap();
        padded.push(file);
    }
    assert!(p.capture_objects(owner, &padded).is_err());
    assert_eq!(counts(&r), (0, 0));
}

#[tokio::test]
async fn r2432_json_object_decisions_require_exact_markers_and_unmodified_entries() {
    let (r, path) = pinned(WIN_SNAPSHOT, 2);
    let v = r.preview().unwrap();
    let draft = preview(&r, &path, &v);
    let valid = objects(approve(&v, &draft), false);
    assert!(queue(&r, "detached", valid.clone(), answer()).is_err());
    assert!(queue(&r, "main", arrays(approve(&v, &draft)), answer()).is_err());
    for key in [
        "reviewedObjects",
        "reviewedQuotedTables",
        "reviewedRecords",
        "reviewedSources",
        "reviewedTables",
        "reviewedTsv",
        "reviewedJsonl",
        "reviewedNdjson",
    ] {
        let mut wrong = valid.clone();
        wrong[key] = json!(!valid[key].as_bool().unwrap());
        assert!(queue(&r, "main", wrong.clone(), answer()).is_err());
        wrong.as_object_mut().unwrap().remove(key);
        assert!(serde_json::from_value::<Request>(r.request(wrong)).is_err());
    }
    let mut wrong = valid.clone();
    wrong["approval"]["entries"][0]["digest"] = draft["entries"][1]["digest"].clone();
    assert!(queue(&r, "main", wrong, answer()).is_err());
    for marker in [
        "records",
        "quotedTables",
        "tables",
        "sources",
        "tsv",
        "jsonl",
        "ndjson",
    ] {
        let mut mixed = valid.clone();
        mixed["approval"]["added"][marker] = json!(true);
        assert!(queue(&r, "main", mixed, answer()).is_err());
    }
    let mut changed = arrays(approve(&v, &draft));
    changed["approval"]["added"]
        .as_object_mut()
        .unwrap()
        .remove("objects");
    changed["approval"]["added"]["records"] = json!(true);
    assert!(queue(&r, "main", changed, answer()).is_err());
    for marker in [Value::Null, json!(false), json!("true")] {
        let mut wrong = valid.clone();
        wrong["approval"]["added"]["objects"] = marker;
        assert!(serde_json::from_value::<Request>(r.request(wrong)).is_err());
    }
    assert_eq!(counts(&r), (0, 0));
    assert!(queue(&r, "main", valid, answer()).is_ok());
}

#[tokio::test]
async fn r2433_standalone_json_releases_only_exact_numbered_text_and_reuses_without_reopening() {
    for mode in [WIN_SNAPSHOT, MAC_SNAPSHOT, "linux-bwrap-workspace-v1"] {
        let (mut r, path) = pinned(mode, 2);
        let v = r.preview().unwrap();
        let draft = preview(&r, &path, &v);
        assert_eq!(draft["status"], "turnObjectsReady");
        assert_eq!(draft["added"]["objects"], true);
        assert!(draft["added"].get("records").is_none());
        assert_eq!(draft["added"]["bytes"], FIRST.len() + SECOND_OBJECT.len());
        assert_eq!(draft["entries"][0]["text"], FIRST);
        assert_eq!(draft["entries"][1]["text"], SECOND_OBJECT);
        let (ack, pending) =
            queue(&r, "main", objects(approve(&v, &draft), false), answer()).unwrap();
        check_queued(&r, &ack, &draft);
        for private in ["before.json", "after.json", "-0.4000", "valid\": false"] {
            assert!(!ack.to_string().contains(private));
        }
        let mut sent = take(&mut r, pending, "private-nonce");
        renew(&r);
        let file = sent.file.take().unwrap();
        let ticket = file.receipt.clone();
        {
            let s = r.f.owner.store_guard().unwrap();
            let (input, guard) = file
                .release(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process)
                .unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&input).unwrap(),
                json!({
                    "untrustedPublicWorkspace":[{"ordinal":1,"text":FIRST},{"ordinal":2,"text":SECOND_OBJECT}]
                })
            );
            assert!(guard.check(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process));
        }
        record(&mut r, 4);
        assert!(review(&r, turn(&sent.history)).is_err());
        ticket.flushed();
        fs::remove_file(path.with_file_name("before.json")).unwrap();
        let v = review(&r, turn(&sent.history)).unwrap();
        assert_eq!(v["conversation"]["added"], draft["added"]);
        let reuse = command(&v, &draft["added"], None);
        for bad in [arrays(reuse.clone()), objects(reuse.clone(), true)] {
            assert!(queue(&r, "main", bad, turn(&sent.history)).is_err());
        }
        let (_, pending) = queue(&r, "main", objects(reuse, false), turn(&sent.history)).unwrap();
        assert!(take(&mut r, pending, "second-nonce").file.is_none());
    }
}

#[tokio::test]
async fn r2433_json_array_after_object_requires_both_and_rechecks_the_fresh_files() {
    let (mut r, path) = pinned("linux-bwrap-workspace-v1", 2);
    let v = r.preview().unwrap();
    let draft = preview(&r, &path, &v);
    let (_, pending) = queue(&r, "main", objects(approve(&v, &draft), false), answer()).unwrap();
    let mut sent = take(&mut r, pending, "private-nonce");
    renew(&r);
    let file = sent.file.take().unwrap();
    let ticket = file.receipt.clone();
    {
        let s = r.f.owner.store_guard().unwrap();
        let (_, guard) = file
            .release(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process)
            .unwrap();
        assert!(guard.check(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process));
    }
    record(&mut r, 4);
    ticket.flushed();
    let v = review(&r, turn(&sent.history)).unwrap();
    let p = permit(&r, &v, turn(&sent.history), "pickTurnRecords").unwrap();
    let paths = [
        path.with_file_name("first.json"),
        path.with_file_name("second.json"),
    ];
    for file in &paths {
        fs::write(file, ARRAY).unwrap();
    }
    let next = p
        .capture_records(&r.f.owner, &paths)
        .unwrap()
        .publish(&r.f.owner, &p, &r.revision)
        .unwrap();
    let cmd = approve(&v, &next);
    for bad in [arrays(cmd.clone()), objects(cmd.clone(), false)] {
        assert!(queue(&r, "main", bad, turn(&sent.history)).is_err());
    }
    let (_, pending) = queue(&r, "main", objects(cmd, true), turn(&sent.history)).unwrap();
    let mut third = take(&mut r, pending, "second-nonce");
    renew(&r);
    let s = r.f.owner.store_guard().unwrap();
    let (input, guard) = third
        .file
        .take()
        .unwrap()
        .release(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process)
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&input).unwrap(),
        json!({
            "untrustedPublicWorkspace":[{"ordinal":1,"text":ARRAY},{"ordinal":2,"text":ARRAY}]
        })
    );
    fs::write(&paths[0], FIRST).unwrap();
    assert!(!guard.check(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process));
}
