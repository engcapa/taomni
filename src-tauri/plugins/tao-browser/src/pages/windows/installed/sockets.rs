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

// Every branch remains a veto. An isolated comparison can distinguish an
// incomplete TCP row from a different proxy, a listener or a route escape.
// No endpoint, process ID or command line enters the receipt.
fn tcp_veto(boundary: &Boundary, browser: bool, state: u32, remote: SocketAddr) -> io::Error {
    #[cfg(all(
        feature = "windows-cef-comparison",
        not(feature = "windows-cef-release")
    ))]
    {
        super::super::observation::stage(match (browser, remote.is_ipv6()) {
            (true, false) => "socket-browser-v4",
            (true, true) => "socket-browser-v6",
            (false, false) => "socket-service-v4",
            (false, true) => "socket-service-v6",
        });
        match state {
            1 => return failed(), // CLOSED
            2 => return failed(), // LISTEN
            3..=12 => (),
            _ => return failed(),
        }
        let ip = remote.ip().to_canonical();
        if ip.is_unspecified() || remote.port() == 0 {
            return failed();
        }
        if let Some(expected) = boundary.endpoint() {
            if ip == expected.ip() {
                return failed(); // fixed server, unexpected port
            }
            if ip.is_loopback() {
                return failed(); // different local peer
            }
            return failed(); // different non-local peer
        }
        if ip.is_loopback() {
            return failed();
        }
    }
    #[cfg(not(all(
        feature = "windows-cef-comparison",
        not(feature = "windows-cef-release")
    )))]
    let _ = (boundary, browser, state, remote);
    failed()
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
            return Err(tcp_veto(boundary, owner == owners[1], state, remote));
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
    fn fixed_native_route_rejects_each_unverified_tcp_state_peer_and_owner() {
        use crate::pages::bootstrap::{Route, desktop::DesktopRoute};
        use taomni_browser_routing::portable::ProxyKind;
        let route = Route::NativeProxy(ProxyKind::Http, "127.0.0.1:9911".parse().unwrap());
        let policy = Boundary::Desktop(DesktopRoute::new(route).unwrap());
        let pids = BTreeSet::from([10, 11, 12]);
        for owner in [10, 11] {
            let row = [
                1,
                5,
                0x0100007f,
                0,
                0x0100007f,
                9911u16.to_be() as u32,
                owner,
            ];
            let verify = |data: &[u32]| native(data, false, true, &pids, [10, 11], &policy);
            assert!(verify(&row).unwrap());
            for (field, value) in [
                (1, 1),
                (1, 2),
                (1, 13),
                (4, 0),
                (4, 0x0200007f),
                (4, 0x08080808),
                (5, 0),
                (5, 9912u16.to_be() as u32),
                (6, 12),
            ] {
                let mut changed = row;
                changed[field] = value;
                assert!(verify(&changed).is_err(), "field={field} value={value}");
            }
        }
    }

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
