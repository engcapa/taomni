//! Native half of the private engine pipes. Only the supervisor allocates
//! handles and supplies Owners. Never expose the control channel to renderer IPC.
use crate::runtime::Owner;
use std::{
    collections::HashMap,
    io::{self, Read, Write},
    time::{Duration, Instant},
};
use uuid::Uuid;
mod dialogs;
pub mod driver;
pub(crate) mod media;
mod packets;
mod tools;

const MAX_EVENT: usize = 28 + 4 * 4096 * 4096;
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, PartialEq)]
pub enum Event {
    Paired,
    Heartbeat,
    Opened(Owner),
    Page(Owner, Vec<u8>),
    Transfer(Owner, Vec<u8>),
    Resume(Owner, u32),
    Disconnected(Owner),
    Shutdown,
}

#[derive(PartialEq)]
enum Phase {
    Pairing,
    Ready,
    Stopping,
    Closed,
}
struct Binding {
    owner: Owner,
    opened: bool,
    packets: packets::Packets,
}

pub struct Session<W> {
    writer: W,
    nonce: Uuid,
    principal: Owner,
    phase: Phase,
    deadline: Instant,
    ping: bool,
    last: u32,
    bindings: HashMap<u32, Binding>,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid browser session")
}

impl<W: Write> Session<W> {
    pub fn start(writer: W, principal: Owner, now: Instant) -> io::Result<Self> {
        if principal.host.is_nil() || principal.identity.is_nil() || principal.generation.is_nil() {
            return Err(invalid());
        }
        let mut session = Self {
            writer,
            nonce: Uuid::new_v4(),
            principal,
            phase: Phase::Pairing,
            deadline: now + TIMEOUT,
            ping: false,
            last: 0,
            bindings: HashMap::new(),
        };
        let mut hello = [b'H'; 17];
        hello[1..].copy_from_slice(session.nonce.as_bytes());
        session.write(0, &hello)?;
        Ok(session)
    }

    fn write(&mut self, handle: u32, body: &[u8]) -> io::Result<()> {
        let length = u32::try_from(body.len() + 4).map_err(|_| invalid())?;
        let result = self
            .writer
            .write_all(&length.to_le_bytes())
            .and_then(|_| self.writer.write_all(&handle.to_le_bytes()))
            .and_then(|_| self.writer.write_all(body))
            .and_then(|_| self.writer.flush());
        if result.is_err() {
            self.revoke();
        }
        result
    }

    pub fn revoke(&mut self) {
        self.phase = Phase::Closed;
        self.bindings.clear();
    }

