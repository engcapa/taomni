use super::{
    Direction::{In, Out},
    Traffic::*,
    *,
};
use std::time::Duration;

fn flow() -> Flow {
    Flow {
        local: "10.0.2.15:33000".parse().unwrap(),
        peer: "93.184.216.34:443".parse().unwrap(),
    }
}

fn proxy() -> Gate {
    let mut gate = Gate::new(Path::Fixed("10.0.2.2:8080".parse().unwrap()));
    gate.activate();
    gate
}

fn initial() -> Vec<u8> {
    let mut packet = vec![
        0xc0, 0, 0, 0, 1, 8, 1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 0x44, 0x9e,
    ];
    packet.resize(1200, 0x12);
    packet
}

#[test]
fn network_cannot_preconnect_or_rebind_to_a_blocked_ip() {
    let mut gate = Gate::new(Path::Direct);
    let now = Instant::now();
    assert_eq!(gate.tcp(flow().peer), Denied);
    assert_eq!(gate.udp(flow(), Out, &initial(), now), Denied);
    gate.activate();
    assert_eq!(gate.tcp(flow().peer), WebTcp);
    assert_eq!(gate.tcp("[2606:4700::1111]:443".parse().unwrap()), WebTcp);
    for addr in [
        "[::1]:443",
        "127.0.0.1:443",
        "192.168.0.5:8443",
        "10.0.2.2:8080",
        "169.254.169.254:80",
        "8.8.8.8:443",
        "[::ffff:127.0.0.1]:443",
        "[fd00::1]:443",
        "93.184.216.34:22",
    ] {
        let peer = addr.parse().unwrap();
        assert_eq!(gate.tcp(peer), Denied, "{addr}");
        assert_eq!(
            gate.udp(Flow { peer, ..flow() }, Out, &initial(), now),
            Denied,
            "{addr}"
        );
    }
    let mut fixed = proxy();
    assert_eq!(fixed.tcp("10.0.2.2:8080".parse().unwrap()), Proxy);
    assert_eq!(fixed.tcp("10.0.2.2:8081".parse().unwrap()), Denied);
    assert_eq!(fixed.tcp(flow().peer), Denied);
    assert_eq!(fixed.udp(flow(), Out, &initial(), now), Denied);
    fixed.revoke();
    assert_eq!(fixed.tcp("10.0.2.2:8080".parse().unwrap()), Denied);
}

#[test]
fn quic_needs_a_real_initial_and_matching_server_id_for_short_headers() {
    let mut gate = Gate::new(Path::Direct);
    gate.activate();
    let t = Instant::now();
    let short = [0x45; 65];
    let first = initial();
    for bytes in [&short[..], &first[..1100], &[0xff; 1200][..]] {
        assert_eq!(gate.udp(flow(), Out, bytes, t), Denied);
    }
    assert_eq!(gate.udp(flow(), Out, &first, t), Quic);
    assert_eq!(gate.udp(flow(), Out, &short, t), Denied);
    assert_eq!(gate.udp(flow(), In, &first, t), Denied);
    let mut reply = first.clone();
    reply[5] = 0;
    reply[6] = 8;
    reply[7..15].fill(0x45);
    assert_eq!(gate.udp(flow(), In, &reply, t), Quic);
    assert_eq!(gate.udp(flow(), Out, &short, t), Quic);
    let mut impostor = short;
    impostor[8] ^= 1;
    assert_eq!(gate.udp(flow(), Out, &impostor, t), Denied);
    assert_eq!(
        gate.udp(flow(), Out, b"opaque content, insufficient", t),
        Denied
    );
    assert_eq!(
        gate.udp(flow(), Out, &short, t + Duration::from_secs(100)),
        Denied
    );
}

