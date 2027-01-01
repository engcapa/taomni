//! Per-engine packet admission at the egress boundary. No classifier here
//! can grant a launch, remove a destination block or attest an OS process.
//! A supervisor owns one Gate per generation and discards it upon revocation.
mod datagram;
mod ethernet;
#[cfg(test)]
mod tests;

use crate::public_web::{endpoint, public_ip};
use datagram::Datagrams;
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::Instant,
};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Path {
    Direct,
    Fixed(SocketAddr),
    /// The negative control has a mandatory TCP relay, including for name
    /// resolution. There is no ICE, TURN or DNS exception for this path.
    Restricted(SocketAddr),
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Traffic {
    Denied,
    Link,
    Dns,
    Proxy,
    WebTcp,
    Quic,
    Ice,
    Turn,
    Rtc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Out,
    In,
}

#[derive(Debug, Clone, Copy, Hash, Eq, PartialEq)]
pub struct Flow {
    pub local: SocketAddr,
    pub peer: SocketAddr,
}

pub struct Gate {
    path: Path,
    active: bool,
    udp: Datagrams,
}

impl Gate {
    pub fn new(path: Path) -> Self {
        Self {
            path,
            active: false,
            udp: Datagrams::default(),
        }
    }

    pub fn activate(&mut self) {
        self.active = true;
    }

    pub fn revoke(&mut self) {
        self.active = false;
        self.udp = Datagrams::default();
    }

    /// For a native connection boundary that supplies a parsed TCP endpoint.
    /// Ownership and the live route revision must already be verified.
    pub fn tcp(&self, peer: SocketAddr) -> Traffic {
        if !self.active || peer.port() == 0 {
            return Traffic::Denied;
        }
        match self.path {
            Path::Direct if web_peer(peer) => Traffic::WebTcp,
            Path::Fixed(proxy) | Path::Restricted(proxy) if peer == proxy => Traffic::Proxy,
            _ => Traffic::Denied,
        }
    }

    pub fn udp(&mut self, flow: Flow, direction: Direction, bytes: &[u8], now: Instant) -> Traffic {
        if !self.active
            || matches!(self.path, Path::Restricted(_))
            || flow.local.port() == 0
            || !web_peer(flow.peer)
        {
            return Traffic::Denied;
        }
        self.udp
            .inspect(flow, direction, bytes, now, self.path == Path::Direct)
    }

    /// Linux passes the exact Ethernet buffer that would be handed to
    /// libslirp. IP fragments, source-routing options and extension headers
    /// never reach a second, less restrictive reassembly/parser path.
    pub fn ethernet(&mut self, frame: &[u8], direction: Direction, now: Instant) -> Traffic {
        match ethernet::parse(frame, direction) {
            Some(ethernet::Packet::Link) => Traffic::Link,
            Some(ethernet::Packet::Tcp(peer)) => self.tcp(peer),
            Some(ethernet::Packet::Udp(flow, data)) => {
                if self.active
                    && !matches!(self.path, Path::Restricted(_))
                    && flow.peer == SocketAddr::new(Ipv4Addr::new(10, 0, 2, 3).into(), 53)
                    && flow.local.port() != 0
                    && (direction == Direction::In || question(data))
                {
                    Traffic::Dns
                } else {
                    self.udp(flow, direction, data, now)
                }
            }
            None => Traffic::Denied,
        }
    }
}

fn web_peer(peer: SocketAddr) -> bool {
    (matches!(peer.port(), 80 | 443) || peer.port() >= 1024)
        && public_ip(peer.ip())
        && !matches!(peer.ip(),IpAddr::V6(v) if v.to_ipv4_mapped().is_some())
}

// Exactly one uncompressed public IN question. EDNS may carry options, not
// additional questions or arbitrary records. Replies are never IP grants.
fn question(data: &[u8]) -> bool {
    if data.len() < 17
        || data.len() > 4096
        || data[2] & 0xfe != 0
        || data[3] & !0x30 != 0
        || data[4..10] != [0, 1, 0, 0, 0, 0]
        || data[10] != 0
        || data[11] > 1
    {
        return false;
    }
    let mut labels = String::new();
    let mut bytes = &data[12..];
    loop {
        let Some((&length, rest)) = bytes.split_first() else {
            return false;
        };
        if length == 0 {
            bytes = rest;
            break;
        }
        let n = length as usize;
        if n > 63
            || n > rest.len()
            || labels.len() + n > 253
            || !rest[..n]
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
        {
            return false;
        }
        if !labels.is_empty() {
            labels.push('.');
        }
        labels.extend(rest[..n].iter().map(|b| b.to_ascii_lowercase() as char));
        bytes = &rest[n..];
    }
    if !endpoint(&labels, 443) || !matches!(bytes, [0, 1 | 28 | 65, 0, 1, ..]) {
        return false;
    }
    match (data[11], &bytes[4..]) {
        (0, []) => true,
        (1, [0, 0, 41, _, _, 0, 0, _, _, a, b, rest @ ..]) => {
            u16::from_be_bytes([*a, *b]) as usize == rest.len()
        }
        _ => false,
    }
}
