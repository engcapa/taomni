//! Public JSON Lines is an independent disclosure class even if every
//! object could also appear inside an array of approved JSON records.
use super::*;
use std::path::PathBuf;

const SAMPLE: &str = "{\"x\":2.000100,\"valid\":true}\r\n{\"valid\":false,\"x\":0}\r\n";
const COUNT: &str = "{\"count\":1,\"ratio\":0.625}\n{\"count\":2,\"ratio\":0.8}";

fn permission(r: &Ready, v: &Value) -> Result<Permit> {
    let request = serde_json::from_value(r.request(json!({
        "type":"pickTurnJsonl","review":v["review"],"known":previous(v)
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
        path.with_file_name("sample.jsonl"),
        path.with_file_name("count.jsonl"),
    ];
    fs::write(&samples[0], SAMPLE).unwrap();
    fs::write(&samples[1], COUNT).unwrap();
    samples
}

fn ready_group(r: &Ready, path: &Path, v: &Value) -> Value {
    let permit = permission(r, v).unwrap();
    let preview = permit.capture_jsonl(&r.f.owner, &files(path)).unwrap();
    preview.publish(&r.f.owner, &permit, &r.revision).unwrap()
}

pub(super) fn approve_jsonl(mut action: Value) -> Value {
    action["type"] = json!("followTurnJsonl");
    action["reviewedTsv"] = json!(false);
    action["reviewedJsonl"] = json!(true);
    action["reviewedRecords"] = json!(false);
    action["reviewedTables"] = json!(false);
    action["reviewedSources"] = json!(false);
    action
}

#[tokio::test]
async fn r1822_jsonl_keeps_the_picker_marker_target_and_all_disclosure_decisions_distinct() {
    for mode in [WIN, MAC, "linux-bwrap-text-v1"] {
        let (r, _) = pinned(mode, 1);
        assert!(permission(&r, &r.preview().unwrap()).is_err());
    }
    let (r, path) = pinned(MAC_SNAPSHOT, 2);
    let v = r.preview().unwrap();
    let permit = permission(&r, &v).unwrap();
    let owner = &r.f.owner;
    let input = files(&path);
    assert!(permit.capture_jsonl(owner, &input[..1]).is_err());
    assert!(permit.capture_records(owner, &input).is_err());
    assert!(permit.capture_tsv(owner, &input).is_err());
    for name in ["other.json", "other.tsv", "other.JSONL", "other.txt"] {
        let other = path.with_file_name(name);
        fs::write(&other, COUNT).unwrap();
        assert!(
            permit
                .capture_jsonl(owner, &[input[0].clone(), other])
                .is_err()
        );
    }
    let preview = permit.capture_jsonl(owner, &input).unwrap();
    let draft = preview.publish(&r.f.owner, &permit, &r.revision).unwrap();
    let ordinary = approve(&v, &draft);
    assert!(queue(&r, "main", ordinary.clone(), answer()).is_err());
    let action = approve_jsonl(ordinary);
    for field in [
        "reviewedSources",
        "reviewedTables",
        "reviewedRecords",
        "reviewedTsv",
        "reviewedJsonl",
    ] {
        let mut wrong = action.clone();
        wrong[field] = json!(!action[field].as_bool().unwrap());
        assert!(queue(&r, "main", wrong.clone(), answer()).is_err());
        wrong.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<Request>(r.request(wrong)).is_err());
    }
    for key in ["tsv", "records", "tables", "sources"] {
        let mut wrong = action.clone();
        wrong["approval"]["added"][key] = json!(true);
        assert!(queue(&r, "main", wrong, answer()).is_err());
    }
    for value in [json!(false), Value::Null, json!("true")] {
        let mut wrong = action.clone();
        wrong["approval"]["added"]["jsonl"] = value;
        assert!(serde_json::from_value::<Request>(r.request(wrong)).is_err());
    }
    let mut wrong = action.clone();
    wrong["approval"]["entries"][1]["digest"] = json!("f".repeat(64));
    assert!(queue(&r, "main", wrong, answer()).is_err());
    assert!(queue(&r, "detached", action, answer()).is_err());
    assert_eq!(counts(&r), (0, 0));
}

#[tokio::test]
async fn r1823_retains_jsonl_field_order_decimals_and_line_endings_without_disclosing_names_or_resending()
 {
    for mode in [WIN_SNAPSHOT, MAC_SNAPSHOT, "linux-bwrap-workspace-v1"] {
        let (mut r, path) = pinned(mode, 2);
        let v = r.preview().unwrap();
        let draft = ready_group(&r, &path, &v);
        assert_eq!(draft["status"], "turnJsonlReady");
        assert_eq!(draft["added"]["jsonl"], true);
        assert_eq!(draft["entries"][0]["text"], SAMPLE);
        let action = approve_jsonl(approve(&v, &draft));
        let (receipt, pending) = queue(&r, "main", action, answer()).unwrap();
        check_queued(&r, &receipt, &draft);
        for secret in ["count.jsonl", "sample.jsonl", "2.000100", "0.625"] {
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
        for name in ["sample.jsonl", "count.jsonl"] {
            fs::remove_file(path.with_file_name(name)).unwrap();
        }
        let latest = review(&r, turn(&sent.history)).unwrap();
        assert_eq!(latest["conversation"]["added"], draft["added"]);
        let mut legacy = command(&latest, &draft["added"], None);
        legacy["type"] = json!("followTurnWorkspace");
        assert!(queue(&r, "main", legacy.clone(), turn(&sent.history)).is_err());
        let mut array = legacy.clone();
        array["type"] = json!("followTurnRecords");
        array["reviewedRecords"] = json!(true);
        array["reviewedTables"] = json!(false);
        array["reviewedSources"] = json!(false);
        assert!(queue(&r, "main", array, turn(&sent.history)).is_err());
        let mut csv = legacy.clone();
        csv["type"] = json!("followTurnTables");
        csv["reviewedTables"] = json!(true);
        csv["reviewedSources"] = json!(false);
        assert!(queue(&r, "main", csv, turn(&sent.history)).is_err());
        let (_, pending) = queue(&r, "main", approve_jsonl(legacy), turn(&sent.history)).unwrap();
        assert!(take(&mut r, pending, "second-nonce").file.is_none());
    }
}

#[tokio::test]
async fn r1823_jsonl_rechecks_every_original_and_refuses_equal_numbers_after_replacement() {
    let (mut r, path) = pinned("linux-bwrap-workspace-v1", 2);
    let v = r.preview().unwrap();
    let draft = ready_group(&r, &path, &v);
    let (_, pending) = queue(&r, "main", approve_jsonl(approve(&v, &draft)), answer()).unwrap();
    let mut sent = take(&mut r, pending, "private-nonce");
    renew(&r);
    let delivery = sent.file.take().unwrap();
    let s = r.f.owner.store_guard().unwrap();
    let (_, guard) = delivery
        .release(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process)
        .unwrap();
    fs::write(
        path.with_file_name("sample.jsonl"),
        SAMPLE.replace("2.000100", "2.0001"),
    )
    .unwrap();
    assert!(!guard.check(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process));
}
