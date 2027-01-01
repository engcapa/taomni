//! Exercise the same ticket, physical source, turn history and lease guards
//! as a real follow-up, without launching the desktop picker or a process.
use super::*;
use std::path::PathBuf;

const SAMPLE: &str = "x\tvalid\r\n2.000100\ttrue\r\n";
const COUNT: &str = "count\tratio\n1\t0.625\n2\t0.8";

fn permission(r: &Ready, v: &Value) -> Result<Permit> {
    let request = serde_json::from_value(r.request(json!({
        "type":"pickTurnTsv","review":v["review"],"known":previous(v)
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
        path.with_file_name("sample.tsv"),
        path.with_file_name("count.tsv"),
    ];
    fs::write(&samples[0], SAMPLE).unwrap();
    fs::write(&samples[1], COUNT).unwrap();
    samples
}

fn ready_group(r: &Ready, path: &Path, v: &Value) -> Value {
    let permit = permission(r, v).unwrap();
    let preview = permit.capture_tsv(&r.f.owner, &files(path)).unwrap();
    preview.publish(&r.f.owner, &permit, &r.revision).unwrap()
}

fn approve_tsv(mut action: Value) -> Value {
    action["type"] = json!("followTurnTsv");
    action["reviewedTsv"] = json!(true);
    action["reviewedRecords"] = json!(false);
    action["reviewedTables"] = json!(false);
    action["reviewedSources"] = json!(false);
    action
}

#[tokio::test]
async fn r1742_tsv_requires_a_workspace_and_an_exact_set_of_public_tsv_files() {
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
    assert!(permit.capture_records(owner, &input).is_err());
    assert!(permit.capture_tables(owner, &input).is_err());
    assert!(permit.capture_sources(owner, &input).is_err());
    assert!(permit.capture_tsv(owner, &input[..1]).is_err());
    assert!(
        permit
            .capture_tsv(owner, &[input[0].clone(), input[0].clone()])
            .is_err()
    );
    for name in [
        "other.txt",
        "other.py",
        "other.csv",
        "other.TSV",
        "other.json",
    ] {
        let changed = path.with_file_name(name);
        fs::write(&changed, COUNT).unwrap();
        assert!(
            permit
                .capture_tsv(owner, &[input[0].clone(), changed])
                .is_err()
        );
    }
    for invalid in [
        "sample,value\n1,2",
        "count\tratio\n1\t2\n3\tfalse",
        "x\ty\n1\t=4",
    ] {
        fs::write(&input[1], invalid).unwrap();
        assert!(permit.capture_tsv(owner, &input).is_err());
    }
    assert_eq!(counts(&r), (0, 0));
}

#[tokio::test]
async fn r1742_tsv_rejects_cross_format_consent_partial_sets_and_unbound_decisions() {
    let (r, path) = pinned(WIN_SNAPSHOT, 2);
    let v = r.preview().unwrap();
    let draft = ready_group(&r, &path, &v);
    let ordinary = approve(&v, &draft);
    assert!(queue(&r, "main", ordinary.clone(), answer()).is_err());
    let action = approve_tsv(ordinary);
    for change in 0..10 {
        let mut bad = action.clone();
        match change {
            0 => bad["reviewedTsv"] = json!(false),
            1 => bad["reviewedTables"] = json!(true),
            2 => bad["reviewedSources"] = json!(true),
            3 => bad["approval"]["added"]["tables"] = json!(true),
            4 => bad["approval"]["added"]["sources"] = json!(true),
            5 => bad["approval"]["entries"][1]["digest"] = json!("e".repeat(64)),
            6 => {
                bad["approval"]["added"]
                    .as_object_mut()
                    .unwrap()
                    .remove("tsv");
            }
            7 => bad["reviewedRecords"] = json!(true),
            8 => bad["approval"]["added"]["records"] = json!(true),
            _ => bad["original"]["release"] = json!("f".repeat(64)),
        }
        assert!(queue(&r, "main", bad, answer()).is_err(), "{change}");
    }
    let mut reordered = action.clone();
    reordered["approval"]["entries"]
        .as_array_mut()
        .unwrap()
        .swap(0, 1);
    assert!(serde_json::from_value::<Request>(r.request(reordered)).is_err());
    for field in [
        "reviewedTsv",
        "reviewedRecords",
        "reviewedTables",
        "reviewedSources",
    ] {
        let mut missing = action.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<Request>(r.request(missing)).is_err());
    }
    for marker in [Value::Null, json!(false), json!("true")] {
        let mut bad = action.clone();
        bad["approval"]["added"]["tsv"] = marker;
        assert!(serde_json::from_value::<Request>(r.request(bad)).is_err());
    }
    assert_eq!(counts(&r), (0, 0));
    assert!(queue(&r, "main", action, answer()).is_ok());
}

#[tokio::test]
async fn r1743_retains_original_tabs_and_line_endings_without_disclosing_names_or_resending() {
    for mode in [WIN_SNAPSHOT, MAC_SNAPSHOT, "linux-bwrap-workspace-v1"] {
        let (mut r, path) = pinned(mode, 2);
        let v = r.preview().unwrap();
        let draft = ready_group(&r, &path, &v);
        assert_eq!(draft["status"], "turnTsvReady");
        assert_eq!(draft["added"]["tsv"], true);
        assert_eq!(draft["entries"][0]["text"], SAMPLE);
        let action = approve_tsv(approve(&v, &draft));
        let (receipt, pending) = queue(&r, "main", action, answer()).unwrap();
        check_queued(&r, &receipt, &draft);
        for secret in ["count.tsv", "sample.tsv", "2.000100", "0.625"] {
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
        for name in ["sample.tsv", "count.tsv"] {
            fs::remove_file(path.with_file_name(name)).unwrap();
        }
        let latest = review(&r, turn(&sent.history)).unwrap();
        assert_eq!(latest["conversation"]["added"], draft["added"]);
        let mut legacy = command(&latest, &draft["added"], None);
        legacy["type"] = json!("followTurnWorkspace");
        assert!(queue(&r, "main", legacy.clone(), turn(&sent.history)).is_err());
        let mut csv = legacy.clone();
        csv["type"] = json!("followTurnTables");
        csv["reviewedTables"] = json!(true);
        csv["reviewedSources"] = json!(false);
        assert!(queue(&r, "main", csv, turn(&sent.history)).is_err());
        let (_, pending) = queue(&r, "main", approve_tsv(legacy), turn(&sent.history)).unwrap();
        assert!(take(&mut r, pending, "second-nonce").file.is_none());
    }
}

#[tokio::test]
async fn r1743_tsv_rechecks_every_original_and_refuses_equal_numbers_after_replacement() {
    let (mut r, path) = pinned("linux-bwrap-workspace-v1", 2);
    let v = r.preview().unwrap();
    let draft = ready_group(&r, &path, &v);
    let (_, pending) = queue(&r, "main", approve_tsv(approve(&v, &draft)), answer()).unwrap();
    let mut sent = take(&mut r, pending, "private-nonce");
    renew(&r);
    let delivery = sent.file.take().unwrap();
    let s = r.f.owner.store_guard().unwrap();
    let (_, guard) = delivery
        .release(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process)
        .unwrap();
    fs::write(
        path.with_file_name("sample.tsv"),
        SAMPLE.replace("2.000100", "2.0001"),
    )
    .unwrap();
    assert!(!guard.check(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process));
}
