//! Drive the same paired page listener used by an identity route change.
use super::*;

#[test]
fn revocation_drains_only_reviewed_current_pages_and_requires_the_final_exit() {
    for (reviewed, verified, clean, stale, count) in [
        (true, true, true, false, 1),
        (true, true, true, false, 2),
        (true, true, false, false, 1),
        (true, false, false, false, 1),
        (false, true, false, false, 1),
        (true, true, false, true, 1),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let session = crate::Session::open(&temp.path().canonicalize().unwrap()).unwrap();
        let fixture = Arc::new(Fixture {
            reviewed,
            verified,
            fail_exit: !clean,
            ..Default::default()
        });
        let resolve = |address: &str| {
            let mut input = super::super::tests::request(&session);
            input["address"] = json!(address);
            serde_json::from_value::<Request>(input)
                .unwrap()
                .resolve(&session)
                .unwrap()
        };
        let first = resolve("https://example.org/");
        let data = session.store.data_path();
        let root = contexts::Root::claim(data, &first.owner).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let receipts = Arc::new(channel::Retirements::default());
        let mut owners = vec![first];
        if count == 2 {
            owners.push(resolve("https://second.example.org/"));
        }
        let mut clients = vec![];
        let mut workers = vec![];
        for page in owners {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let keys = (Uuid::new_v4(), Uuid::new_v4());
            let engine = Arc::new(Backend(fixture.clone()));
            let (owner, cancel, totals) = (root.clone(), stop.clone(), receipts.clone());
            workers.push(thread::spawn(move || {
                channel::serve(
                    listener,
                    keys,
                    None,
                    None,
                    page,
                    owner,
                    engine,
                    &cancel,
                    &AtomicBool::new(false),
                    &totals,
                )
            }));
            let mut socket = connect(json!({"port":port,"serverProof":keys.0,"token":keys.1}));
            command(
                &mut socket,
                json!({"kind":"visibility","sequence":1,"viewport":1,
                       "visible":true,"width":1,"height":1}),
            );
            assert_eq!(&socket.read().unwrap().into_data()[..4], b"TB\x01\x01");
            clients.push(socket);
        }
        drop(root);
        fixture.stale.store(stale, Ordering::Release);
        stop.store(true, Ordering::Release);
        // Keep every original WebView connected and try to post one more
        // valid command. Only the host may now force the native close.
        for socket in &mut clients {
            let ack = json!({"kind":"ack","sequence":2,"viewport":1,"frame":1});
            let _ = socket.send(Message::binary(serde_json::to_vec(&ack).unwrap()));
        }
        for worker in workers {
            assert_eq!(worker.join().unwrap().is_ok(), clean);
        }
        assert_reaped(&fixture);
        let commands = fixture.commands.lock().unwrap();
        let occurrences = |item| {
            commands
                .iter()
                .filter(|entry| entry.as_str() == item)
                .count()
        };
        let draining = reviewed && verified && !stale;
        let closed = if draining { count } else { 0 };
        assert_eq!(occurrences("ack"), 0);
        assert_eq!(occurrences("close"), closed);
        assert_eq!(occurrences("shutdown"), usize::from(draining));
        // A revoked surface is never a user close, even on a clean exit.
        assert_eq!(receipts.snapshot(), json!({"closed":0,"shutdown":0}));
        assert_eq!(data.join(".cef-owner").exists(), !clean);
    }
}

const RECEIVED: usize = 2 * 1024 * 1024;
const TOTAL: usize = RECEIVED + 128;
const URL: &str = "https://example.org/sample.bin";

impl Engine {
    fn report(&self, value: Value) -> io::Result<()> {
        self.emit(1, &[&b"D"[..], &serde_json::to_vec(&value)?].concat())
    }

    pub(super) fn stage(&self, path: &[u8]) -> io::Result<()> {
        std::fs::write(std::str::from_utf8(path).unwrap(), vec![42; RECEIVED])?;
        self.note("receiving");
        self.report(json!({"event":"receiving","id":1,"received":RECEIVED,"total":TOTAL}))
    }

    pub(super) fn transfer_event(&self, action: &str) -> io::Result<()> {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        use sha2::{Digest, Sha256};
        if action == "ack" {
            let digest = STANDARD.encode(Sha256::digest(vec![42; TOTAL]));
            self.report(
                json!({"event":"begin","id":1,"original":URL,"address":URL,"received":0,
                "total":TOTAL,"digest":format!("sha-256=:{digest}:"),"tag":"\"immutable\""}),
            )?;
        } else if action == "close" {
            self.note("cancel-original");
            self.report(json!({"event":"cancelled","id":1,"received":RECEIVED,"total":TOTAL}))?;
        }
        Ok(())
    }
}

