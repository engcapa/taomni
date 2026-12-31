//! Review through the ordinary workspace lease and send guards. The native
//! picker, isolation and application transport need separate hosted evidence.
use super::*;
use std::path::PathBuf;

const LEFT: &str = "sample,value,ok\r\n1,-2.7,true\r\n2,0,false\r\n";
const RIGHT: &str = "x,y\n1,5\n2,8";

fn permit(r: &Ready, v: &Value, body: Complete<'_>) -> Result<Permit> {
    let request = serde_json::from_value(r.request(json!({
        "type":"pickTurnTables","review":v["review"],"known":previous(v)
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

fn files(path: &Path) -> [PathBuf; 2] {
    let inputs = [
        path.with_file_name("left.csv"),
        path.with_file_name("right.csv"),
    ];
    fs::write(&inputs[0], LEFT).unwrap();
    fs::write(&inputs[1], RIGHT).unwrap();
    inputs
}

fn pick_tables(r: &Ready, v: &Value, path: &Path) -> Value {
    let permit = permit(r, v, answer()).unwrap();
    permit
        .capture_tables(&r.f.owner, &files(path))
        .unwrap()
        .publish(&r.f.owner, &permit, &r.revision)
        .unwrap()
}

fn tables(mut action: Value, code: bool) -> Value {
    action["type"] = json!("followTurnTables");
    action["reviewedTables"] = json!(true);
    action["reviewedSources"] = json!(code);
    action
}

#[tokio::test]
async fn r1316_only_numbered_table_bytes_reach_the_rotated_lease_and_reuse_needs_consent() {
    for mode in [WIN_SNAPSHOT, MAC_SNAPSHOT, "linux-bwrap-workspace-v1"] {
        let (mut r, path) = pinned(mode, 2);
        let v = r.preview().unwrap();
        let picked = pick_tables(&r, &v, &path);
        assert_eq!(picked["status"], "turnTablesReady");
        assert_eq!(picked["added"]["tables"], true);
        assert!(picked["added"].get("sources").is_none());
        assert_eq!(picked["added"]["bytes"], LEFT.len() + RIGHT.len());
        assert_eq!(picked["entries"][0]["relative"], "left.csv");
        assert_eq!(picked["entries"][0]["text"], LEFT);
        let action = tables(approve(&v, &picked), false);
        assert!(queue(&r, "detached", action.clone(), answer()).is_err());
        let (receipt, pending) = queue(&r, "main", action.clone(), answer()).unwrap();
        assert_eq!(receipt["added"], picked["added"]);
        check_queued(&r, &receipt, &picked);
        for private in ["left.csv", "right.csv", "sample,value", "x,y"] {
            assert!(!receipt.to_string().contains(private));
        }
        assert!(queue(&r, "main", action, answer()).is_err());
        let mut sent = take(&mut r, pending, "private-nonce");
        renew(&r);
        let delivery = sent.file.take().unwrap();
        let ticket = delivery.receipt.clone();
        {
            let s = r.f.owner.store_guard().unwrap();
            let (input, guard) = delivery
                .release(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process)
                .unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&input).unwrap(),
                json!({
                    "untrustedPublicWorkspace":[{"ordinal":1,"text":LEFT},{"ordinal":2,"text":RIGHT}]
                })
            );
            assert!(guard.check(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process));
        }
        record(&mut r, 4);
        assert!(review(&r, turn(&sent.history)).is_err());
        ticket.flushed();
        fs::remove_file(path.with_file_name("left.csv")).unwrap();
        fs::remove_file(path.with_file_name("right.csv")).unwrap();
        let latest = review(&r, turn(&sent.history)).unwrap();
        assert_eq!(latest["conversation"]["added"]["tables"], true);
        let mut old = command(&latest, &picked["added"], None);
        old["type"] = json!("followTurnWorkspace");
        assert!(queue(&r, "main", old.clone(), turn(&sent.history)).is_err());
        let (_, pending) = queue(&r, "main", tables(old, false), turn(&sent.history)).unwrap();
        assert!(take(&mut r, pending, "second-nonce").file.is_none());
    }
}

#[tokio::test]
async fn r1316_table_picker_is_separate_from_source_prose_and_original_file_access() {
    for mode in [WIN, MAC, "linux-bwrap-text-v1"] {
        let (r, _) = pinned(mode, 1);
        let v = r.preview().unwrap();
        assert!(permit(&r, &v, answer()).is_err());
    }
    let (r, path) = pinned(WIN_SNAPSHOT, 2);
    let v = r.preview().unwrap();
    let scope = permit(&r, &v, answer()).unwrap();
    let owner = &r.f.owner;
    let input = files(&path);
    assert!(scope.capture(owner, &input[0]).is_err());
    assert!(scope.capture_workspace(owner, &input).is_err());
    assert!(scope.capture_sources(owner, &input).is_err());
    assert!(scope.capture_tables(owner, &input[..1]).is_err());
    assert!(
        scope
            .capture_tables(owner, &[input[0].clone(), input[0].clone()])
            .is_err()
    );
    for name in ["other.rs", "other.md", "other.tsv", "other.CSV"] {
        let other = path.with_file_name(name);
        fs::write(&other, RIGHT).unwrap();
        assert!(
            scope
                .capture_tables(owner, &[input[0].clone(), other])
                .is_err()
        );
    }
    for text in [
        "name,value\na,1",
        "x,y\n=123,1",
        "x,y\n1,2\n1,\"2\"",
        "x,y\n1,2\ntrue,3",
    ] {
        fs::write(&input[1], text).unwrap();
        assert!(scope.capture_tables(owner, &input).is_err());
    }
    assert_eq!(counts(&r), (0, 0));
}

#[tokio::test]
async fn r1316_all_tables_and_their_original_marker_order_and_budget_are_mandatory() {
    let (r, path) = pinned(MAC_SNAPSHOT, 2);
    let v = r.preview().unwrap();
    let picked = pick_tables(&r, &v, &path);
    let legacy = approve(&v, &picked);
    assert!(queue(&r, "main", legacy.clone(), answer()).is_err());
    let valid = tables(legacy, false);
    for i in 0..12 {
        let mut bad = valid.clone();
        match i {
            0 => bad["reviewedTables"] = json!(false),
            1 => bad["reviewedSources"] = json!(true),
            2 => bad["original"]["release"] = json!("0".repeat(64)),
            3 => bad["approval"]["entries"][0]["digest"] = json!("a".repeat(64)),
            4 => {
                bad["approval"]["added"]
                    .as_object_mut()
                    .unwrap()
                    .remove("tables");
            }
            5 => bad["approval"]["entries"][1]["bytes"] = json!(1),
            6 => bad["approval"]["added"]["sources"] = json!(true),
            7 => bad["approval"]["added"]["tables"] = json!(false),
            8 => bad["approval"]["added"]["tables"] = Value::Null,
            9 => bad["approval"]["added"]["tables"] = json!("true"),
            10 => {
                bad.as_object_mut().unwrap().remove("reviewedTables");
            }
            _ => bad["approval"]["entries"].as_array_mut().unwrap().reverse(),
        }
        if i < 7 {
            assert!(queue(&r, "main", bad, answer()).is_err(), "{i}");
        } else {
            assert!(
                serde_json::from_value::<Request>(r.request(bad)).is_err(),
                "{i}"
            );
        }
    }
    assert_eq!(counts(&r), (0, 0));
    assert!(queue(&r, "main", valid, answer()).is_ok());
}

#[tokio::test]
async fn r1316_table_cannot_be_substituted_or_approved_after_replacement() {
    let (r, path) = pinned(WIN_SNAPSHOT, 2);
    let v = r.preview().unwrap();
    let picked = pick_tables(&r, &v, &path);
    let valid = tables(approve(&v, &picked), false);
    let right = path.with_file_name("right.csv");
    fs::rename(&right, path.with_file_name("held.csv")).unwrap();
    fs::write(&right, RIGHT).unwrap();
    assert!(queue(&r, "main", valid, answer()).is_err());
    assert_eq!(counts(&r), (0, 0));
}

#[tokio::test]
async fn r1316_original_table_history_and_new_source_need_both_explicit_decisions() {
    let (mut r, path) = pinned("linux-bwrap-workspace-v1", 2);
    let v = r.preview().unwrap();
    let picked = pick_tables(&r, &v, &path);
    let (_, pending) = queue(&r, "main", tables(approve(&v, &picked), false), answer()).unwrap();
    let mut first = take(&mut r, pending, "private-nonce");
    renew(&r);
    let original = first.file.take().unwrap();
    let ticket = original.receipt.clone();
    let _ = original
        .release(
            &r.f.owner,
            &*r.f.owner.store_guard().unwrap(),
            &r.f.claim,
            &r.f.pin,
            &r.process,
        )
        .unwrap();
    record(&mut r, 4);
    ticket.flushed();
    let latest = review(&r, turn(&first.history)).unwrap();
    let scope = gate(&r, &latest, &previous(&latest), turn(&first.history)).unwrap();
    let code = [
        path.with_file_name("small.rs"),
        path.with_file_name("small.h"),
    ];
    fs::write(&code[0], "pub const SIZE: u32 = 4;").unwrap();
    fs::write(&code[1], "#define SIZE 4").unwrap();
    let next = scope
        .capture_sources(&r.f.owner, &code)
        .unwrap()
        .publish(&r.f.owner, &scope, &r.revision)
        .unwrap();
    let mut source_only = approve(&latest, &next);
    source_only["type"] = json!("followTurnSources");
    source_only["reviewedSources"] = json!(true);
    assert!(queue(&r, "main", source_only, turn(&first.history)).is_err());
    let combined = approve(&latest, &next);
    assert!(
        queue(
            &r,
            "main",
            tables(combined.clone(), false),
            turn(&first.history)
        )
        .is_err()
    );
    let (receipt, pending) =
        queue(&r, "main", tables(combined, true), turn(&first.history)).unwrap();
    assert_eq!(
        receipt["documents"],
        json!([picked["added"], next["added"]])
    );
    let mut sent = take(&mut r, pending, "second-nonce");
    renew(&r);
    let file = sent.file.take().unwrap();
    let check = file.receipt.clone();
    let (body, frame) = file
        .release(
            &r.f.owner,
            &*r.f.owner.store_guard().unwrap(),
            &r.f.claim,
            &r.f.pin,
            &r.process,
        )
        .unwrap();
    assert!(body.contains("#define SIZE 4") && !body.contains("sample,value"));
    fs::write(&code[0], "replacement").unwrap();
    assert!(!frame.check(
        &r.f.owner,
        &*r.f.owner.store_guard().unwrap(),
        &r.f.claim,
        &r.f.pin,
        &r.process
    ));
    assert!(!check.current(&r.process, 3));
}

#[tokio::test]
async fn r1316_each_table_guard_rejects_late_changes_before_writing_the_frame() {
    let (mut r, path) = pinned(MAC_SNAPSHOT, 2);
    let v = r.preview().unwrap();
    let picked = pick_tables(&r, &v, &path);
    let (_, pending) = queue(&r, "main", tables(approve(&v, &picked), false), answer()).unwrap();
    let mut sent = take(&mut r, pending, "private-nonce");
    renew(&r);
    let file = sent.file.take().unwrap();
    let check = file.receipt.clone();
    let (body, frame) = file
        .release(
            &r.f.owner,
            &*r.f.owner.store_guard().unwrap(),
            &r.f.claim,
            &r.f.pin,
            &r.process,
        )
        .unwrap();
    assert!(body.contains("sample,value"));
    fs::write(path.with_file_name("left.csv"), "x,y\n=1,2").unwrap();
    assert!(!frame.check(
        &r.f.owner,
        &*r.f.owner.store_guard().unwrap(),
        &r.f.claim,
        &r.f.pin,
        &r.process
    ));
    assert!(!check.current(&r.process, 2));
}