fn stun(tag: u16, attrs: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; 20];
    bytes[..2].copy_from_slice(&tag.to_be_bytes());
    bytes[2..4].copy_from_slice(&(attrs.len() as u16).to_be_bytes());
    bytes[4..8].copy_from_slice(&[0x21, 0x12, 0xa4, 0x42]);
    bytes[10] = 66;
    bytes.extend_from_slice(attrs);
    bytes
}

#[test]
fn ice_allows_dtls_only_after_a_bidirectional_check_and_expires_on_revoke() {
    let mut gate = proxy();
    let t = Instant::now();
    let mut attrs = vec![0, 6, 0, 3, b'a', b':', b'b', 0, 0, 8, 0, 20];
    attrs.resize(32, 0);
    let binding = stun(1, &attrs);
    let reply = stun(0x101, &[]);
    let mut wrong = reply.clone();
    wrong[9] = 1;
    let dtls = [22, 0xfe, 0xfd, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1];
    assert_eq!(gate.udp(flow(), Out, &binding, t), Ice);
    assert_eq!(gate.udp(flow(), Out, &dtls, t), Denied);
    assert_eq!(gate.udp(flow(), In, &wrong, t), Denied);
    assert_eq!(gate.udp(flow(), Out, &reply, t), Denied);
    assert_eq!(gate.udp(flow(), In, &reply, t), Ice);
    assert_eq!(gate.udp(flow(), Out, &dtls, t), Rtc);
    assert_eq!(gate.udp(flow(), Out, &[0x80; 16], t), Rtc);
    assert_eq!(gate.udp(flow(), Out, &initial(), t), Denied);
    assert_eq!(gate.udp(flow(), Out, b"unrelated", t), Denied);
    let mut second = proxy();
    assert_eq!(second.udp(flow(), Out, &dtls, t), Denied);
    gate.revoke();
    gate.activate();
    assert_eq!(gate.udp(flow(), Out, &dtls, t), Denied);
}

#[test]
fn turn_channel_data_requires_allocation_and_channel_binding() {
    let mut gate = proxy();
    let t = Instant::now();
    let data = [0x40, 2, 0, 2, 12, 13];
    let bind = stun(
        9,
        &[
            0, 12, 0, 4, 0x40, 2, 0, 0, 0, 18, 0, 8, 0, 1, 2, 3, 4, 5, 6, 7,
        ],
    );
    assert_eq!(gate.udp(flow(), Out, &data, t), Denied);
    assert_eq!(gate.udp(flow(), Out, &stun(3, &[]), t), Turn);
    assert_eq!(gate.udp(flow(), Out, &bind, t), Denied);
    assert_eq!(gate.udp(flow(), In, &stun(0x103, &[]), t), Turn);
    assert_eq!(gate.udp(flow(), Out, &bind, t), Turn);
    assert_eq!(gate.udp(flow(), Out, &data, t), Denied);
    assert_eq!(gate.udp(flow(), In, &stun(0x109, &[]), t), Turn);
    assert_eq!(gate.udp(flow(), Out, &data, t), Turn);
    assert_eq!(gate.udp(flow(), Out, &[0x40, 3, 0, 0], t), Denied);
}

fn packet(query: &[u8]) -> Vec<u8> {
    let mut frame = vec![0; 42];
    frame[12] = 8;
    frame[14] = 0x45;
    frame[16..18].copy_from_slice(&(28u16 + query.len() as u16).to_be_bytes());
    frame[23] = 17;
    frame[26..34].copy_from_slice(&[10, 0, 2, 15, 10, 0, 2, 3]);
    frame[34..38].copy_from_slice(&[0xab, 0xcd, 0, 53]);
    frame[38..40].copy_from_slice(&(8u16 + query.len() as u16).to_be_bytes());
    frame.extend_from_slice(query);
    frame
}

