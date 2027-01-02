//! Windows endpoint snapshots are a veto, not proof of an absence of packets.
//! Only compare owners in the current private Job. No outside PID is logged.
use super::{
    failed,
    filter::{Boundary, Stage},
};
use std::{
    collections::BTreeSet,
    io,
    mem::size_of,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
};
use windows_sys::Win32::{
    Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR},
    NetworkManagement::IpHelper::*,
    Networking::WinSock::{AF_INET, AF_INET6},
};

fn table(family: u16, tcp: bool) -> io::Result<Vec<u32>> {
    let mut buffer = vec![0u32; 4096];
    for _ in 0..4 {
        let mut bytes = (buffer.len() * 4) as u32;
        // SAFETY: both APIs take a DWORD-aligned byte buffer plus in/out size.
        let status = unsafe {
            let address = buffer.as_mut_ptr().cast();
            if tcp {
                GetExtendedTcpTable(
                    address,
                    &mut bytes,
                    0,
                    family.into(),
                    TCP_TABLE_OWNER_PID_ALL,
                    0,
                )
            } else {
                GetExtendedUdpTable(
                    address,
                    &mut bytes,
                    0,
                    family.into(),
                    UDP_TABLE_OWNER_PID,
                    0,
                )
            }
        };
        if status == NO_ERROR {
            return Ok(buffer);
        }
        if status != ERROR_INSUFFICIENT_BUFFER || bytes > 16 * 1024 * 1024 {
            return Err(failed());
        }
        buffer.resize((bytes as usize).div_ceil(4), 0);
    }
    Err(failed())
}
fn rows(data: &[u32], stride: usize) -> io::Result<impl Iterator<Item = &[u32]>> {
    let count = *data.first().ok_or_else(failed)? as usize;
    let size = count.checked_mul(stride).ok_or_else(failed)?;
    Ok(data[1..]
        .get(..size)
        .ok_or_else(failed)?
        .chunks_exact(stride))
}

fn inspect(
    data: &[u32],
    v6: bool,
    tcp: bool,
    pids: &BTreeSet<u32>,
    owners: [u32; 2],
    port: u16,
) -> io::Result<bool> {
    let stride = match (v6, tcp) {
        (false, true) => size_of::<MIB_TCPROW_OWNER_PID>(),
        (true, true) => size_of::<MIB_TCP6ROW_OWNER_PID>(),
        (false, false) => size_of::<MIB_UDPROW_OWNER_PID>(),
        (true, false) => size_of::<MIB_UDP6ROW_OWNER_PID>(),
    } / 4;
    let mut connected = false;
    for row in rows(data, stride)? {
        let pid = row[stride - 1];
        if !pids.contains(&pid) {
            continue;
        }
        // IP Helper reports the PID which bound the socket. Chromium also
        // binds in its browser process for the AppContainer. Both roles
        // are restricted to the same exact loopback endpoint.
        if !tcp
            || v6
            || !owners.contains(&pid)
            || row[0] == 2
            || Ipv4Addr::from(row[1].to_ne_bytes()) != Ipv4Addr::LOCALHOST
            || Ipv4Addr::from(row[3].to_ne_bytes()) != Ipv4Addr::LOCALHOST
            || u16::from_be(row[4] as u16) != port
        {
            return Err(failed());
        }
        connected |= row[0] == 5;
    }
    Ok(connected)
}

fn admitted(boundary: &Boundary, peer: SocketAddr) -> bool {
    if let Boundary::Desktop(route) = boundary {
        return route.tcp(peer);
    }
    if let Boundary::Diagnostic { stage, .. } = boundary {
        if *stage != Stage::Visible {
            return false;
        }
        if let Some(endpoint) = boundary.endpoint() {
            return endpoint == peer;
        }
        return taomni_browser_routing::public_web::public_ip(peer.ip())
            && (matches!(peer.port(), 80 | 443) || peer.port() >= 1024);
    }
    if let Some(endpoint) = boundary.endpoint() {
        return endpoint == peer;
    }
    let peer = SocketAddr::new(peer.ip().to_canonical(), peer.port());
    use taomni_browser_routing::browser_web;
    browser_web::peer(peer, &browser_web::reserved_loopback_ports())
}

fn ipv6(row: &[u32]) -> io::Result<Ipv6Addr> {
    if row.len() != 4 {
        return Err(failed());
    }
    let mut addr = [0; 16];
    for (part, octets) in row.iter().zip(addr.chunks_exact_mut(4)) {
        octets.copy_from_slice(&part.to_ne_bytes());
    }
    Ok(addr.into())
}

