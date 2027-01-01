//! Simulated offline dispatches using only the test harness's temporary files.
use super::*;
use std::path::PathBuf;

const SAMPLE: &str =
    "{\r\n  \"sample\":[1,2],\r\n  \"ratio\":[-0.4000,-0],\r\n  \"ok\":[true,false]\r\n}\r\n";
const NEXT: &str = r#"{"x":[3.500],"valid":[true]}"#;
const OBJECT: &str = r#"{"x":1,"ok":false}"#;

fn permission(r: &Ready, view: &Value, body: Complete<'_>, kind: &str) -> Result<Permit> {
    let request = serde_json::from_value(r.request(json!({
        "type": kind, "review": view["review"], "known": previous(view)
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
    let files = [path.with_file_name("a.json"), path.with_file_name("b.json")];
    fs::write(&files[0], SAMPLE).unwrap();
    fs::write(&files[1], NEXT).unwrap();
    files
}

fn draft(r: &Ready, path: &Path, view: &Value) -> Value {
    let grant = permission(r, view, answer(), "pickTurnColumns").unwrap();
    grant
        .capture_columns(&r.f.owner, &inputs(path))
        .unwrap()
        .publish(&r.f.owner, &grant, &r.revision)
        .unwrap()
}

fn consent(mut action: Value, columns: bool, objects: bool) -> Value {
    action["type"] = json!(if columns {
        "followTurnColumns"
    } else {
        "followTurnObjects"
    });
    if columns {
        action["reviewedColumns"] = json!(true);
    }
    action["reviewedObjects"] = json!(objects);
    for key in [
        "reviewedSources",
        "reviewedTables",
        "reviewedRecords",
        "reviewedQuotedTables",
        "reviewedTsv",
        "reviewedJsonl",
        "reviewedNdjson",
    ] {
        action[key] = json!(false);
    }
    action
}

#[tokio::test]
async fn r2567_only_a_workspace_can_pick_a_complete_batch_of_column_exports() {
    for mode in [WIN, MAC, "linux-bwrap-text-v1"] {
        let (r, _) = pinned(mode, 1);
        assert!(permission(&r, &r.preview().unwrap(), answer(), "pickTurnColumns").is_err());
    }
    let (r, path) = pinned(MAC_SNAPSHOT, 2);
    let p = permission(&r, &r.preview().unwrap(), answer(), "pickTurnColumns").unwrap();
    let owner = &r.f.owner;
    let samples = inputs(&path);
    assert!(p.capture_workspace(owner, &samples).is_err());
    assert!(p.capture_records(owner, &samples).is_err());
    assert!(p.capture_objects(owner, &samples).is_err());
    assert!(p.capture_columns(owner, &samples[..1]).is_err());
    assert!(
        p.capture_columns(owner, &[samples[0].clone(), samples[0].clone()])
            .is_err()
    );
    for (suffix, text) in [
        ("x.jsonl", NEXT),
        ("x.JSON", NEXT),
        ("x.json", OBJECT),
        ("x.json", r#"{"x":[1,2],"ok":[true]}"#),
        ("x.json", r#"{"x":[1],"ok":[true],"x":[2]}"#),
    ] {
        let file = path.with_file_name(suffix);
        fs::write(&file, text).unwrap();
        assert!(
            p.capture_columns(owner, &[samples[0].clone(), file])
                .is_err()
        );
    }
    assert_eq!(counts(&r), (0, 0));
}

#[tokio::test]
async fn r2567_column_group_needs_exact_formats_and_individual_attestations() {
    let (r, path) = pinned(WIN_SNAPSHOT, 2);
    let v = r.preview().unwrap();
    let group = draft(&r, &path, &v);
    let approved = consent(approve(&v, &group), true, false);
    assert!(queue(&r, "detached", approved.clone(), answer()).is_err());
    assert!(
        queue(
            &r,
            "main",
            consent(approve(&v, &group), false, true),
            answer()
        )
        .is_err()
    );
    for key in [
        "reviewedSources",
        "reviewedTables",
        "reviewedRecords",
        "reviewedTsv",
        "reviewedJsonl",
        "reviewedNdjson",
        "reviewedQuotedTables",
        "reviewedObjects",
        "reviewedColumns",
    ] {
        let mut wrong = approved.clone();
        wrong[key] = json!(!approved[key].as_bool().unwrap());
        assert!(queue(&r, "main", wrong.clone(), answer()).is_err());
        wrong.as_object_mut().unwrap().remove(key);
        assert!(serde_json::from_value::<Request>(r.request(wrong)).is_err());
    }
    let mut altered = approved.clone();
    altered["approval"]["entries"][1]["digest"] = group["entries"][0]["digest"].clone();
    assert!(queue(&r, "main", altered, answer()).is_err());
    let mut mixed = approved.clone();
    mixed["approval"]["added"]["objects"] = json!(true);
    assert!(queue(&r, "main", mixed, answer()).is_err());
    for marker in [Value::Null, json!(false), json!("true")] {
        let mut wrong = approved.clone();
        wrong["approval"]["added"]["columns"] = marker;
        assert!(serde_json::from_value::<Request>(r.request(wrong)).is_err());
    }
    let mut extra = approved.clone();
    extra["approval"]["added"]["columnNames"] = json!(["x", "y"]);
    assert!(serde_json::from_value::<Request>(r.request(extra)).is_err());
    assert_eq!(counts(&r), (0, 0));
    assert!(queue(&r, "main", approved, answer()).is_ok());
}

#[tokio::test]
async fn r2568_columns_retain_exact_bytes_and_require_new_consent_for_every_later_turn() {
    for add_object in [false, true] {
        let (mut r, path) = pinned("linux-bwrap-workspace-v1", 2);
        let v = r.preview().unwrap();
        let group = draft(&r, &path, &v);
        assert_eq!(group["status"], "turnColumnsReady");
        assert_eq!(group["added"]["columns"], true);
        assert!(group["added"].get("objects").is_none());
        assert_eq!(group["added"]["bytes"], SAMPLE.len() + NEXT.len());
        let (receipt, pending) = queue(
            &r,
            "main",
            consent(approve(&v, &group), true, false),
            answer(),
        )
        .unwrap();
        check_queued(&r, &receipt, &group);
        for private in ["a.json", "b.json", "\"ratio\"", "-0.4000"] {
            assert!(!receipt.to_string().contains(private));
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
                    "untrustedPublicWorkspace":[{"ordinal":1,"text":SAMPLE},{"ordinal":2,"text":NEXT}]
                })
            );
            assert!(guard.check(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process));
        }
        record(&mut r, 4);
        assert!(review(&r, turn(&sent.history)).is_err());
        ticket.flushed();
        fs::remove_file(path.with_file_name("a.json")).unwrap();
        let v = review(&r, turn(&sent.history)).unwrap();
        assert_eq!(v["conversation"]["added"], group["added"]);
        let body = || turn(&sent.history);
        let new_files = [path.with_file_name("c.json"), path.with_file_name("d.json")];
        let decision = if add_object {
            let grant = permission(&r, &v, body(), "pickTurnObjects").unwrap();
            for file in &new_files {
                fs::write(file, OBJECT).unwrap();
            }
            let next = grant
                .capture_objects(&r.f.owner, &new_files)
                .unwrap()
                .publish(&r.f.owner, &grant, &r.revision)
                .unwrap();
            approve(&v, &next)
        } else {
            command(&v, &group["added"], None)
        };
        for wrong in [
            consent(decision.clone(), false, true),
            consent(decision.clone(), true, !add_object),
        ] {
            assert!(queue(&r, "main", wrong, body()).is_err());
        }
        let (_, pending) = queue(&r, "main", consent(decision, true, add_object), body()).unwrap();
        let mut next = take(&mut r, pending, "second-nonce");
        if !add_object {
            assert!(next.file.is_none());
            continue;
        }
        renew(&r);
        let s = r.f.owner.store_guard().unwrap();
        let (input, guard) = next
            .file
            .take()
            .unwrap()
            .release(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process)
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&input).unwrap(),
            json!({
                "untrustedPublicWorkspace":[{"ordinal":1,"text":OBJECT},{"ordinal":2,"text":OBJECT}]
            })
        );
        fs::write(&new_files[0], NEXT).unwrap();
        assert!(!guard.check(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process));
    }
}