#[test]
fn dns_is_not_an_open_udp_exception_and_fragments_never_reach_the_gateway() {
    let mut gate = proxy();
    let t = Instant::now();
    let query = packet(b"\0\x02\x01\0\0\x01\0\0\0\0\0\0\x07example\x03org\0\0\x01\0\x01");
    assert_eq!(gate.ethernet(&query, Out, t), Dns);
    let relay = "10.0.2.2:8080".parse().unwrap();
    let mut control = Gate::new(Path::Restricted(relay));
    control.activate();
    assert_eq!(control.ethernet(&query, Out, t), Denied);
    assert_eq!(control.tcp(relay), Proxy);
    assert_eq!(control.tcp(flow().peer), Denied);
    for packet in [stun(1, &[]), stun(3, &[]), initial()] {
        assert_eq!(control.udp(flow(), Out, &packet, t), Denied);
        assert_eq!(control.udp(flow(), In, &packet, t), Denied);
    }
    for len in 0..query.len() {
        assert_eq!(gate.ethernet(&query[..len], Out, t), Denied);
    }
    for (at, value) in [
        (14, 0x46),
        (20, 0x20),
        (21, 1),
        (29, 1),
        (33, 2),
        (37, 54),
        (54, 0xc0),
        (46, 1),
    ] {
        let mut other = query.clone();
        other[at] = value;
        assert_eq!(gate.ethernet(&other, Out, t), Denied);
    }
    let blocked = packet(b"\0\x02\x01\0\0\x01\0\0\0\0\0\0\x06GOOGLE\x03com\0\0\x1c\0\x01");
    assert_eq!(gate.ethernet(&blocked, Out, t), Denied);
}

#[test]
fn sandboxed_web_access_never_becomes_a_proxy_escape_or_diagnostic_authority() {
    let mut gate = Gate::browser(Path::Direct);
    let proxy = "10.0.2.2:3128".parse().unwrap();
    let mut fixed = Gate::browser(Path::Fixed(proxy));
    let mut restricted = Gate::browser(Path::Restricted(proxy));
    let now = Instant::now();
    for peer in [
        "10.0.2.2:3000",
        "[fd00::2]:3000",
        "192.168.2.1:81",
        "8.8.8.8:443",
    ] {
        assert_eq!(gate.tcp(peer.parse().unwrap()), Denied);
    }
    gate.activate();
    fixed.activate();
    restricted.activate();
    for address in [
        "10.0.2.2:3000",
        "[fd00::2]:3000",
        "192.168.2.1:81",
        "8.8.8.8:443",
    ] {
        let peer = address.parse().unwrap();
        assert_eq!(gate.tcp(peer), WebTcp);
        assert_eq!(fixed.tcp(peer), Denied);
        assert_eq!(restricted.tcp(peer), Denied);
        assert_eq!(
            fixed.udp(Flow { peer, ..flow() }, Out, &initial(), now),
            Denied
        );
    }
    for address in [
        "10.0.2.2:1980",
        "[fd00::2]:1980",
        "127.0.0.1:1980",
        "169.254.169.254:80",
        "192.168.2.1:22",
        "10.0.2.3:53",
        "[::ffff:10.1.2.3]:8443",
    ] {
        let peer = address.parse().unwrap();
        assert_eq!(gate.tcp(peer), Denied);
        assert_eq!(
            gate.udp(Flow { peer, ..flow() }, Out, &initial(), now),
            Denied
        );
    }
    assert_eq!(fixed.tcp(proxy), Proxy);
    assert_eq!(restricted.tcp(proxy), Proxy);
    for data in [
        &b"\0\x02\x01\0\0\x01\0\0\0\0\0\0\x06google\x03com\0\0\x01\0\x01"[..],
        &b"\0\x02\x01\0\0\x01\0\0\0\0\0\0\x07printer\0\0\x01\0\x01"[..],
    ] {
        assert_eq!(gate.ethernet(&packet(data), Out, now), Dns);
        assert_eq!(restricted.ethernet(&packet(data), Out, now), Denied);
        assert!(!question(data, false));
    }
    gate.revoke();
    assert_eq!(gate.tcp(proxy), Denied);
}
