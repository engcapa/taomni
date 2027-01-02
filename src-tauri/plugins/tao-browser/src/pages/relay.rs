//! The Core forwarder holds upstream authentication. Only the random local
//! challenge may reach a verified normal CEF network context.
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddrV4, TcpStream},
    time::Duration,
};
use taomni_browser_routing::{launch::RelayOffer, proxy_challenge::RELAY_REALM_PREFIX};
use taomni_egress_forwarder::ProxyToken;
use uuid::Uuid;
use zeroize::Zeroizing;

pub(crate) struct Relay {
    peer: TcpStream,
    pub port: u16,
    pub token: ProxyToken,
}

fn refused() -> io::Error {
    io::Error::other("browser-relay-unavailable")
}

impl Relay {
    pub fn claim(offer: &RelayOffer, launch: Uuid) -> io::Result<Self> {
        if offer.port < 1024
            || offer.server.is_nil()
            || offer.client.is_nil()
            || offer.server == offer.client
            || launch.is_nil()
        {
            return Err(refused());
        }
        let timeout = Duration::from_secs(3);
        let mut peer = TcpStream::connect_timeout(
            &SocketAddrV4::new(Ipv4Addr::LOCALHOST, offer.port).into(),
            timeout,
        )?;
        peer.set_read_timeout(Some(timeout))?;
        peer.set_write_timeout(Some(timeout))?;
        let mut proof = [0u8; 16];
        peer.read_exact(&mut proof)?;
        if &proof != offer.server.as_bytes() {
            return Err(refused());
        }
        peer.write_all(offer.client.as_bytes())?;
        peer.write_all(launch.as_bytes())?;
        let mut bytes = Zeroizing::new([0u8; 98]);
        peer.read_exact(&mut bytes[..])?;
        let port = u16::from_le_bytes([bytes[0], bytes[1]]);
        if port < 1024 || port == offer.port || !bytes[2..].iter().all(u8::is_ascii_hexdigit) {
            return Err(refused());
        }
        let text = |offset: usize| {
            std::str::from_utf8(&bytes[offset..offset + 32])
                .map(String::from)
                .map_err(|_| refused())
        };
        let token = ProxyToken {
            realm: format!("{RELAY_REALM_PREFIX}{}", text(2)?),
            username: text(34)?,
            password: text(66)?,
        };
        peer.set_nonblocking(true)?;
        Ok(Self { peer, port, token })
    }
    pub fn current(&self) -> bool {
        matches!(self.peer.peek(&mut [0]), Err(e) if e.kind()==io::ErrorKind::WouldBlock)
    }
    pub fn revoke(&self) {
        let _ = self.peer.shutdown(Shutdown::Write);
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.revoke();
    }
}
