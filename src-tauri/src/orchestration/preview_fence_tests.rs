use super::*;

fn actor() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", 1)
}

fn args() -> Value {
    json!({"humanConfirmed":true,"bindAddr":"127.0.0.1","serviceKind":"http",
        "ttlSecs":20,"text":"approved disposable text"})
}

fn partial(manager: &Previews) -> (Value, TcpStream, mpsc::Sender<()>, Permit) {
    let (read_tx, read_rx) = mpsc::sync_channel(1);
    let (resume, wait) = mpsc::channel();
    let mut first = true;
    let receipt = manager
        .start_observed(&actor(), &args(), 1, move |_| {
            if first {
                first = false;
                let _ = read_tx.send(());
                // Synchronized on the actual first partial socket read.
                let _ = wait.recv_timeout(Duration::from_secs(2));
            }
        })
        .unwrap();
    let permit = manager
        .active
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .permit
        .clone();
    let port = receipt["allocatedPort"].as_u64().unwrap() as u16;
    let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    write!(
        client,
        "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n",
        receipt["path"].as_str().unwrap()
    )
    .unwrap();
    read_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    (receipt, client, resume, permit)
}

fn finish_without_bytes(client: &mut TcpStream, resume: mpsc::Sender<()>) {
    let _ = client.write_all(b"\r\n");
    resume.send(()).unwrap();
    let mut data = Vec::new();
    match client.read_to_end(&mut data) {
        Ok(_) => {}
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::BrokenPipe
            ) => {}
        Err(e) => panic!("unexpected client result: {e}"),
    }
    assert!(data.is_empty(), "retired response accepted bytes");
}

#[test]
fn r2981_partial_header_stop_fences_actual_write_before_listener_join() {
    let manager = Arc::new(Previews::default());
    let (receipt, mut client, resume, permit) = partial(&manager);
    let id = receipt["serverId"].as_str().unwrap().to_owned();
    let port = receipt["allocatedPort"].as_u64().unwrap() as u16;
    let stop_manager = manager.clone();
    let stop = std::thread::spawn(move || stop_manager.status(&actor(), &id, true));
    // The owner stop is now in flight and must retire the permit before
    // joining the accepted client's worker. Deliver the missing CRLF then.
    let deadline = Instant::now() + Duration::from_secs(2);
    while permit.live() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!permit.live());
    finish_without_bytes(&mut client, resume);
    assert_eq!(stop.join().unwrap().unwrap()["running"], false);
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[test]
fn r2982_epoch_and_shutdown_retire_partial_client_without_join_or_rearming() {
    for permanent in [false, true] {
        let manager = Previews::default();
        let (receipt, mut client, resume, permit) = partial(&manager);
        let port = receipt["allocatedPort"].as_u64().unwrap() as u16;
        // The observer is still blocked: retirement must return without
        // waiting for it or taking the listener state.
        manager.retire(permanent);
        assert!(!permit.live());
        assert!(manager.start(&actor(), &args(), 1).is_err());
        finish_without_bytes(&mut client, resume);
        manager.close();
        assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
        manager.unlock(1);
        assert!(manager.start(&actor(), &args(), 1).is_err());
        manager.unlock(2);
        assert!(!permit.live());
        let next = manager.start(&actor(), &args(), 2);
        if permanent {
            assert!(next.is_err());
        } else {
            let next = next.unwrap();
            assert_ne!(next["serverId"], receipt["serverId"]);
            // Dropping or revoking the old permit must never affect the new one.
            permit.revoke();
            assert_eq!(
                manager
                    .status(&actor(), next["serverId"].as_str().unwrap(), false)
                    .unwrap()["running"],
                true
            );
        }
        manager.close();
    }
}

#[test]
fn r2983_lease_deadline_blocks_late_socket_write_and_tardy_header_has_absolute_budget() {
    let manager = Previews::default();
    let lease = Arc::new(Lease {
        id: "expired".into(),
        owner: actor().subject,
        epoch: 1,
        until: Instant::now() + Duration::from_millis(20),
    });
    let permit = manager.issue(lease.clone()).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (mut socket, _) = listener.accept().unwrap();
    socket.set_nonblocking(true).unwrap();
    std::thread::sleep(
        lease.until.saturating_duration_since(Instant::now()) + Duration::from_millis(2),
    );
    assert!(!permit.live());
    assert_eq!(
        permit
            .write(
                &mut socket,
                b"disposable",
                Instant::now() + Duration::from_secs(1)
            )
            .unwrap(),
        None
    );
    drop(socket);
    let mut data = Vec::new();
    client.read_to_end(&mut data).unwrap();
    assert!(data.is_empty());
    permit.revoke();

    let manager = Previews::default();
    let (_, mut client, resume, permit) = partial(&manager);
    std::thread::sleep(IO_BUDGET + Duration::from_millis(10));
    finish_without_bytes(&mut client, resume);
    assert!(
        permit.live(),
        "per-client budget is independent of the still-valid lease"
    );
    manager.close();
}

#[test]
fn r2984_valid_owner_and_exact_loopback_get_still_work_and_old_receipt_cannot_stop_new_preview() {
    let manager = Previews::default();
    let receipt = manager.start(&actor(), &args(), 1).unwrap();
    let id = receipt["serverId"].as_str().unwrap();
    let port = receipt["allocatedPort"].as_u64().unwrap() as u16;
    assert!(manager.start(&actor(), &args(), 1).is_err());
    let mut other = actor();
    other.subject = "other-owner".into();
    assert!(manager.status(&other, id, true).is_err());
    assert!(
        manager
            .status(
                &AuthenticatedPrincipal::desktop_human("other", 1),
                id,
                false
            )
            .is_err()
    );
    let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    write!(
        client,
        "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n",
        receipt["path"].as_str().unwrap()
    )
    .unwrap();
    let mut content = String::new();
    client.read_to_string(&mut content).unwrap();
    assert!(content.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(content.ends_with("approved disposable text"));
    assert_eq!(manager.status(&actor(), id, false).unwrap(), receipt);
    manager.status(&actor(), id, true).unwrap();
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    let new = manager.start(&actor(), &args(), 1).unwrap();
    assert_eq!(
        manager.status(&actor(), id, true).unwrap()["running"],
        false
    );
    assert_eq!(
        manager
            .status(&actor(), new["serverId"].as_str().unwrap(), false)
            .unwrap()["running"],
        true
    );
    manager.close();
}
