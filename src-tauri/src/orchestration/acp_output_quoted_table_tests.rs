//! Exact CSV dialects, native pick authority, delivery and retained consent.
use super::*;
use std::path::PathBuf;

const FIRST: &str = "\"x\",\"value\",\"ok\"\r\n\"1\",\"-0.4000\",\"true\"\r\n";
const NEXT: &str = "\"count\",\"ratio\"\n\"2\",\"0.50\"";
const RAW: &str = "x,value\r\n1,0.40\r\n";

fn scope(r: &Ready, v: &Value, body: Complete<'_>, kind: &str) -> Result<Permit> {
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

fn files(path: &Path) -> [PathBuf; 2] {
    let paths = [
        path.with_file_name("first.csv"),
        path.with_file_name("other.csv"),
    ];
    fs::write(&paths[0], FIRST).unwrap();
    fs::write(&paths[1], NEXT).unwrap();
    paths
}

fn pair(r: &Ready, path: &Path, v: &Value) -> Value {
    let permit = scope(r, v, answer(), "pickTurnQuotedTables").unwrap();
    permit
        .capture_quoted_tables(&r.f.owner, &files(path))
        .unwrap()
        .publish(&r.f.owner, &permit, &r.revision)
        .unwrap()
}

fn quoted(mut a: Value, raw: bool) -> Value {
    a["type"] = json!("followTurnQuotedTables");
    a["reviewedQuotedTables"] = json!(true);
    a["reviewedSources"] = json!(false);
    a["reviewedTables"] = json!(raw);
    a["reviewedRecords"] = json!(false);
    a["reviewedTsv"] = json!(false);
    a["reviewedJsonl"] = json!(false);
    a["reviewedNdjson"] = json!(false);
    a
}

fn unquoted(mut a: Value) -> Value {
    a["type"] = json!("followTurnTables");
    a["reviewedSources"] = json!(false);
    a["reviewedTables"] = json!(true);
    a
}

#[tokio::test]
async fn r2272_csv_pickers_reject_plain_text_peers_and_wrong_or_mixed_dialects() {
    for mode in [WIN, MAC, "linux-bwrap-text-v1"] {
        let (r, _) = pinned(mode, 1);
        assert!(scope(&r, &r.preview().unwrap(), answer(), "pickTurnQuotedTables").is_err());
    }
    let (r, path) = pinned(MAC_SNAPSHOT, 2);
    let v = r.preview().unwrap();
    let permit = scope(&r, &v, answer(), "pickTurnQuotedTables").unwrap();
    let owner = &r.f.owner;
    let paths = files(&path);
    assert!(permit.capture_tables(owner, &paths).is_err());
    for (name, text) in [
        ("other.tsv", NEXT),
        ("other.CSV", NEXT),
        ("other.csv", RAW),
        ("other.csv", "\"x\",y\n\"2\",\"1\""),
        ("other.csv", "\"x\",\"ok\"\n\"=1\",\"true\""),
    ] {
        let second = path.with_file_name(name);
        fs::write(&second, text).unwrap();
        assert!(
            permit
                .capture_quoted_tables(owner, &[paths[0].clone(), second])
                .is_err()
        );
    }
    assert!(permit.capture_quoted_tables(owner, &paths[..1]).is_err());
    assert!(
        permit
            .capture_quoted_tables(owner, &[paths[0].clone(), paths[0].clone()])
            .is_err()
    );
    assert_eq!(counts(&r), (0, 0));
}

#[tokio::test]
async fn r2272_quoted_csv_requires_exact_marker_and_all_seven_independent_decisions() {
    let (r, path) = pinned(WIN_SNAPSHOT, 2);
    let v = r.preview().unwrap();
    let draft = pair(&r, &path, &v);
    let cmd = quoted(approve(&v, &draft), false);
    assert!(queue(&r, "detached", cmd.clone(), answer()).is_err());
    assert!(queue(&r, "main", unquoted(approve(&v, &draft)), answer()).is_err());
    for key in [
        "reviewedQuotedTables",
        "reviewedTables",
        "reviewedSources",
        "reviewedRecords",
        "reviewedTsv",
        "reviewedJsonl",
        "reviewedNdjson",
    ] {
        let mut wrong = cmd.clone();
        wrong[key] = json!(!cmd[key].as_bool().unwrap());
        assert!(queue(&r, "main", wrong.clone(), answer()).is_err());
        wrong.as_object_mut().unwrap().remove(key);
        assert!(serde_json::from_value::<Request>(r.request(wrong)).is_err());
    }
    for key in ["tables", "sources", "records", "tsv", "jsonl", "ndjson"] {
        let mut wrong = cmd.clone();
        wrong["approval"]["added"][key] = json!(true);
        assert!(queue(&r, "main", wrong, answer()).is_err());
    }
    let mut relabel = unquoted(approve(&v, &draft));
    relabel["approval"]["added"]
        .as_object_mut()
        .unwrap()
        .remove("quotedTables");
    relabel["approval"]["added"]["tables"] = json!(true);
    assert!(queue(&r, "main", relabel, answer()).is_err());
    for marker in [Value::Null, json!(false), json!("true")] {
        let mut wrong = cmd.clone();
        wrong["approval"]["added"]["quotedTables"] = marker;
        assert!(serde_json::from_value::<Request>(r.request(wrong)).is_err());
    }
    assert_eq!(counts(&r), (0, 0));
    assert!(queue(&r, "main", cmd, answer()).is_ok());
}

#[tokio::test]
async fn r2273_quoted_csv_releases_exact_bytes_once_and_requires_reuse_consent_even_after_deletion()
{
    for mode in [WIN_SNAPSHOT, MAC_SNAPSHOT, "linux-bwrap-workspace-v1"] {
        let (mut r, path) = pinned(mode, 2);
        let v = r.preview().unwrap();
        let draft = pair(&r, &path, &v);
        assert_eq!(draft["status"], "turnQuotedTablesReady");
        assert_eq!(draft["added"]["quotedTables"], true);
        assert!(draft["added"].get("tables").is_none());
        assert_eq!(draft["added"]["bytes"], FIRST.len() + NEXT.len());
        assert_eq!(draft["entries"][0]["text"], FIRST);
        assert_eq!(draft["entries"][1]["text"], NEXT);
        let (ack, pending) =
            queue(&r, "main", quoted(approve(&v, &draft), false), answer()).unwrap();
        check_queued(&r, &ack, &draft);
        for word in ["first.csv", "other.csv", "-0.4000", "0.50"] {
            assert!(!ack.to_string().contains(word));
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
                    "untrustedPublicWorkspace":[{"ordinal":1,"text":FIRST},{"ordinal":2,"text":NEXT}]
                })
            );
            assert!(guard.check(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process));
        }
        record(&mut r, 4);
        assert!(review(&r, turn(&sent.history)).is_err());
        ticket.flushed();
        fs::remove_file(path.with_file_name("first.csv")).unwrap();
        let latest = review(&r, turn(&sent.history)).unwrap();
        assert_eq!(latest["conversation"]["added"], draft["added"]);
        let retain = command(&latest, &draft["added"], None);
        for bad in [unquoted(retain.clone()), quoted(retain.clone(), true)] {
            assert!(queue(&r, "main", bad, turn(&sent.history)).is_err());
        }
        let (_, pending) = queue(&r, "main", quoted(retain, false), turn(&sent.history)).unwrap();
        assert!(take(&mut r, pending, "second-nonce").file.is_none());
    }
}

