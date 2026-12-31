//! Exercise the real page listener, paired Driver, binary packets and close
//! sequence without launching CEF or using any external network endpoint.
use super::*;
use std::{
    io::{Cursor, Read, Write},
    sync::{Mutex, mpsc},
    time::{Duration, Instant},
};
use tungstenite::{Message, client::IntoClientRequest};

#[derive(Default)]
struct Fixture {
    commands: Mutex<Vec<String>>,
    reaped: AtomicBool,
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
            (0, [b'O', 1, 0, 0, 0]) => {
                self.note("open");
                self.emit(1, b"open")?;
            }
            (0, b"P") => self.emit(0, b"P")?,
            (0, b"Q") => {
                self.note("shutdown");
                self.emit(0, b"Q")?;
            }
            (1, data) => {
                let value: Value = serde_json::from_slice(data)?;
                let action = value["kind"].as_str().unwrap();
                self.note(action);
                if action == "visibility" {
                    let mut frame = vec![0; 32];
                    frame[..4].copy_from_slice(b"TB\x01\x01");
                    for field in [4, 8, 12, 16, 20] {
                        frame[field] = 1;
                    }
                    frame[28..].copy_from_slice(&[8, 16, 32, 255]);
                    self.emit(1, &frame)?;
                } else if action == "close" {
                    let mut close = [0; 28];
                    close[..4].copy_from_slice(b"TB\x01\x03");
                    close[4] = 2;
                    close[8] = 1;
                    self.emit(1, &close)?;
                    // The engine's private end notification may arrive after
                    // the surface releases its WebSocket on the close receipt.
                    thread::sleep(Duration::from_millis(150));
                    self.emit(1, b"end")?;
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
    fn current(&self) -> bool {
        true
    }
    fn terminate_and_wait(&mut self) -> io::Result<()> {
        self.0.reaped.store(true, Ordering::Release);
        Ok(())
    }
}
impl Platform for Backend {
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
        root: &std::path::Path,
        cache: Option<&std::path::Path>,
    ) -> io::Result<(Driver, Box<dyn EngineLease>)> {
        assert_eq!(destination.as_str(), "https://example.org/");
        assert!(matches!(network, Network::Direct));
        assert_eq!(cache.unwrap(), root.join(owner.identity.to_string()));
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
    let deadline = Instant::now() + Duration::from_secs(4);
    while !fixture.reaped.load(Ordering::Acquire) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(fixture.reaped.load(Ordering::Acquire));
    assert_eq!(
        *fixture.commands.lock().unwrap(),
        ["pair", "open", "visibility", "ack", "close", "shutdown"]
    );
}
