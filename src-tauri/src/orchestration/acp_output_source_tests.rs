//! Public source selection never grants filesystem access or execution.
//! Exercise the actual decision, charge, renewed claim and writer gates.
use super::*;
use std::path::PathBuf;

const RUST: &str = "pub const TOTAL: u32 = 18;\n";
const HEADER: &str = "#define TOTAL 18\n";

fn permit(r: &Ready, v: &Value, body: Complete<'_>) -> Result<Permit> {
    let req: Request = serde_json::from_value(r.request(json!({
        "type":"pickTurnSources","review":v["review"],"known":previous(v)
    })))
    .unwrap();
    r.source()
        .turn_permit(&*r.f.owner.store_guard()?, &r.f.owner, "main", &req, body)
}

fn files(path: &Path) -> [PathBuf; 2] {
    let paths = [
        path.with_file_name("total.rs"),
        path.with_file_name("total.h"),
    ];
    fs::write(&paths[0], RUST).unwrap();
    fs::write(&paths[1], HEADER).unwrap();
    paths
}

fn draft(r: &Ready, path: &Path, v: &Value, body: Complete<'_>) -> Value {
    let scope = permit(r, v, body).unwrap();
    scope
        .capture_sources(&r.f.owner, &files(path))
        .unwrap()
        .publish(&r.f.owner, &scope, &r.revision)
        .unwrap()
}

fn include_sources(mut action: Value) -> Value {
    action["type"] = json!("followTurnSources");
    action["reviewedSources"] = json!(true);
    action
}

#[tokio::test]
async fn r1061_only_new_numbered_code_is_sent_and_every_later_question_needs_source_review() {
    for mode in [WIN_SNAPSHOT, MAC_SNAPSHOT, "linux-bwrap-workspace-v1"] {
        let (mut r, path) = pinned(mode, 2);
        let v = r.preview().unwrap();
        let picked = draft(&r, &path, &v, answer());
        assert_eq!(picked["status"], "turnSourcesReady");
        assert_eq!(picked["added"]["sources"], true);
        assert_eq!(picked["entries"][0]["relative"], "total.rs");
        assert_eq!(picked["entries"][1]["text"], HEADER);
        let action = include_sources(approve(&v, &picked));
        assert!(queue(&r, "detached", action.clone(), answer()).is_err());
        let (receipt, pending) = queue(&r, "main", action.clone(), answer()).unwrap();
        assert_eq!(receipt["added"], picked["added"]);
        check_queued(&r, &receipt, &picked);
        assert!(!receipt.to_string().contains("total.rs"));
        assert!(!receipt.to_string().contains(RUST.trim()));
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
                    "untrustedPublicWorkspace":[{"ordinal":1,"text":RUST},{"ordinal":2,"text":HEADER}]
                })
            );
            assert!(guard.check(&r.f.owner, &s, &r.f.claim, &r.f.pin, &r.process));
        }
        record(&mut r, 4);
        assert!(review(&r, turn(&sent.history)).is_err());
        ticket.flushed();
        fs::remove_file(path.with_file_name("total.rs")).unwrap();
        fs::remove_file(path.with_file_name("total.h")).unwrap();
        let latest = review(&r, turn(&sent.history)).unwrap();
        assert_eq!(latest["conversation"]["added"]["sources"], true);
        let mut old = command(&latest, &picked["added"], None);
        old["type"] = json!("followTurnWorkspace");
        assert!(queue(&r, "main", old.clone(), turn(&sent.history)).is_err());
        let mut hidden = old.clone();
        hidden["approval"]["added"]
            .as_object_mut()
            .unwrap()
            .remove("sources");
        assert!(queue(&r, "main", hidden, turn(&sent.history)).is_err());
        let (_, pending) = queue(&r, "main", include_sources(old), turn(&sent.history)).unwrap();
        assert!(take(&mut r, pending, "second-nonce").file.is_none());
    }
}

#[tokio::test]
async fn r1061_exact_file_kinds_and_original_workspace_are_required_before_each_picker() {
    for mode in [WIN, MAC, "linux-bwrap-text-v1"] {
        let (r, _) = pinned(mode, 1);
        let v = r.preview().unwrap();
        assert!(permit(&r, &v, answer()).is_err());
    }
    let (r, path) = pinned(WIN_SNAPSHOT, 3);
    let v = r.preview().unwrap();
    let owner = &r.f.owner;
    let scope = permit(&r, &v, answer()).unwrap();
    let [first, second] = files(&path);
    assert!(scope.capture(owner, &first).is_err());
    assert!(
        scope
            .capture_workspace(owner, &[first.clone(), second.clone()])
            .is_err()
    );
    assert!(
        scope
            .capture_sources(owner, &[path.clone(), first.clone()])
            .is_err()
    );
    for ext in ["rs", "py", "ts", "tsx", "js", "go", "c", "h", "cpp"] {
        let other = path.with_file_name(format!("pair.{ext}"));
        fs::write(&other, "const N = 2;").unwrap();
        scope
            .capture_sources(owner, &[first.clone(), other])
            .unwrap();
    }
    for name in [
        "extra.sh",
        "extra.json",
        "extra.md",
        "extra.RS",
        "extra.txt",
        "extra",
        "private.key",
    ] {
        let other = path.with_file_name(name);
        fs::write(&other, "example").unwrap();
        assert!(
            scope
                .capture_sources(owner, &[first.clone(), other])
                .is_err(),
            "{name}"
        );
    }
    assert!(scope.capture_sources(owner, &[first.clone()]).is_err());
    assert!(
        scope
            .capture_sources(owner, &[first.clone(), first])
            .is_err()
    );
    assert_eq!(counts(&r), (0, 0));
}