#[tokio::test]
async fn r2273_plain_csv_after_quoted_csv_needs_both_grants_and_never_resends_prior_rows() {
    let (mut r, path) = pinned("linux-bwrap-workspace-v1", 2);
    let v = r.preview().unwrap();
    let draft = pair(&r, &path, &v);
    let (_, pending) = queue(&r, "main", quoted(approve(&v, &draft), false), answer()).unwrap();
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
    let next = review(&r, turn(&sent.history)).unwrap();
    let permit = scope(&r, &next, turn(&sent.history), "pickTurnTables").unwrap();
    let paths = [
        path.with_file_name("actual.csv"),
        path.with_file_name("expected.csv"),
    ];
    for path in &paths {
        fs::write(path, RAW).unwrap();
    }
    let preview = permit
        .capture_tables(&r.f.owner, &paths)
        .unwrap()
        .publish(&r.f.owner, &permit, &r.revision)
        .unwrap();
    let action = approve(&next, &preview);
    for bad in [unquoted(action.clone()), quoted(action.clone(), false)] {
        assert!(queue(&r, "main", bad, turn(&sent.history)).is_err());
    }
    let (_, pending) = queue(&r, "main", quoted(action, true), turn(&sent.history)).unwrap();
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
            "untrustedPublicWorkspace":[{"ordinal":1,"text":RAW},{"ordinal":2,"text":RAW}]
        })
    );
    fs::write(&paths[0], FIRST).unwrap();
    assert!(!guard.check(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process));
}