    pub fn check_deadline(&mut self, now: Instant) -> io::Result<()> {
        if now >= self.deadline || self.phase == Phase::Closed {
            self.revoke();
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    }

    pub fn heartbeat(&mut self, now: Instant) -> io::Result<()> {
        self.check_deadline(now)?;
        if self.phase != Phase::Ready || self.ping {
            return Err(invalid());
        }
        self.ping = true;
        self.write(0, b"P")
    }

    pub fn open(&mut self, owner: Owner, now: Instant) -> io::Result<()> {
        self.check_deadline(now)?;
        let p = &self.principal;
        if self.phase != Phase::Ready
            || owner.host != p.host
            || owner.generation != p.generation
            || owner.identity != p.identity
            || owner.route_revision != p.route_revision
            || owner.window.is_nil()
            || owner.surface.is_nil()
            || self.bindings.len() >= 32
            || self
                .bindings
                .values()
                .any(|b| b.owner.surface == owner.surface)
        {
            return Err(invalid());
        }
        self.last = self.last.checked_add(1).ok_or_else(invalid)?;
        let mut command = [b'O'; 5];
        command[1..].copy_from_slice(&self.last.to_le_bytes());
        self.write(0, &command)?;
        self.bindings.insert(
            self.last,
            Binding {
                owner,
                opened: false,
                packets: packets::Packets::default(),
            },
        );
        Ok(())
    }

    /// Only the per-surface data path. Envelopes, control and handles cannot
    /// be chosen by data sent by the WebView.
    pub fn send(&mut self, owner: &Owner, body: &[u8], now: Instant) -> io::Result<bool> {
        self.check_deadline(now)?;
        if self.phase != Phase::Ready || body.is_empty() || body.len() > 65536 {
            return Err(invalid());
        }
        let (&id, binding) = self
            .bindings
            .iter_mut()
            .find(|(_, b)| b.opened && &b.owner == owner)
            .ok_or_else(invalid)?;
        let detached = binding.packets.command(body, owner.route_revision)?;
        self.write(id, body)?;
        Ok(detached)
    }

    fn disconnect(&mut self, owner: &Owner, now: Instant) -> io::Result<()> {
        let close = self
            .bindings
            .values()
            .find(|b| b.opened && &b.owner == owner)
            .ok_or_else(invalid)?
            .packets
            .disconnect()?;
        self.send(owner, &close, now).map(|_| ())
    }

    fn transfer(&mut self, owner: &Owner, body: &[u8], now: Instant) -> io::Result<()> {
        self.check_deadline(now)?;
        if self.phase != Phase::Ready
            || body.first() != Some(&b'D')
            || !(6..=32769).contains(&body.len())
        {
            return Err(invalid());
        }
        let (&id, _) = self
            .bindings
            .iter()
            .find(|(_, b)| b.opened && &b.owner == owner)
            .ok_or_else(invalid)?;
        self.write(id, body)
    }

    pub fn stop(&mut self, now: Instant) -> io::Result<()> {
        self.check_deadline(now)?;
        if self.phase != Phase::Ready {
            return Err(invalid());
        }
        self.phase = Phase::Stopping;
        self.deadline = now + TIMEOUT;
        self.write(0, b"Q")
    }

    /// Called by a dedicated reader. Check bounds before reserving memory.
    pub fn read(reader: &mut impl Read) -> io::Result<Vec<u8>> {
        let mut size = [0; 4];
        reader.read_exact(&mut size)?;
        let len = u32::from_le_bytes(size) as usize;
        if !(5..=MAX_EVENT + 4).contains(&len) {
            return Err(invalid());
        }
        let mut data = vec![0; len];
        reader.read_exact(&mut data)?;
        Ok(data)
    }

    /// EOF, malformed envelopes and unexpected replies invalidate all pages.
    pub fn accept(&mut self, input: io::Result<Vec<u8>>, now: Instant) -> io::Result<Event> {
        self.check_deadline(now)?;
        let result = input.and_then(|data| self.dispatch(data, now));
        if result.is_err() {
            self.revoke();
        }
        result
    }

    fn dispatch(&mut self, mut data: Vec<u8>, now: Instant) -> io::Result<Event> {
        if !(5..=MAX_EVENT + 4).contains(&data.len()) {
            return Err(invalid());
        }
        let id = u32::from_le_bytes(data[..4].try_into().unwrap());
        let body = &data[4..];
        if id == 0 {
            match body {
                [b'H', nonce @ ..]
                    if self.phase == Phase::Pairing && nonce == self.nonce.as_bytes() =>
                {
                    self.phase = Phase::Ready;
                    self.deadline = now + TIMEOUT;
                    Ok(Event::Paired)
                }
                b"P" if self.ping => {
                    self.ping = false;
                    if self.phase == Phase::Ready {
                        self.deadline = now + TIMEOUT;
                    }
                    Ok(Event::Heartbeat)
                }
                b"Q" if self.phase == Phase::Stopping => {
                    self.revoke();
                    Ok(Event::Shutdown)
                }
                _ => Err(invalid()),
            }
        } else {
            let binding = self.bindings.get_mut(&id).ok_or_else(invalid)?;
            let owner = binding.owner.clone();
            match body {
                b"open" if !binding.opened => {
                    binding.opened = true;
                    Ok(Event::Opened(owner))
                }
                b"end" if binding.opened => {
                    self.bindings.remove(&id);
                    Ok(Event::Disconnected(owner))
                }
                [b'R', sequence @ ..] if binding.opened && sequence.len() == 4 => {
                    let sequence = u32::from_le_bytes(sequence.try_into().map_err(|_| invalid())?);
                    Ok(Event::Resume(owner, sequence))
                }
                [b'D', rest @ ..] if binding.opened && (1..=32766).contains(&rest.len()) => {
                    Ok(Event::Transfer(owner, rest.to_vec()))
                }
                // Packets::event owns the protocol version, kind and payload checks.
                [b'T', b'B', ..] if binding.opened => {
                    binding.packets.event(body)?;
                    if body[3] == 12 {
                        // Only the authenticated supervisor can acknowledge
                        // a lost renderer. All prior validated commands are
                        // ordered before this receipt on the same outbox.
                        let mut drain = [b'T'; 5];
                        drain[1..].copy_from_slice(&binding.packets.sent().to_le_bytes());
                        self.write(id, &drain)?;
                    }
                    // Reuse the incoming allocation for large BGRA frames.
                    data.drain(..4);
                    // Internal HWND metadata must never reach the WebSocket.
                    if data[3] == 7 {
                        data.truncate(28);
                    }
                    Ok(Event::Page(owner, data))
                }
                _ => Err(invalid()),
            }
        }
    }
}

#[cfg(test)]
mod tests;
