//! Exercise the real page listener, paired Driver, binary packets and close
//! sequence without launching CEF or using any external network endpoint.
use super::*;
use std::{
    io::{Cursor, Read, Write},
    sync::{Mutex, mpsc},
    time::{Duration, Instant},
};
use tungstenite::{Message, client::IntoClientRequest};

#[cfg(target_os = "linux")]
mod revocation;

#[derive(Default)]
struct Fixture {
    commands: Mutex<Vec<String>>,
    reaped: AtomicBool,
    lose_first: bool,
    fail_exit: bool,
    confirmed_retirement: bool,
    reviewed: bool,
    verified: bool,
}
struct Reader(mpsc::Receiver<Vec<u8>>, Cursor<Vec<u8>>);
impl Read for Reader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.1.position() == self.1.get_ref().len() as u64 {
            let Ok(data) = self.0.recv_timeout(Duration::from_secs(4)) else {
                return Ok(0);
            };
            self.1 = Cursor::new(data);
        }
        self.1.read(out)
    }
}
struct Engine {
    tx: mpsc::Sender<Vec<u8>>,
    state: Arc<Fixture>,
}

impl Engine {
    fn emit(&self, id: u32, payload: &[u8]) -> io::Result<()> {
        let size = ((payload.len() + 4) as u32).to_le_bytes();
        self.tx
            .send([&size[..], &id.to_le_bytes(), payload].concat())
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
    fn note(&self, action: &str) {
        self.state.commands.lock().unwrap().push(action.to_owned());
    }
}

impl Write for Engine {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let id = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        let message = &bytes[8..];
        match (id, message) {
            (0, [b'H', ..]) => {
                self.note("pair");
                self.emit(0, message)?;
            }
            (0, [b'O', page @ 1..=2, 0, 0, 0]) => {
                self.note(if *page == 1 { "open" } else { "open-2" });
                self.emit(u32::from(*page), b"open")?;
            }
            (0, b"P") => self.emit(0, b"P")?,
            (0, b"Q") => {
                self.note("shutdown");
                self.emit(0, b"Q")?;
            }
            (1, [b'T', 2, 0, 0, 0]) if self.state.lose_first => {
                self.note("drain-first");
                self.emit(id, b"end")?;
            }
            (1 | 2, data) => {
                let value: Value = serde_json::from_slice(data)?;
                let action = value["kind"].as_str().unwrap();
                self.note(action);
                if action == "visibility" {
                    let mut frame = vec![0; 32];
                    frame[..4].copy_from_slice(b"TB\x01\x01");
                    for field in [4, 8, 12, 16, 20] {
                        frame[field] = 1;
                    }
                    frame[28..].copy_from_slice(&[8 * id as u8, 16, 32, 255]);
                    self.emit(id, &frame)?;
                } else if id == 1 && action == "ack" && self.state.lose_first {
                    let mut loss = [0; 28];
                    loss[..4].copy_from_slice(b"TB\x01\x0c");
                    loss[4] = 2;
                    loss[8] = 1;
                    self.emit(id, &loss)?;
                } else if action == "close" {
                    if self.state.reviewed {
                        assert_eq!(value["force"], true);
                    }
                    let mut close = [0; 28];
                    close[..4].copy_from_slice(b"TB\x01\x03");
                    close[4] = 2;
                    close[8] = 1;
                    self.emit(id, &close)?;
                    // The engine's private end notification may arrive after
                    // the surface releases its WebSocket on the close receipt.
                    thread::sleep(Duration::from_millis(150));
                    self.emit(id, b"end")?;
                }
            }
            _ => return Err(io::ErrorKind::InvalidData.into()),
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Backend(Arc<Fixture>);
impl EngineLease for Backend {
    fn sandbox_verified(&self) -> bool {
        self.0.verified
    }
    fn current(&self) -> bool {
        true
    }
    fn reserve(&mut self, id: u32, _: &Owner, destination: &url::Url) -> io::Result<()> {
        assert_eq!(id, 2);
        assert_eq!(destination.as_str(), "https://second.example.org/");
        self.0.commands.lock().unwrap().push("reserve-2".into());
        Ok(())
    }
    fn terminate_and_wait(&mut self) -> io::Result<()> {
        self.0.reaped.store(true, Ordering::Release);
        if self.0.fail_exit {
            return Err(io::Error::other("browser-abnormal-exit"));
        }
        Ok(())
    }
    fn retirement_verified(&self) -> bool {
        self.0.confirmed_retirement && self.0.reaped.load(Ordering::Acquire)
    }
}
impl Platform for Backend {
    fn reviewed_launch(&self) -> bool {
        self.0.reviewed
    }
    fn current(&self, _: Uuid) -> bool {
        true
    }
    fn route(&self, _: &Network) -> Result<&'static str, RpcError> {
        Ok("direct")
    }
    fn start(
        &self,
        owner: &Owner,
        destination: &url::Url,
        network: &Network,
        context: &contexts::Context,
    ) -> io::Result<(Driver, Box<dyn EngineLease>)> {
        assert_eq!(destination.as_str(), "https://example.org/");
        assert!(matches!(network, Network::Direct));
        assert_eq!(
            context.cache().unwrap(),
            context.root().join(owner.identity.to_string())
        );
        let (tx, rx) = mpsc::channel();
        let driver = Driver::attach(
            owner.clone(),
            Reader(rx, Cursor::default()),
            Engine {
                tx,
                state: self.0.clone(),
            },
            Instant::now(),
        )?;
        Ok((driver, Box::new(Backend(self.0.clone()))))
    }
}

#[test]
fn page_receipt_precedes_socket_disposal_and_confirmed_engine_shutdown() {
    let temp = tempfile::tempdir().unwrap();
    let mut session = crate::Session::open(&temp.path().canonicalize().unwrap()).unwrap();
    let fixture = Arc::new(Fixture::default());
    session.pages.platform = Some(Arc::new(Backend(fixture.clone())));
    let input = super::tests::request(&session);
    let ticket = session
        .handle("browser/openPage", input, || Ok(()))
        .unwrap();
    let host = format!("127.0.0.1:{}", ticket["port"]);
    let mut request = format!("ws://{host}/page").into_client_request().unwrap();
    request
        .headers_mut()
        .insert("origin", "http://tauri.localhost".parse().unwrap());
    let peer = std::net::TcpStream::connect(&host).unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
    let (mut socket, _) = tungstenite::client(request, peer).unwrap();
    assert_eq!(
        socket.read().unwrap().into_text().unwrap().as_str(),
        ticket["serverProof"]
    );
    socket
        .send(Message::text(ticket["token"].as_str().unwrap()))
        .unwrap();
    assert_eq!(socket.read().unwrap(), Message::text("ready"));
    let events = [
        json!({"kind":"visibility","sequence":1,"viewport":1,"visible":true,"width":1,"height":1}),
        json!({"kind":"ack","sequence":2,"viewport":1,"frame":1}),
        json!({"kind":"close","sequence":3,"viewport":1,"force":false}),
    ];
    for (i, event) in events.into_iter().enumerate() {
        socket
            .send(Message::binary(serde_json::to_vec(&event).unwrap()))
            .unwrap();
        if i == 0 {
            let frame = socket.read().unwrap().into_data();
            assert_eq!(&frame[28..], &[8, 16, 32, 255]);
        }
    }
    let close = socket.read().unwrap().into_data();
    assert_eq!(&close[..4], b"TB\x01\x03");
    drop(socket);
    assert_reaped(&fixture);
    assert_eq!(
        *fixture.commands.lock().unwrap(),
        ["pair", "open", "visibility", "ack", "close", "shutdown"]
    );
}

fn assert_reaped(fixture: &Fixture) {
    let deadline = Instant::now() + Duration::from_secs(4);
    while !fixture.reaped.load(Ordering::Acquire) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(fixture.reaped.load(Ordering::Acquire));
}

pub(super) type Socket = tungstenite::WebSocket<std::net::TcpStream>;

pub(super) fn attach(session: &mut crate::Session, index: u8) -> Socket {
    let mut input = super::tests::request(session);
    if index == 2 {
        input["address"] = json!("https://second.example.org/");
        input["tabId"] = json!("work/2");
    }
    let ticket = session
        .handle("browser/openPage", input, || Ok(()))
        .unwrap();
    connect(ticket)
}

fn connect(ticket: Value) -> Socket {
    let authority = format!("127.0.0.1:{}", ticket["port"]);
    let mut request = format!("ws://{authority}/page")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("origin", "http://tauri.localhost".parse().unwrap());
    let peer = std::net::TcpStream::connect(authority).unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
    let (mut socket, _) = tungstenite::client(request, peer).unwrap();
    assert_eq!(
        socket.read().unwrap().into_text().unwrap().as_str(),
        ticket["serverProof"]
    );
    socket
        .send(Message::text(ticket["token"].as_str().unwrap()))
        .unwrap();
    assert_eq!(socket.read().unwrap(), Message::text("ready"));
    socket
}

pub(super) fn command(socket: &mut Socket, message: Value) {
    socket
        .send(Message::binary(serde_json::to_vec(&message).unwrap()))
        .unwrap();
}

#[test]
fn renderer_loss_drains_only_its_page_without_a_false_normal_close() {
    let temp = tempfile::tempdir().unwrap();
    let mut session = crate::Session::open(&temp.path().canonicalize().unwrap()).unwrap();
    let fixture = Arc::new(Fixture {
        lose_first: true,
        ..Default::default()
    });
    session.pages.platform = Some(Arc::new(Backend(fixture.clone())));
    let mut first = attach(&mut session, 1);
    let mut second = attach(&mut session, 2);
    for (socket, red) in [(&mut first, 8), (&mut second, 16)] {
        command(
            socket,
            json!({"kind":"visibility","sequence":1,"viewport":1,
            "visible":true,"width":1,"height":1}),
        );
        assert_eq!(
            &socket.read().unwrap().into_data()[28..],
            &[red, 16, 32, 255]
        );
        command(
            socket,
            json!({"kind":"ack","sequence":2,"viewport":1,"frame":1}),
        );
        if red == 8 {
            assert_eq!(&socket.read().unwrap().into_data()[..4], b"TB\x01\x0c");
        }
    }
    assert!(!fixture.reaped.load(Ordering::Acquire));
    assert_eq!(
        session.pages.retirements(),
        json!({"closed":0,"shutdown":0})
    );
    command(
        &mut second,
        json!({"kind":"close","sequence":3,"viewport":1,"force":false}),
    );
    assert_eq!(&second.read().unwrap().into_data()[..4], b"TB\x01\x03");
    drop((first, second));
    for worker in session.pages.workers.drain(..) {
        worker.handle.join().unwrap().unwrap();
    }
    assert_eq!(
        session.pages.retirements(),
        json!({"closed":1,"shutdown":1})
    );
    assert!(session.pages.ready());
    assert_eq!(
        fixture
            .commands
            .lock()
            .unwrap()
            .iter()
            .filter(|s| *s == "drain-first")
            .count(),
        1
    );
}

#[test]
fn abnormal_exit_requires_independent_proof_and_never_records_clean_shutdown() {
    for confirmed_retirement in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let mut session = crate::Session::open(&temp.path().canonicalize().unwrap()).unwrap();
        let fixture = Arc::new(Fixture {
            fail_exit: true,
            confirmed_retirement,
            ..Default::default()
        });
        session.pages.platform = Some(Arc::new(Backend(fixture.clone())));
        let mut socket = attach(&mut session, 1);
        command(
            &mut socket,
            json!({"kind":"visibility","sequence":1,"viewport":1,
            "visible":true,"width":1,"height":1}),
        );
        assert_eq!(&socket.read().unwrap().into_data()[..4], b"TB\x01\x01");
        command(
            &mut socket,
            json!({"kind":"ack","sequence":2,"viewport":1,"frame":1}),
        );
        command(
            &mut socket,
            json!({"kind":"close","sequence":3,"viewport":1,"force":false}),
        );
        assert_eq!(&socket.read().unwrap().into_data()[..4], b"TB\x01\x03");
        drop(socket);
        let worker = session.pages.workers.pop().unwrap();
        assert!(worker.handle.join().unwrap().is_err());
        assert_eq!(
            session.pages.retirements(),
            json!({"closed":1,"shutdown":0})
        );
        assert_eq!(session.pages.ready(), confirmed_retirement);
        assert_eq!(
            session.store.data_path().join(".cef-owner").exists(),
            !confirmed_retirement
        );
    }
}

#[test]
fn two_tabs_share_one_engine_and_release_it_only_after_both_close() {
    let temp = tempfile::tempdir().unwrap();
    let mut session = crate::Session::open(&temp.path().canonicalize().unwrap()).unwrap();
    let fixture = Arc::new(Fixture::default());
    session.pages.platform = Some(Arc::new(Backend(fixture.clone())));
    let mut first = attach(&mut session, 1);
    let mut second = attach(&mut session, 2);
    for socket in [&mut first, &mut second] {
        command(
            socket,
            json!({"kind":"visibility","sequence":1,"viewport":1,
                               "visible":true,"width":1,"height":1}),
        );
    }
    // Read in the opposite order to catch a shared queue without ownership checks.
    for (socket, red) in [(&mut second, 16), (&mut first, 8)] {
        assert_eq!(
            &socket.read().unwrap().into_data()[28..],
            &[red, 16, 32, 255]
        );
        command(
            socket,
            json!({"kind":"ack","sequence":2,"viewport":1,"frame":1}),
        );
    }
    let close = json!({"kind":"close","sequence":3,"viewport":1,"force":false});
    command(&mut first, close.clone());
    assert_eq!(&first.read().unwrap().into_data()[..4], b"TB\x01\x03");
    drop(first);
    let deadline = Instant::now() + Duration::from_secs(3);
    while !session.pages.workers[0].handle.is_finished() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(session.pages.workers[0].handle.is_finished());
    assert!(!fixture.reaped.load(Ordering::Acquire));
    let marker = session.store.data_path().join(".cef-owner");
    assert!(marker.is_file());
    command(&mut second, close);
    assert_eq!(&second.read().unwrap().into_data()[..4], b"TB\x01\x03");
    drop(second);
    assert_reaped(&fixture);
    for worker in session.pages.workers.drain(..) {
        worker.handle.join().unwrap().unwrap();
    }
    // The desktop may stop an idle host without ever dropping the session.
    assert!(!marker.exists());
    assert!(session.pages.ready());
    let calls = fixture.commands.lock().unwrap();
    assert_eq!(&calls[..4], ["pair", "open", "reserve-2", "open-2"]);
    assert_eq!(calls.iter().filter(|s| s.as_str() == "shutdown").count(), 1);
    assert_eq!(calls.last().unwrap(), "shutdown");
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
