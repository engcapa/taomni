//! Exercise the same ticket, physical source, turn history and lease guards
//! as a real follow-up, without launching the desktop picker or a process.
use super::*;
use std::path::PathBuf;

const SAMPLE: &str = "[{\"x\": 2.000100, \"valid\":true}]\r\n";
const COUNT: &str = r#"[{"count":1,"ratio":0.625},{"ratio":0.8,"count":2}]"#;

fn permission(r: &Ready, v: &Value) -> Result<Permit> {
    let request = serde_json::from_value(r.request(json!({
        "type":"pickTurnRecords","review":v["review"],"known":previous(v)
    })))
    .unwrap();
    r.source().turn_permit(
        &*r.f.owner.store_guard()?,
        &r.f.owner,
        "main",
        &request,
        answer(),
    )
}

fn files(path: &Path) -> [PathBuf; 2] {
    let samples = [
        path.with_file_name("sample.json"),
        path.with_file_name("count.json"),
    ];
    fs::write(&samples[0], SAMPLE).unwrap();
    fs::write(&samples[1], COUNT).unwrap();
    samples
}

fn ready_group(r: &Ready, path: &Path, v: &Value) -> Value {
    let permit = permission(r, v).unwrap();
    let preview = permit.capture_records(&r.f.owner, &files(path)).unwrap();
    preview.publish(&r.f.owner, &permit, &r.revision).unwrap()
}

fn approve_records(mut action: Value) -> Value {
    action["type"] = json!("followTurnRecords");
    action["reviewedRecords"] = json!(true);
    action["reviewedTables"] = json!(false);
    action["reviewedSources"] = json!(false);
    action
}

#[tokio::test]
async fn r1416_only_a_workspace_may_review_independent_records_and_never_as_ordinary_text() {
    for mode in [WIN, MAC, "linux-bwrap-text-v1"] {
        let (r, _) = pinned(mode, 1);
        assert!(permission(&r, &r.preview().unwrap()).is_err());
    }
    let (r, path) = pinned(MAC_SNAPSHOT, 2);
    let permit = permission(&r, &r.preview().unwrap()).unwrap();
    let owner = &r.f.owner;
    let input = files(&path);
    assert!(permit.capture(owner, &input[0]).is_err());
    assert!(permit.capture_workspace(owner, &input).is_err());
    assert!(permit.capture_tables(owner, &input).is_err());
    assert!(permit.capture_sources(owner, &input).is_err());
    assert!(permit.capture_records(owner, &input[..1]).is_err());
    assert!(
        permit
            .capture_records(owner, &[input[0].clone(), input[0].clone()])
            .is_err()
    );
    for name in [
        "other.txt",
        "other.py",
        "other.csv",
        "other.JSON",
        "other.jsonl",
    ] {
        let changed = path.with_file_name(name);
        fs::write(&changed, COUNT).unwrap();
        assert!(
            permit
                .capture_records(owner, &[input[0].clone(), changed])
                .is_err()
        );
    }
    fs::write(&input[1], r#"[{"sample":1,"valid":true,"sample":1}]"#).unwrap();
    assert!(permit.capture_records(owner, &input).is_err());
    assert_eq!(counts(&r), (0, 0));
}

#[tokio::test]
async fn r1416_records_require_exact_markers_on_every_member_and_one_review_of_each_prior_type() {
    let (r, path) = pinned(WIN_SNAPSHOT, 2);
    let v = r.preview().unwrap();
    let draft = ready_group(&r, &path, &v);
    let ordinary = approve(&v, &draft);
    assert!(queue(&r, "main", ordinary.clone(), answer()).is_err());
    let action = approve_records(ordinary);
    for change in 0..8 {
        let mut bad = action.clone();
        match change {
            0 => bad["reviewedRecords"] = json!(false),
            1 => bad["reviewedTables"] = json!(true),
            2 => bad["reviewedSources"] = json!(true),
            3 => bad["approval"]["added"]["tables"] = json!(true),
            4 => bad["approval"]["added"]["sources"] = json!(true),
            5 => bad["approval"]["entries"][1]["digest"] = json!("e".repeat(64)),
            6 => {
                bad["approval"]["added"]
                    .as_object_mut()
                    .unwrap()
                    .remove("records");
            }
            _ => bad["original"]["release"] = json!("f".repeat(64)),
        }
        assert!(queue(&r, "main", bad, answer()).is_err(), "{change}");
    }
    for field in ["reviewedRecords", "reviewedTables", "reviewedSources"] {
        let mut missing = action.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<Request>(r.request(missing)).is_err());
    }
    for marker in [Value::Null, json!(false), json!("true")] {
        let mut bad = action.clone();
        bad["approval"]["added"]["records"] = marker;
        assert!(serde_json::from_value::<Request>(r.request(bad)).is_err());
    }
    assert_eq!(counts(&r), (0, 0));
    assert!(queue(&r, "main", action, answer()).is_ok());
}

#[tokio::test]
async fn r1416_preserves_reviewed_record_bytes_and_does_not_resend_or_relabel_a_prior_group() {
    for mode in [WIN_SNAPSHOT, MAC_SNAPSHOT, "linux-bwrap-workspace-v1"] {
        let (mut r, path) = pinned(mode, 2);
        let v = r.preview().unwrap();
        let draft = ready_group(&r, &path, &v);
        assert_eq!(draft["status"], "turnRecordsReady");
        assert_eq!(draft["added"]["records"], true);
        assert_eq!(draft["entries"][0]["text"], SAMPLE);
        let action = approve_records(approve(&v, &draft));
        let (receipt, pending) = queue(&r, "main", action, answer()).unwrap();
        check_queued(&r, &receipt, &draft);
        for secret in ["count.json", "sample.json", "2.000100", "0.625"] {
            assert!(!receipt.to_string().contains(secret));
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
                    {"ordinal":1,"text":SAMPLE},{"ordinal":2,"text":COUNT}
                ]})
            );
            assert!(guard.check(&r.f.owner, &store, &r.f.claim, &r.f.pin, &r.process));
        }
        record(&mut r, 4);
        ticket.flushed();
        for name in ["sample.json", "count.json"] {
            fs::remove_file(path.with_file_name(name)).unwrap();
        }
        let latest = review(&r, turn(&sent.history)).unwrap();
        assert_eq!(latest["conversation"]["added"], draft["added"]);
        let mut legacy = command(&latest, &draft["added"], None);
        legacy["type"] = json!("followTurnWorkspace");
        assert!(queue(&r, "main", legacy.clone(), turn(&sent.history)).is_err());
        let (_, pending) = queue(&r, "main", approve_records(legacy), turn(&sent.history)).unwrap();
        assert!(take(&mut r, pending, "second-nonce").file.is_none());
    }
}

#[tokio::test]
async fn r1416_a_rewritten_record_cancels_the_entire_delivery_even_for_equal_numbers() {
    let (mut r, path) = pinned("linux-bwrap-workspace-v1", 2);
    let v = r.preview().unwrap();
    let draft = ready_group(&r, &path, &v);
    let (_, pending) = queue(&r, "main", approve_records(approve(&v, &draft)), answer()).unwrap();
    let mut sent = take(&mut r, pending, "private-nonce");
    renew(&r);
    let delivery = sent.file.take().unwrap();
    let s = r.f.owner.store_guard().unwrap();
    let (_, guard) = delivery
        .release(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process)
        .unwrap();
    fs::write(
        path.with_file_name("sample.json"),
        SAMPLE.replace("2.000100", "2.0001"),
    )
    .unwrap();
    assert!(!guard.check(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process));
}
