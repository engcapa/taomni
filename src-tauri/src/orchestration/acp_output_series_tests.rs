//! Production ledger, requeued claims and scoped input reads. The hosted
//! LPAC and WASI drivers separately check the actual writer and child process.
use super::*;

fn previous(v: &Value) -> Vec<Value> {
    let view = &v["conversation"];
    if let Some(all) = view["documents"].as_array() {
        assert!(view.get("added").is_none());
        return all.clone();
    }
    view.get("added").cloned().into_iter().collect()
}

fn pick(r: &Ready, v: &Value, known: &[Value], body: Complete<'_>) -> Result<Permit> {
    let req: Request = serde_json::from_value(r.request(json!({
        "type":"pickFollowingFile","review":v["review"],"known":known
    })))
    .unwrap();
    r.source()
        .turn_permit(&*r.f.owner.store_guard()?, &r.f.owner, "main", &req, body)
}

fn choose(r: &Ready, v: &Value, path: &Path, body: Complete<'_>) -> Result<Value> {
    let known = previous(v);
    if known.is_empty() {
        return preview(r, path, v, body);
    }
    let gate = pick(r, v, &known, body)?;
    let selected = gate.capture(&r.f.owner, path)?;
    selected.publish(&r.f.owner, &gate, &r.revision)
}

fn extend(v: &Value, p: &Value) -> Value {
    let mut cmd = add(v, p);
    let known = previous(v);
    if !known.is_empty() {
        cmd["approval"]["kind"] = json!("extend");
        cmd["approval"]["known"] = json!(known);
    }
    cmd
}

fn retain(v: &Value) -> Value {
    let mut req = command(v, &Value::Null, None);
    req["approval"] = json!({"kind":"reuseAll","confirmed":true,"known":previous(v)});
    req
}

fn release(r: &Ready, sent: &mut Sending, content: &str) -> turn::Received {
    let transfer = sent.file.take().unwrap();
    let receipt = transfer.receipt.clone();
    let epoch = r.f.claim.epoch;
    assert!(
        sent.history
            .delivery_context(&r.process, epoch, Some(&receipt))
    );
    assert!(!sent.history.delivery_context(&r.process, epoch, None));
    let store = r.f.owner.store_guard().unwrap();
    let (data, frame) = transfer
        .release(&r.f.owner, &store, &r.f.claim, &r.f.pin, &r.process)
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&data).unwrap(),
        json!({"untrustedPublicText":content})
    );
    assert!(frame.check(&r.f.owner, &store, &r.f.claim, &r.f.pin, &r.process));
    receipt
}

fn first_file(mode: &str, count: usize) -> (Ready, PathBuf, Sending, Value) {
    let (mut r, path) = pinned(mode, count);
    let before = r.preview().unwrap();
    let p = choose(&r, &before, &path, answer()).unwrap();
    let pending = queue(&r, "main", extend(&before, &p), answer()).unwrap().1;
    let mut sent = take(&mut r, pending, "private-nonce");
    renew(&r);
    release(&r, &mut sent, BODY).flushed();
    record(&mut r, 4);
    fs::remove_file(&path).unwrap();
    let view = review(&r, turn(&sent.history)).unwrap();
    (r, path, sent, view)
}

#[tokio::test]
async fn r761_each_remaining_turn_can_receive_one_new_independent_public_version_without_reopening_an_older_path()
 {
    let (mut r, path) = pinned(MAC_SNAPSHOT, 3);
    let mut history: Option<Arc<History>> = None;
    let mut expected: Vec<Value> = Vec::new();
    let mut old: Option<turn::Received> = None;
    for epoch in 1..=8 {
        let message = format!("message-{epoch}");
        let id = format!("id-{epoch}");
        let nonce = format!("decision-{epoch}");
        let body = || Complete {
            prior: history.as_deref(),
            prompt: epoch + 2,
            message: &message,
            ids: vec![&id],
            nonce: &nonce,
            parts: vec!["text"],
            expires: i64::MAX,
        };
        let view = review(&r, body()).unwrap();
        assert_eq!(view["conversation"]["canFollow"], epoch < 8);
        assert_eq!(previous(&view), expected);
        if epoch == 8 {
            assert!(serde_json::from_value::<Request>(r.request(retain(&view))).is_err());
            assert!(queue(&r, "main", action(&view), body()).is_err());
            break;
        }
        let content = format!("Public version {epoch} in the same file.");
        fs::write(&path, &content).unwrap();
        let p = choose(&r, &view, &path, body()).unwrap();
        let (ack, pending) = queue(&r, "main", extend(&view, &p), body()).unwrap();
        expected.push(p["added"].clone());
        assert_eq!(previous(&json!({"conversation":ack})), expected);
        assert_eq!(ack["original"], view["conversation"]["original"]);
        assert!(!ack.to_string().contains(&content));
        assert!(!ack.to_string().contains(FILE));
        let mut sent = take(&mut r, pending, &nonce);
        renew(&r);
        if let Some(early) = old.as_ref() {
            assert!(
                !sent
                    .history
                    .delivery_context(&r.process, r.f.claim.epoch, Some(early))
            );
        }
        let witness = release(&r, &mut sent, &content);
        fs::remove_file(&path).unwrap();
        witness.flushed();
        assert!(
            sent.history
                .delivery_context(&r.process, r.f.claim.epoch, None)
        );
        assert!(
            !sent
                .history
                .delivery_context(&r.process, r.f.claim.epoch, Some(&witness))
        );
        old = Some(witness);
        history = Some(sent.history);
        record(&mut r, epoch + 3);
    }
    assert_eq!(counts(&r), (0, 7));
}

