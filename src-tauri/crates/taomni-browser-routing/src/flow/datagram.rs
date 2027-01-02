//! Bounded, short-lived association state, never a blanket UDP permission.
//! Classify a QUIC Initial or STUN/TURN exchange before its dependent traffic.
//! Keep only transport identifiers. No DNS answers, keys or media payloads.
use super::{Direction, Flow, Traffic};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

const LIMIT: usize = 1024;
const MAX_IDLE: Duration = Duration::from_secs(90);

#[derive(Default)]
pub(super) struct Datagrams(HashMap<Flow, (Instant, Association)>);

enum Association {
    Quic {
        client: Vec<u8>,
        server: Option<Vec<u8>>,
    },
    Rtc(Pair),
}

#[derive(Default)]
struct Pair {
    transactions: Vec<Pending>,
    checked: bool,
    turn: bool,
    dtls: bool,
    channels: Vec<u16>,
}

struct Pending {
    id: [u8; 12],
    method: u16,
    direction: Direction,
    channel: Option<u16>,
    ice: bool,
}

impl Datagrams {
    pub fn inspect(
        &mut self,
        flow: Flow,
        direction: Direction,
        bytes: &[u8],
        now: Instant,
        direct: bool,
    ) -> Traffic {
        let outgoing = direction == Direction::Out;
        if self
            .0
            .get(&flow)
            .is_some_and(|(last, _)| now.saturating_duration_since(*last) >= MAX_IDLE)
        {
            self.0.remove(&flow);
        }
        if !self.0.contains_key(&flow) {
            if !outgoing {
                return Traffic::Denied;
            }
            if self.0.len() >= LIMIT {
                self.0
                    .retain(|_, (last, _)| now.saturating_duration_since(*last) < MAX_IDLE);
                if self.0.len() >= LIMIT {
                    return Traffic::Denied;
                }
            }
            let new = if let Some(stun) = Stun::parse(bytes) {
                if stun.class != 0 || !matches!(stun.method, 1 | 3) {
                    return Traffic::Denied;
                }
                Association::Rtc(Pair::default())
            } else if direct
                && let Some(header) = Quic::long(bytes)
                && header.initial
                && bytes.len() >= 1200
                && header.destination.len() >= 8
            {
                Association::Quic {
                    client: header.source.to_vec(),
                    server: None,
                }
            } else {
                return Traffic::Denied;
            };
            self.0.insert(flow, (now, new));
        }
        let Some((last, association)) = self.0.get_mut(&flow) else {
            return Traffic::Denied;
        };
        let traffic = match association {
            Association::Quic { client, server } => {
                if !direct {
                    return Traffic::Denied;
                }
                if let Some(header) = Quic::long(bytes) {
                    if !outgoing {
                        if client.as_slice() != header.destination {
                            return Traffic::Denied;
                        }
                        if header.source.is_empty() {
                            // No externally verifiable short-header connection ID.
                            return Traffic::Denied;
                        }
                        *server = Some(header.source.to_vec());
                    } else if server.is_none()
                        && (!header.initial
                            || bytes.len() < 1200
                            || client.as_slice() != header.source)
                    {
                        return Traffic::Denied;
                    }
                } else {
                    let Some(server) = server else {
                        return Traffic::Denied;
                    };
                    let destination = if outgoing {
                        server.as_slice()
                    } else {
                        client.as_slice()
                    };
                    if bytes.len() < 18 + destination.len()
                        || bytes[0] & 0xc0 != 0x40
                        || !bytes[1..].starts_with(destination)
                    {
                        return Traffic::Denied;
                    }
                }
                Traffic::Quic
            }
            Association::Rtc(pair) => pair.packet(direction, bytes),
        };
        if traffic != Traffic::Denied {
            *last = now;
        }
        traffic
    }
}

struct Quic<'a> {
    destination: &'a [u8],
    source: &'a [u8],
    initial: bool,
}

fn varint(input: &mut &[u8]) -> Option<usize> {
    let head = *input.first()?;
    let length = 1usize << (head >> 6);
    let value = input
        .get(1..length)?
        .iter()
        .fold((head & 63) as usize, |v, b| v << 8 | *b as usize);
    *input = &input[length..];
    Some(value)
}

impl<'a> Quic<'a> {
    fn long(data: &'a [u8]) -> Option<Self> {
        if data.len() < 23 || data[0] & 0xc0 != 0xc0 {
            return None;
        }
        let kind = (data[0] >> 4) & 3;
        let (initial, retry) = match data[1..5] {
            [0, 0, 0, 1] => (kind == 0, kind == 3),
            [0x6b, 0x33, 0x43, 0xcf] => (kind == 1, kind == 0),
            _ => return None,
        };
        let d = data[5] as usize;
        if d > 20 {
            return None;
        }
        let destination = data.get(6..6 + d)?;
        let s = *data.get(6 + d)? as usize;
        if s > 20 {
            return None;
        }
        let source = data.get(7 + d..7 + d + s)?;
        let mut tail = data.get(7 + d + s..)?;
        if initial {
            let token = varint(&mut tail)?;
            tail = tail.get(token..)?;
        }
        if retry {
            if tail.len() <= 16 {
                return None;
            }
        } else {
            let len = varint(&mut tail)?;
            if len < 17 || len > tail.len() {
                return None;
            }
        }
        Some(Self {
            destination,
            source,
            initial,
        })
    }
}

