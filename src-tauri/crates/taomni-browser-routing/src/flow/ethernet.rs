use super::{Direction, Flow};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

pub enum Packet<'a> {
    Link,
    Tcp(SocketAddr),
    Udp(Flow, &'a [u8]),
}

fn word(bytes: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([bytes[offset], bytes[offset + 1]])
}

pub fn parse(frame: &[u8], direction: Direction) -> Option<Packet<'_>> {
    let ip = frame.get(14..)?;
    let (source, dest, protocol, payload) = match word(frame, 12) {
        // ARP is processed in the virtual link and never forwarded to a host socket.
        0x0806
            if ip.len() >= 28
                && ip[..6] == [0, 1, 8, 0, 6, 4]
                && matches!(ip[6..8], [0, 1 | 2]) =>
        {
            return Some(Packet::Link);
        }
        0x0800 if ip.len() >= 20 && ip[0] == 0x45 && word(ip, 6) & !0x4000 == 0 => {
            let size = word(ip, 2) as usize;
            let addr = |at| IpAddr::V4(Ipv4Addr::new(ip[at], ip[at + 1], ip[at + 2], ip[at + 3]));
            (addr(12), addr(16), ip[9], ip.get(20..size)?)
        }
        0x86dd if ip.len() >= 40 && ip[0] >> 4 == 6 => {
            let size = word(ip, 4) as usize + 40;
            let addr = |at| {
                let mut value = [0; 16];
                value.copy_from_slice(&ip[at..at + 16]);
                IpAddr::V6(Ipv6Addr::from(value))
            };
            let payload = ip.get(40..size)?;
            if ip[6] == 58
                && ip[7] == 255
                && matches!(payload, [133..=136, 0, ..])
                && (direction == Direction::In || payload[0] != 134)
                && matches!(addr(24), IpAddr::V6(v) if v.is_unicast_link_local() || v.segments()[0]==0xff02 || v.is_unique_local())
            {
                return Some(Packet::Link);
            }
            (addr(8), addr(24), ip[6], payload)
        }
        _ => return None,
    };
    if payload.len() < 8 {
        return None;
    }
    let from = SocketAddr::new(source, word(payload, 0));
    let to = SocketAddr::new(dest, word(payload, 2));
    let flow = match direction {
        Direction::Out => Flow {
            local: from,
            peer: to,
        },
        Direction::In => Flow {
            local: to,
            peer: from,
        },
    };
    let valid = match flow.local.ip() {
        IpAddr::V4(v) => v.octets() == [10, 0, 2, 15],
        IpAddr::V6(v) => {
            v.segments()[..4] == [0xfd00, 0, 0, 0] && !matches!(v.segments()[4..], [0, 0, 0, 0..=3])
        }
    };
    if !valid || flow.local.port() == 0 {
        return None;
    }
    match protocol {
        6 if payload.len() >= 20
            && (20..=payload.len()).contains(&((payload[12] >> 4) as usize * 4)) =>
        {
            Some(Packet::Tcp(flow.peer))
        }
        17 if word(payload, 4) as usize == payload.len() => Some(Packet::Udp(flow, &payload[8..])),
        _ => None,
    }
}