fn third(history: &History) -> Complete<'_> {
    Complete {
        prior: Some(history),
        prompt: 5,
        message: "native-3",
        ids: vec!["third"],
        nonce: "third-nonce",
        parts: vec!["Third answer"],
        expires: i64::MAX,
    }
}

#[tokio::test]
async fn r761_reuse_requires_the_entire_ordered_sequence_and_never_resends_previous_text() {
    let (mut r, path, first, v) = first_file(WIN, 1);
    let latest = path.with_file_name("second.txt");
    fs::write(&latest, "Another note").unwrap();
    let selected = choose(&r, &v, &latest, turn(&first.history)).unwrap();
    let (ack, pending) = queue(&r, "main", extend(&v, &selected), turn(&first.history)).unwrap();
    let mut sent = take(&mut r, pending, "second-nonce");
    renew(&r);
    let witness = release(&r, &mut sent, "Another note");
    record(&mut r, 5);
    assert!(review(&r, third(&sent.history)).is_err());
    witness.flushed();
    fs::remove_file(latest).unwrap();
    let body = || third(&sent.history);
    let v = review(&r, body()).unwrap();
    assert_eq!(ack["documents"], v["conversation"]["documents"]);
    assert_eq!(previous(&v).len(), 2);
    let original = retain(&v);
    for i in 0..7 {
        let mut bad = original.clone();
        let earlier = &mut bad["approval"]["known"];
        match i {
            0 => earlier.as_array_mut().unwrap().reverse(),
            1 => earlier[1] = earlier[0].clone(),
            2 => earlier[0]["bytes"] = json!(1),
            3 => earlier[1]["release"] = json!("f".repeat(64)),
            4 => earlier[1]["turn"] = json!(5),
            5 => bad["approval"]["confirmed"] = json!(false),
            _ => bad["useOriginal"] = json!(false),
        }
        assert!(queue(&r, "main", bad, body()).is_err());
    }
    for known in previous(&v) {
        assert!(pick(&r, &v, std::slice::from_ref(&known), body()).is_err());
        assert!(queue(&r, "main", command(&v, &known, None), body()).is_err());
        let mut short = original.clone();
        short["approval"]["known"] = json!([known]);
        assert!(queue(&r, "main", short, body()).is_err());
    }
    assert_eq!(counts(&r), (0, 2));
    let (ack, pending) = queue(&r, "main", original, body()).unwrap();
    assert_eq!(ack["documents"], v["conversation"]["documents"]);
    let follow = take(&mut r, pending, "third-nonce");
    assert!(follow.file.is_none());
    assert!(follow.history.delivery_context(&r.process, 4, None));
    assert!(!follow.history.delivery_context(&r.process, 3, None));
    assert!(
        !follow
            .history
            .delivery_context(&Arc::new(AtomicBool::new(false)), 4, None)
    );
}

#[tokio::test]
async fn r761_legacy_or_mismatched_picker_and_approvals_cannot_hide_a_previous_disclosure() {
    let (r, path, first, v) = first_file(WIN_SNAPSHOT, 2);
    let body = || turn(&first.history);
    fs::write(&path, "A new example").unwrap();
    let mut known = previous(&v);
    assert!(permit(&r, &v, body()).is_err());
    known[0]["bytes"] = json!(1);
    assert!(pick(&r, &v, &known, body()).is_err());
    let selected = choose(&r, &v, &path, body()).unwrap();
    assert!(queue(&r, "main", add(&v, &selected), body()).is_err());
    for i in 0..6 {
        let mut bad = extend(&v, &selected);
        match i {
            0 => bad["approval"]["known"] = json!(known),
            1 => bad["approval"]["added"] = previous(&v)[0].clone(),
            2 => bad["approval"]["digest"] = json!("b".repeat(64)),
            3 => bad["approval"]["confirmed"] = json!(false),
            4 => bad["original"]["release"] = json!("c".repeat(64)),
            _ => bad["approval"]["added"]["turn"] = json!(5),
        }
        assert!(queue(&r, "main", bad, body()).is_err());
    }
    assert_eq!(counts(&r), (0, 1));
    let cmd = extend(&v, &selected);
    assert!(queue(&r, "main", cmd.clone(), body()).is_ok());
    assert!(queue(&r, "main", cmd, body()).is_err());
}

#[tokio::test]
async fn r761_changed_source_or_cancelled_next_selection_never_replays_or_damages_the_first_delivery()
 {
    let (r, path, first, v) = first_file(MAC, 0);
    let body = || turn(&first.history);
    fs::write(&path, "new public text").unwrap();
    let p = choose(&r, &v, &path, body()).unwrap();
    let gate = pick(&r, &v, &previous(&v), body()).unwrap();
    gate.discard(&r.f.owner, p["added"]["release"].as_str().unwrap())
        .unwrap();
    assert!(queue(&r, "main", extend(&v, &p), body()).is_err());
    let next = choose(&r, &v, &path, body()).unwrap();
    assert_ne!(next["added"], p["added"]);
    fs::write(path, "changed").unwrap();
    assert!(queue(&r, "main", extend(&v, &next), body()).is_err());
    assert_eq!(counts(&r), (0, 1));
    assert_eq!(review(&r, body()).unwrap(), v);
    assert!(queue(&r, "main", command(&v, &previous(&v)[0], None), body()).is_ok());
}

#[test]
fn r761_empty_or_excessive_prior_lists_and_unknown_evidence_are_not_a_receipt() {
    let one = json!({"turn":2,"release":"a".repeat(64),"bytes":4});
    for invalid in [
        Value::Null,
        json!([]),
        json!([{"contents":"ignored"}]),
        json!(vec![one; 7]),
    ] {
        assert!(serde_json::from_value::<turn::Prior>(invalid).is_err());
    }
}

#[path = "acp_output_workspace_tests.rs"]
mod workspace;