fn native(
    data: &[u32],
    v6: bool,
    tcp: bool,
    pids: &BTreeSet<u32>,
    owners: [u32; 2],
    boundary: &Boundary,
) -> io::Result<bool> {
    let stride = match (v6, tcp) {
        (false, true) => size_of::<MIB_TCPROW_OWNER_PID>(),
        (true, true) => size_of::<MIB_TCP6ROW_OWNER_PID>(),
        (false, false) => size_of::<MIB_UDPROW_OWNER_PID>(),
        (true, false) => size_of::<MIB_UDP6ROW_OWNER_PID>(),
    } / 4;
    let mut connected = false;
    for row in rows(data, stride)? {
        let owner = row[stride - 1];
        if !pids.contains(&owner) {
            continue;
        }
        if !owners.contains(&owner) {
            return Err(failed());
        }
        if !tcp {
            if matches!(boundary, Boundary::Diagnostic { .. }) {
                return Err(failed());
            }
            // IP Helper only exposes the local binding. The comparison
            // has a WFP policy. The shipped AppContainer does not. In
            // both cases ETW + server receipts must prove actual traffic.
            if u16::from_be(row[stride - 2] as u16) == 0 {
                return Err(failed());
            }
            continue;
        }
        let (state, remote) = if v6 {
            (
                row[12],
                SocketAddr::new(ipv6(&row[6..10])?.into(), u16::from_be(row[11] as u16)),
            )
        } else {
            (
                row[0],
                SocketAddr::new(
                    Ipv4Addr::from(row[3].to_ne_bytes()).into(),
                    u16::from_be(row[4] as u16),
                ),
            )
        };
        if !(3..=12).contains(&state) || !admitted(boundary, remote) {
            return Err(failed());
        }
        connected |= state == 5;
    }
    Ok(connected)
}

pub(super) fn check(
    pids: &BTreeSet<u32>,
    owners: [u32; 2],
    boundary: &Boundary,
) -> io::Result<bool> {
    let mut connected = false;
    for family in [AF_INET, AF_INET6] {
        for tcp in [true, false] {
            let data = table(family, tcp)?;
            connected |= match boundary {
                Boundary::Restricted(port) => {
                    inspect(&data, family == AF_INET6, tcp, pids, owners, *port)?
                }
                Boundary::Desktop(_) | Boundary::Native(_) | Boundary::Diagnostic { .. } => {
                    native(&data, family == AF_INET6, tcp, pids, owners, boundary)?
                }
            };
        }
    }
    Ok(connected)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_endpoint_policy_excludes_other_jobs_and_fails_closed() {
        let mut allowed = [1, 5, 0x0100007f, 0, 0x0100007f, 9000u16.to_be() as u32, 10];
        let pids = BTreeSet::from([10, 11, 12]);
        let check = |data: &[u32]| inspect(data, false, true, &pids, [10, 11], 9000);
        assert!(check(&allowed).unwrap());
        allowed[6] = 12;
        assert!(check(&allowed).is_err());
        allowed[6] = 11;
        assert!(check(&allowed).unwrap());
        assert!(check(&allowed[..6]).is_err());
        allowed[5] = 443u16.to_be().into();
        assert!(check(&allowed).is_err());
        allowed[6] = 22;
        assert!(!check(&allowed).unwrap());
        assert!(inspect(&[1, 0, 0, 11], false, false, &pids, [10, 11], 9000).is_err());
        assert!(
            inspect(
                &[1, 0, 0, 0, 0, 0, 0, 10],
                true,
                false,
                &pids,
                [10, 11],
                9000
            )
            .is_err()
        );
    }
    #[test]
    fn windows_endpoint_sampling_observes_real_tcp_and_rejects_udp() {
        use std::net::{TcpListener, TcpStream, UdpSocket};
        let pid = std::process::id();
        let pids = BTreeSet::from([pid]);
        let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
        let map = table(AF_INET, false).unwrap();
        assert!(
            rows(&map, 3)
                .unwrap()
                .any(|r| r[2] == pid
                    && u16::from_be(r[1] as u16) == udp.local_addr().unwrap().port())
        );
        assert!(inspect(&map, false, false, &pids, [pid, pid], 9090).is_err());
        let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
        let dest = tcp.local_addr().unwrap();
        let _client = TcpStream::connect(dest).unwrap();
        let _server = tcp.accept().unwrap();
        let map = table(AF_INET, true).unwrap();
        let row = rows(&map, 6)
            .unwrap()
            .find(|r| r[5] == pid && u16::from_be(r[4] as u16) == dest.port())
            .unwrap();
        let owned = [&[1][..], row].concat();
        assert!(inspect(&owned, false, true, &pids, [pid, pid], dest.port()).unwrap());
        assert!(inspect(&owned, false, true, &pids, [pid, pid], dest.port() ^ 1).is_err());
    }
}