struct Stun {
    method: u16,
    class: u16,
    id: [u8; 12],
    channel: Option<u16>,
    ice: bool,
}

impl Stun {
    fn parse(packet: &[u8]) -> Option<Self> {
        if packet.len() < 20
            || packet[0] & 0xc0 != 0
            || !packet.len().is_multiple_of(4)
            || word(packet, 2) as usize + 20 != packet.len()
            || packet[4..8] != [0x21, 0x12, 0xa4, 0x42]
        {
            return None;
        }
        let tag = word(packet, 0);
        let method = tag & !0x110;
        let class = tag & 0x110;
        if !matches!(method, 1 | 3 | 4 | 6 | 7 | 8 | 9) {
            return None;
        }
        let id = packet[8..20].try_into().ok()?;
        let mut rest = &packet[20..];
        let mut channel = None;
        let (mut username, mut integrity, mut data, mut peer) = (false, false, false, false);
        while !rest.is_empty() {
            if rest.len() < 4 {
                return None;
            }
            let ty = word(rest, 0);
            let len = word(rest, 2) as usize;
            let value = rest.get(4..4 + len)?;
            match ty {
                0x0006 if len >= 3 => username = value.contains(&b':'),
                0x0008 if len == 20 => integrity = true,
                0x000c if len == 4 && (0x4000..=0x7fff).contains(&word(value, 0)) => {
                    channel = Some(word(value, 0))
                }
                0x0012 if matches!(len, 8 | 20) => peer = true,
                0x0013 if len > 0 => data = true,
                _ => (),
            }
            rest = rest.get(4 + len.next_multiple_of(4)..)?;
        }
        if matches!(method, 6 | 7) && (class != 0x10 || !data || !peer) {
            return None;
        }
        if method == 9 && class == 0 && (!peer || channel.is_none()) {
            return None;
        }
        Some(Self {
            method,
            class,
            id,
            channel,
            ice: username && integrity,
        })
    }
}

fn word(data: &[u8], i: usize) -> u16 {
    u16::from_be_bytes([data[i], data[i + 1]])
}

impl Pair {
    fn packet(&mut self, direction: Direction, bytes: &[u8]) -> Traffic {
        if let Some(stun) = Stun::parse(bytes) {
            match stun.class {
                0 if matches!(stun.method, 1 | 3) || self.turn => {
                    if self.transactions.len() == 32 {
                        self.transactions.remove(0);
                    }
                    self.transactions.push(Pending {
                        id: stun.id,
                        method: stun.method,
                        direction,
                        channel: stun.channel,
                        ice: stun.ice,
                    });
                }
                0x100 | 0x110 => {
                    let Some(at) = self.transactions.iter().position(|t| {
                        t.id == stun.id && t.direction != direction && t.method == stun.method
                    }) else {
                        return Traffic::Denied;
                    };
                    let t = self.transactions.remove(at);
                    if stun.class == 0x100 {
                        if t.method == 1 && t.ice {
                            self.checked = true;
                        }
                        if t.method == 3 && t.direction == Direction::Out {
                            self.turn = true;
                        }
                        if t.method == 9
                            && let Some(channel) = t.channel
                            && self.channels.len() < 128
                            && !self.channels.contains(&channel)
                        {
                            self.channels.push(channel);
                        }
                    }
                }
                0x10 if self.turn
                    && matches!(
                        (stun.method, direction),
                        (6, Direction::Out) | (7, Direction::In)
                    ) =>
                {
                    ()
                }
                0x10 if self.checked && stun.method == 1 => (),
                _ => return Traffic::Denied,
            }
            return if stun.method == 1 {
                Traffic::Ice
            } else {
                Traffic::Turn
            };
        }
        if bytes.len() >= 4
            && self.turn
            && self.channels.contains(&word(bytes, 0))
            && (word(bytes, 2) as usize + 4..=word(bytes, 2) as usize + 7).contains(&bytes.len())
        {
            return Traffic::Turn;
        }
        if self.checked
            && bytes.len() >= 13
            && matches!(bytes, [20..=25, 0xfe, 0xfd | 0xff, ..])
            && word(bytes, 11) as usize + 13 <= bytes.len()
        {
            if bytes[0] == 22 && bytes.len() > 13 {
                self.dtls = true;
            }
            return Traffic::Rtc;
        }
        if self.dtls && bytes.len() >= 12 && bytes[0] & 0xc0 == 0x80 {
            return Traffic::Rtc;
        }
        Traffic::Denied
    }
}
