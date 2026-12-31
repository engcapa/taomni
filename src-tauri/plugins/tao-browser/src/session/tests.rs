use super::*;

fn owner() -> Owner {
    Owner {
        host: Uuid::new_v4(),
        generation: 3,
        window: Uuid::new_v4(),
        surface: Uuid::new_v4(),
        identity: Uuid::new_v4(),
        route_revision: 6,
    }
}

fn reply(id: u32, bytes: &[u8]) -> io::Result<Vec<u8>> {
    Ok([id.to_le_bytes().as_slice(), bytes].concat())
}

fn paired(principal: &Owner, now: Instant) -> Session<Vec<u8>> {
    let mut session = Session::start(vec![], principal.clone(), now).unwrap();
    let bytes = std::mem::take(&mut session.writer);
    assert_eq!(bytes.len(), 25);
    assert_eq!(&bytes[..9], &[21, 0, 0, 0, 0, 0, 0, 0, b'H']);
    let hello = Session::<Vec<u8>>::read(&mut bytes.as_slice());
    assert_eq!(session.accept(hello, now).unwrap(), Event::Paired);
    session
}

#[test]
fn handles_are_native_monotone_and_owned_by_exact_surface() {
    let now = Instant::now();
    let a = owner();
    let mut b = a.clone();
    b.surface = Uuid::new_v4();
    let mut session = paired(&a, now);
    session.open(a.clone(), now).unwrap();
    assert_eq!(session.writer, [9, 0, 0, 0, 0, 0, 0, 0, b'O', 1, 0, 0, 0]);
    assert!(session.send(&a, b"premature", now).is_err());
    assert!(session.open(a.clone(), now).is_err());
    assert!(session.open(owner(), now).is_err());
    assert_eq!(
        session.accept(reply(1, b"open"), now).unwrap(),
        Event::Opened(a.clone())
    );
    session.open(b.clone(), now).unwrap();
    assert_eq!(
        session.accept(reply(2, b"open"), now).unwrap(),
        Event::Opened(b.clone())
    );
    let mut stale = b.clone();
    stale.route_revision += 1;
    assert!(session.send(&stale, b"test", now).is_err());
    session.writer.clear();
    session.send(&b, b"Q", now).unwrap();
    assert_eq!(session.writer, [5, 0, 0, 0, 2, 0, 0, 0, b'Q']);
    let mut event = vec![0; 28];
    event[..4].copy_from_slice(b"TB\x01\x03");
    assert_eq!(
        session.accept(reply(1, &event), now).unwrap(),
        Event::Page(a.clone(), event)
    );
    assert_eq!(
        session.accept(reply(1, b"end"), now).unwrap(),
        Event::Disconnected(a.clone())
    );
    assert!(session.send(&a, b"stale", now).is_err());
    session.open(a, now).unwrap();
    assert_eq!(session.last, 3);
    assert!(session.accept(reply(1, b"open"), now).is_err());
    assert!(session.bindings.is_empty());
}

#[test]
fn handshake_truncation_timeout_and_shutdown_are_terminal() {
    let now = Instant::now();
    let a = owner();
    let mut bad = Session::start(vec![], a.clone(), now).unwrap();
    assert!(bad.accept(reply(0, b"H"), now).is_err());
    assert!(bad.open(a.clone(), now).is_err());
    for size in [0, 4, 5, u32::MAX] {
        let mut session = paired(&a, now);
        let input = Session::<Vec<u8>>::read(&mut size.to_le_bytes().as_slice());
        assert!(session.accept(input, now).is_err());
        assert!(session.heartbeat(now).is_err());
    }
    let mut session = paired(&a, now);
    session.heartbeat(now).unwrap();
    assert!(session.heartbeat(now).is_err());
    let later = now + Duration::from_secs(3);
    assert_eq!(
        session.accept(reply(0, b"P"), later).unwrap(),
        Event::Heartbeat
    );
    assert!(session.check_deadline(now + TIMEOUT).is_ok());
    assert!(session.check_deadline(later + TIMEOUT).is_err());
    let mut session = paired(&a, now);
    session.stop(now).unwrap();
    assert!(session.open(a, now).is_err());
    assert_eq!(
        session.accept(reply(0, b"Q"), now).unwrap(),
        Event::Shutdown
    );
    assert!(session.heartbeat(now).is_err());
}