#[tokio::test]
async fn r1061_no_legacy_or_incomplete_source_review_can_authorize_a_file_group() {
    let (r, path) = pinned(MAC_SNAPSHOT, 3);
    let v = r.preview().unwrap();
    let picked = draft(&r, &path, &v, answer());
    let legacy = approve(&v, &picked);
    assert!(queue(&r, "main", legacy.clone(), answer()).is_err());
    let valid = include_sources(legacy);
    for i in 0..10 {
        let mut bad = valid.clone();
        match i {
            0 => bad["reviewedSources"] = json!(false),
            1 => bad["useOriginal"] = json!(false),
            2 => bad["original"]["release"] = json!("0".repeat(64)),
            3 => bad["approval"]["entries"][0]["digest"] = json!("a".repeat(64)),
            4 => {
                bad["approval"]["added"]
                    .as_object_mut()
                    .unwrap()
                    .remove("sources");
            }
            5 => bad["approval"]["added"]["sources"] = json!(false),
            6 => bad["approval"]["added"]["sources"] = Value::Null,
            7 => bad["approval"]["added"]["sources"] = json!("true"),
            8 => {
                bad.as_object_mut().unwrap().remove("reviewedSources");
            }
            _ => bad["approval"]["entries"][0]["path"] = json!("total.rs"),
        }
        if i < 5 {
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
async fn r1061_a_prose_preview_cannot_be_relabelled_as_a_source_grant_or_change_the_order() {
    let (r, path) = pinned(WIN_SNAPSHOT, 2);
    let v = r.preview().unwrap();
    let picked = select(&r, &path, &v, answer()).unwrap();
    let valid = approve(&v, &picked);
    let mut relabelled = include_sources(valid.clone());
    assert!(queue(&r, "main", relabelled.clone(), answer()).is_err());
    relabelled["approval"]["added"]["sources"] = json!(true);
    assert!(queue(&r, "main", relabelled, answer()).is_err());
    assert!(queue(&r, "main", valid, answer()).is_ok());
}

#[tokio::test]
async fn r1061_secret_control_byte_and_replaced_members_discard_the_entire_source_decision() {
    let (r, path) = pinned(MAC_SNAPSHOT, 2);
    let v = r.preview().unwrap();
    let owner = &r.f.owner;
    let scope = permit(&r, &v, answer()).unwrap();
    let paths = files(&path);
    for contents in [
        "\u{2066}let i=3;",
        "ghp_example",
        "sk-proj-unsafe",
        "BEGIN\u{0000}END",
        &"x".repeat(4097),
    ] {
        fs::write(&paths[1], contents).unwrap();
        assert!(scope.capture_sources(owner, &paths).is_err());
    }
    let picked = draft(&r, &path, &v, answer());
    fs::rename(&paths[1], path.with_file_name("retired.h")).unwrap();
    fs::write(&paths[1], HEADER).unwrap();
    assert!(queue(&r, "main", include_sources(approve(&v, &picked)), answer()).is_err());
    assert_eq!(counts(&r), (0, 0));
}

#[tokio::test]
async fn r1061_past_prose_and_new_source_require_separate_approval_and_a_live_authorized_writer() {
    let (mut r, path, earlier, v) = first_file(WIN_SNAPSHOT, 2);
    let picked = draft(&r, &path, &v, turn(&earlier.history));
    let mut wrong = include_sources(approve(&v, &picked));
    wrong["approval"]["known"] = json!([]);
    assert!(queue(&r, "main", wrong, turn(&earlier.history)).is_err());
    let (receipt, pending) = queue(
        &r,
        "main",
        include_sources(approve(&v, &picked)),
        turn(&earlier.history),
    )
    .unwrap();
    assert_eq!(
        receipt["documents"],
        json!([v["conversation"]["added"], picked["added"]])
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
    assert!(body.contains(RUST.trim()) && body.contains(HEADER.trim()));
    assert!(!body.contains("A new public note"));
    fs::write(path.with_file_name("total.rs"), "final change").unwrap();
    assert!(!frame.check(
        &r.f.owner,
        &*r.f.owner.store_guard().unwrap(),
        &r.f.claim,
        &r.f.pin,
        &r.process
    ));
    assert!(!check.current(&r.process, 3));
}