#[test]
fn revoked_download_closes_before_explicit_range_rebind_on_the_next_route() {
    use crate::downloads::live::{Action, Operation, Registry};

    let temp = tempfile::tempdir().unwrap();
    let session = crate::Session::open(&temp.path().canonicalize().unwrap()).unwrap();
    let page = serde_json::from_value::<Request>(super::super::tests::request(&session))
        .unwrap()
        .resolve(&session)
        .unwrap();
    let owner = page.owner.clone();
    let identity = owner.identity.to_string();
    let data = session.store.data_path();
    let root = contexts::Root::claim(data, &owner).unwrap();
    let mut registry = Registry::default();
    let downloads = registry.attach(data, &owner);
    let fixture = Arc::new(Fixture {
        transfer: true,
        reviewed: true,
        verified: true,
        ..Default::default()
    });
    let engine = Arc::new(Backend(fixture.clone()));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let keys = (Uuid::new_v4(), Uuid::new_v4());
    let stop = Arc::new(AtomicBool::new(false));
    let cancel = stop.clone();
    let worker = thread::spawn(move || {
        channel::serve(
            listener,
            keys,
            Some(downloads),
            None,
            page,
            root,
            engine,
            &cancel,
            &AtomicBool::new(false),
            &channel::Retirements::default(),
        )
    });
    let mut client = connect(json!({"port":port,"serverProof":keys.0,"token":keys.1}));
    command(
        &mut client,
        json!({"kind":"visibility","sequence":1,"viewport":1,
        "visible":true,"width":1,"height":1}),
    );
    assert_eq!(&client.read().unwrap().into_data()[..4], b"TB\x01\x01");
    command(
        &mut client,
        json!({"kind":"ack","sequence":2,"viewport":1,"frame":1}),
    );
    let until = Instant::now() + Duration::from_secs(6);
    while registry.snapshot(&identity)[0]["received"] != RECEIVED {
        assert!(!worker.is_finished() && Instant::now() < until);
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(registry.active_count(&identity), 1);
    stop.store(true, Ordering::Release);
    worker.join().unwrap().unwrap();
    assert_reaped(&fixture);
    assert_eq!(
        *fixture.commands.lock().unwrap(),
        [
            "pair",
            "open",
            "visibility",
            "ack",
            "receiving",
            "close",
            "cancel-original",
            "shutdown"
        ]
    );
    assert!(!data.join(".cef-owner").exists());
    let task = registry.snapshot(&identity)[0].clone();
    assert_eq!(task["phase"], "paused");
    assert_eq!(task["received"], RECEIVED);
    assert_eq!(task["waitingForPage"], true);
    assert_eq!(task["resumable"], false);
    let resume = || Operation {
        host_instance: owner.host,
        identity_id: owner.identity,
        id: serde_json::from_value(task["id"].clone()).unwrap(),
        revision: task["revision"].as_u64().unwrap(),
        operation: Action::Resume,
    };
    assert_eq!(registry.control(resume()), Err("download-owner"));
    let next = Owner {
        surface: Uuid::new_v4(),
        route_revision: owner.route_revision + 1,
        ..owner
    };
    let mut transfer = registry.attach(data, &next);
    transfer.activate().unwrap();
    assert!(transfer.pending().unwrap().is_none());
    registry.control(resume()).unwrap();
    let command = transfer.pending().unwrap().unwrap();
    assert_eq!(&command[..2], b"DN");
    assert_eq!(
        serde_json::from_slice::<Value>(&command[6..]).unwrap(),
        json!({"address":URL,"range":format!("bytes={RECEIVED}-"),"tag":"\"immutable\""})
    );
    assert!(transfer.pending().unwrap().is_none());
}

#[test]
fn forced_unmount_and_disconnected_windows_drain_receipts_before_reentry() {
    let temp = tempfile::tempdir().unwrap();
    let mut session = crate::Session::open(&temp.path().canonicalize().unwrap()).unwrap();
    let fixture = Arc::new(Fixture::default());
    session.pages.platform = Some(Arc::new(Backend(fixture.clone())));
    for turn in 0..4 {
        fixture.reaped.store(false, Ordering::Release);
        let mut tabs = [attach(&mut session, 1), attach(&mut session, 2)];
        for socket in &mut tabs {
            command(
                socket,
                json!({"kind":"visibility","sequence":1,"viewport":1,
                "visible":true,"width":1,"height":1}),
            );
            let frame = socket.read().unwrap().into_data();
            assert_eq!(&frame[..4], b"TB\x01\x01");
            command(
                socket,
                json!({"kind":"ack","sequence":2,"viewport":1,"frame":1}),
            );
        }
        let [mut first, mut last] = tabs;
        command(
            &mut first,
            json!({"kind":"close","sequence":3,"viewport":1,"force":true}),
        );
        first.close(None).unwrap();
        drop(first);
        session
            .pages
            .workers
            .remove(0)
            .handle
            .join()
            .unwrap()
            .unwrap();
        assert!(!fixture.reaped.load(Ordering::Acquire));
        assert!(session.pages.ready());
        if matches!(turn, 0 | 2) {
            command(
                &mut last,
                json!({"kind":"close","sequence":3,"viewport":1,"force":true}),
            );
        }
        if turn != 3 {
            last.close(None).unwrap();
        } // Otherwise the native window disappeared without a WebSocket close frame.
        drop(last);
        assert_reaped(&fixture);
        session
            .pages
            .workers
            .remove(0)
            .handle
            .join()
            .unwrap()
            .unwrap();
        assert!(!session.store.data_path().join(".cef-owner").exists());
        assert!(session.pages.ready());
    }
    let calls = fixture.commands.lock().unwrap();
    assert_eq!(calls.iter().filter(|s| s.as_str() == "shutdown").count(), 4);
    assert_eq!(calls.iter().filter(|s| s.as_str() == "close").count(), 8);
}
