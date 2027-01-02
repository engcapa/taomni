//! Drive the same paired page listener used by an identity route change.
use super::*;

#[test]
fn revocation_drains_only_reviewed_current_pages_and_requires_the_final_exit() {
    for (reviewed, verified, clean, count) in [
        (true, true, true, 1),
        (true, true, true, 2),
        (true, true, false, 1),
        (true, false, false, 1),
        (false, true, false, 1),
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
        let draining = reviewed && verified;
        let closed = if draining { count } else { 0 };
        assert_eq!(occurrences("ack"), 0);
        assert_eq!(occurrences("close"), closed);
        assert_eq!(occurrences("shutdown"), usize::from(draining));
        // A revoked surface is never a user close, even on a clean exit.
        assert_eq!(receipts.snapshot(), json!({"closed":0,"shutdown":0}));
        assert_eq!(data.join(".cef-owner").exists(), !clean);
    }
}
