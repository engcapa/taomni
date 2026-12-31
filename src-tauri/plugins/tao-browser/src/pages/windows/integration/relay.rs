//! The only TCP peers are the real Rust relay and a disposable upstream on
//! 127.0.0.1. The upstream consumes the destination as bytes and never dials.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    sync::atomic::AtomicU16,
};
use zeroize::{Zeroize, Zeroizing};

const HOST: &str = "taomni-dns.invalid";
const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;
const DEADLINE: Duration = Duration::from_secs(3);

pub(super) struct Upstream {
    kind: &'static str,
    port: u16,
    relay: AtomicU16,
}

impl Upstream {
    pub fn route(&self) -> AppPolicy<'_> {
        AppPolicy::Configured(Route::Proxy {
            kind: self.kind,
            host: "127.0.0.1",
            port: self.port,
            username: "qa",
            password: "fixture",
        })
    }
    pub fn observe_port(&self, port: u16) {
        assert_ne!(port, self.port);
        assert_ne!(port, 0);
        assert_eq!(self.relay.swap(port, Ordering::AcqRel), 0);
    }
}

fn head(stream: &mut TcpStream) -> String {
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"\r\n\r\n") {
        assert!(bytes.len() < 4096);
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        bytes.push(byte[0]);
    }
    String::from_utf8(bytes).unwrap()
}

fn dial(port: u16) -> TcpStream {
    let stream = TcpStream::connect_timeout(&SocketAddr::from((LOCAL, port)), DEADLINE).unwrap();
    stream.set_read_timeout(Some(DEADLINE)).unwrap();
    stream.set_write_timeout(Some(DEADLINE)).unwrap();
    stream
}

pub(super) fn exercise(control: &mut File) {
    let mut raw = [0; 2];
    control.read_exact(&mut raw).unwrap();
    let port = u16::from_le_bytes(raw);
    let mut approval = Zeroizing::new([0u8; 97]);
    control.read_exact(approval.as_mut()).unwrap();
    assert!(approval[0] == b'G' && approval[1..].iter().all(u8::is_ascii_hexdigit));

    let request = format!("CONNECT {HOST}:443 HTTP/1.1\r\nHost: {HOST}:443\r\n");
    let mut unauthenticated = dial(port);
    write!(unauthenticated, "{request}\r\n").unwrap();
    let challenge = head(&mut unauthenticated);
    let realm = std::str::from_utf8(&approval[1..33]).unwrap();
    assert!(challenge.starts_with("HTTP/1.1 407 "));
    assert!(
        challenge.lines().any(|line| line
            == format!("Proxy-Authenticate: Basic realm=\"{RELAY_REALM_PREFIX}{realm}\""))
    );
    drop(unauthenticated);

    let mut credentials = [0u8; 65];
    credentials[..32].copy_from_slice(&approval[33..65]);
    credentials[32] = b':';
    credentials[33..].copy_from_slice(&approval[65..]);
    let response = Zeroizing::new(STANDARD.encode(credentials));
    credentials.zeroize();
    let mut tunnel = dial(port);
    write!(
        tunnel,
        "{request}Proxy-Authorization: Basic {}\r\n\r\n",
        response.as_str()
    )
    .unwrap();
    assert!(head(&mut tunnel).starts_with("HTTP/1.1 200 "));
    tunnel.write_all(b"page").unwrap();
    let mut reply = [0; 4];
    tunnel.read_exact(&mut reply).unwrap();
    assert_eq!(&reply, b"echo");
}

fn receive(stream: &mut TcpStream, expected: &[u8]) {
    let mut observed = vec![0; expected.len()];
    stream.read_exact(&mut observed).unwrap();
    assert!(observed == expected);
}

fn serve(listener: TcpListener, kind: &str) {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + DEADLINE;
    let mut stream = loop {
        match listener.accept() {
            Ok((stream, peer)) if peer.ip() == LOCAL => break stream,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(3))
            }
            _ => panic!("expected exactly one loopback connection"),
        }
    };
    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(DEADLINE)).unwrap();
    stream.set_write_timeout(Some(DEADLINE)).unwrap();
    match kind {
        "http" => {
            let request = head(&mut stream);
            assert!(request.starts_with(&format!("CONNECT {HOST}:443 HTTP/1.1\r\n")));
            let auth = request
                .lines()
                .filter(|line| line.starts_with("Proxy-Authorization:"))
                .collect::<Vec<_>>();
            let expected = format!(
                "Proxy-Authorization: Basic {}",
                STANDARD.encode("qa:fixture")
            );
            assert!(auth == [expected.as_str()]);
            stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
        }
        "socks5" => {
            receive(&mut stream, &[5, 2, 0, 2]);
            stream.write_all(&[5, 2]).unwrap();
            receive(&mut stream, b"\x01\x02qa\x07fixture");
            stream.write_all(&[1, 0]).unwrap();
            receive(&mut stream, &[5, 1, 0, 3, HOST.len() as u8]);
            receive(&mut stream, HOST.as_bytes());
            receive(&mut stream, &443u16.to_be_bytes());
            stream.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0]).unwrap();
        }
        _ => panic!("unexpected upstream"),
    }
    receive(&mut stream, b"page");
    stream.write_all(b"echo").unwrap();
    assert!(
        listener
            .accept()
            .is_err_and(|e| e.kind() == io::ErrorKind::WouldBlock)
    );
}

#[test]
fn application_proxy_handshake_and_hostname_survive_the_control_pipe_and_stop_on_close() {
    for kind in ["http", "socks5"] {
        let tmp = tempfile::tempdir().unwrap();
        let mut session = crate::Session::open(&tmp.path().canonicalize().unwrap()).unwrap();
        session.settings.profile.identities[0].preferences.network = Network::Application;
        let listener = TcpListener::bind((LOCAL, 0)).unwrap();
        let fixture = Arc::new(Fixture {
            generation: session.pages.generation,
            launches: AtomicUsize::new(0),
            exits: Arc::default(),
            upstream: Some(Upstream {
                kind,
                port: listener.local_addr().unwrap().port(),
                relay: AtomicU16::new(0),
            }),
        });
        session
            .pages
            .bind(Arc::new(Windows(fixture.clone())))
            .unwrap();
        let upstream = thread::spawn(move || serve(listener, kind));
        close_after_paint(&mut session, true);
        upstream.join().unwrap();
        assert_eq!(*fixture.exits.lock().unwrap(), [0]);
        let port = fixture
            .upstream
            .as_ref()
            .unwrap()
            .relay
            .load(Ordering::Acquire);
        assert!(port > 0);
        assert!(
            TcpStream::connect_timeout(
                &SocketAddr::from((LOCAL, port)),
                Duration::from_millis(200)
            )
            .is_err()
        );
    }
}
