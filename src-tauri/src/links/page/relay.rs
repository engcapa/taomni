//! The verified SDK host gets a one-use local challenge, never the upstream
//! credential. One socket ties forwarding to one live engine. Losing either
//! side closes every tunnel. Neither proof is returned to the WebView.
use super::{DENIED, application::Snapshot};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};
use taomni_browser_routing::{launch::RelayOffer, proxy_challenge::RELAY_REALM_PREFIX};
use taomni_egress_forwarder::{LocalProxyForwarder, Route};
use uuid::Uuid;
use zeroize::Zeroizing;

fn denied() -> io::Error {
    io::Error::other("browser-relay-closed")
}

fn serve(
    listener: TcpListener,
    offer: RelayOffer,
    launch: Uuid,
    snapshot: Snapshot,
) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(12);
    let mut stream = loop {
        match listener.accept() {
            Ok((socket, address)) if address.ip() == Ipv4Addr::LOCALHOST => break socket,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10));
            }
            _ => return Err(denied()),
        }
    };
    drop(listener);
    let deadline = Some(Duration::from_secs(2));
    stream.set_write_timeout(deadline)?;
    stream.set_read_timeout(deadline)?;
    stream.write_all(offer.server.as_bytes())?;
    let mut response = Zeroizing::new([0u8; 32]);
    stream.read_exact(&mut response[..])?;
    if response[..16] != offer.client.as_bytes()[..] || response[16..] != launch.as_bytes()[..] {
        return Err(denied());
    }
    let config = snapshot.credentials.as_ref().ok_or_else(denied)?;
    let route = Route::Proxy {
        kind: &config.kind,
        host: &config.host,
        port: config.port,
        username: &config.username,
        password: &config.password,
    };
    let forwarder = LocalProxyForwarder::for_browser_web(&route).map_err(|_| denied())?;
    drop(snapshot);
    connect(&mut stream, &forwarder)?;
    // This socket is never used to forward traffic. Any further bytes,
    // half-close or process death revoke the one authenticated forwarder.
    stream.set_read_timeout(None)?;
    let _ = stream.read(&mut [0]);
    drop(forwarder);
    Ok(())
}

fn connect(stream: &mut TcpStream, forwarder: &LocalProxyForwarder) -> io::Result<()> {
    let token = forwarder.token();
    let realm = token
        .realm
        .strip_prefix(RELAY_REALM_PREFIX)
        .ok_or_else(denied)?;
    let mut packet = Zeroizing::new([0u8; 98]);
    packet[..2].copy_from_slice(&forwarder.addr().port().to_le_bytes());
    for (dest, value) in
        packet[2..]
            .chunks_exact_mut(32)
            .zip([realm, &token.username, &token.password])
    {
        if value.len() != 32 || !value.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(denied());
        }
        dest.copy_from_slice(value.as_bytes());
    }
    stream.write_all(&packet[..])
}

pub(super) fn prepare(snapshot: Snapshot, launch: Uuid) -> Result<RelayOffer, &'static str> {
    if snapshot.credentials.is_none() || launch.is_nil() {
        return Err(DENIED);
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| DENIED)?;
    listener.set_nonblocking(true).map_err(|_| DENIED)?;
    let offer = RelayOffer {
        port: listener.local_addr().map_err(|_| DENIED)?.port(),
        server: Uuid::new_v4(),
        client: Uuid::new_v4(),
    };
    let binding = offer.clone();
    thread::Builder::new()
        .name("browser-auth-relay".into())
        .spawn(move || {
            let _ = serve(listener, binding, launch, snapshot);
        })
        .map_err(|_| DENIED)?;
    Ok(offer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::ResolvedProxy;

    #[test]
    fn failed_pairing_never_touches_the_upstream_and_cannot_be_replayed() {
        let trap = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        trap.set_nonblocking(true).unwrap();
        let snapshot = Snapshot {
            value: serde_json::Value::Null,
            credentials: Some(ResolvedProxy {
                kind: "http".into(),
                host: "127.0.0.1".into(),
                port: trap.local_addr().unwrap().port(),
                username: "test".into(),
                password: "synthetic".into(),
            }),
        };
        let offer = prepare(snapshot, Uuid::new_v4()).unwrap();
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, offer.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut proof = [0; 16];
        stream.read_exact(&mut proof).unwrap();
        assert_eq!(&proof, offer.server.as_bytes());
        stream.write_all(offer.client.as_bytes()).unwrap();
        stream.write_all(Uuid::new_v4().as_bytes()).unwrap();
        assert!(stream.read_exact(&mut [0; 98]).is_err());
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, offer.port)).is_err());
        assert_eq!(trap.accept().unwrap_err().kind(), io::ErrorKind::WouldBlock);
    }
}
