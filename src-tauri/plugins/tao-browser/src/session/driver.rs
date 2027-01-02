//! Nonblocking supervisor interface for a pair of already verified pipes.
//! The platform owner retains the child and the lease until the process tree
//! has exited. This module cannot select a path, spawn a child or reopen one.
use super::{Event, Owner, Phase, Session, invalid};
use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
#[cfg(test)]
mod tests;

const INTERVAL: Duration = Duration::from_secs(2);
const MAX_COMMAND: usize = 65536 + 8;

struct Outbox {
    tx: SyncSender<Vec<u8>>,
    packet: Vec<u8>,
    revoked: Arc<AtomicBool>,
}

impl Drop for Outbox {
    fn drop(&mut self) {
        self.revoked.store(true, Ordering::Release);
    }
}

impl Write for Outbox {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_COMMAND - self.packet.len() {
            return Err(invalid());
        }
        self.packet.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        // Keep the three writes for an envelope atomic at the queue boundary.
        self.tx
            .try_send(std::mem::take(&mut self.packet))
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
}

pub struct Driver {
    session: Option<Session<Outbox>>,
    incoming: Option<Receiver<io::Result<Vec<u8>>>>,
    reader: JoinHandle<()>,
    writer: JoinHandle<io::Result<()>>,
    next_ping: Instant,
    shutdown: bool,
}

impl Driver {
    pub fn attach(
        owner: Owner,
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
        now: Instant,
    ) -> io::Result<Self> {
        let (tx, outgoing) = mpsc::sync_channel::<Vec<u8>>(128);
        let revoked = Arc::new(AtomicBool::new(false));
        let stop = revoked.clone();
        let session = Session::start(
            Outbox {
                tx,
                packet: vec![],
                revoked,
            },
            owner,
            now,
        )?;
        let writer = thread::Builder::new()
            .name("browser-write".into())
            .spawn(move || {
                let mut writer = writer;
                while let Ok(packet) = outgoing.recv() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    writer.write_all(&packet)?;
                    writer.flush()?;
                }
                Ok(())
            })?;
        // A zero-capacity rendezvous prevents queued 64 MiB frames from
        // accumulating when the UI or owner stops polling.
        let (deliver, incoming) = mpsc::sync_channel(0);
        let reader = thread::Builder::new()
            .name("browser-read".into())
            .spawn(move || {
                let mut reader = reader;
                loop {
                    let message = Session::<Outbox>::read(&mut reader);
                    let terminal = message.is_err();
                    if deliver.send(message).is_err() || terminal {
                        break;
                    }
                }
            })?;
        Ok(Self {
            session: Some(session),
            incoming: Some(incoming),
            reader,
            writer,
            next_ping: now + INTERVAL,
            shutdown: false,
        })
    }

    fn active(&mut self) -> io::Result<&mut Session<Outbox>> {
        self.session.as_mut().ok_or_else(invalid)
    }

    fn command<T>(
        &mut self,
        apply: impl FnOnce(&mut Session<Outbox>) -> io::Result<T>,
    ) -> io::Result<T> {
        let session = self.active()?;
        let result = apply(session);
        // A bad tab command can be rejected locally. A terminal session
        // error must drop its outbox now, even if the caller stops polling.
        if session.phase == Phase::Closed {
            self.revoke();
        }
        result
    }

    pub fn open(&mut self, owner: Owner, now: Instant) -> io::Result<()> {
        self.command(|session| session.open(owner, now))
    }

    pub fn disconnect(&mut self, owner: &Owner, now: Instant) -> io::Result<()> {
        self.command(|session| session.disconnect(owner, now))
    }

    pub fn send(&mut self, owner: &Owner, data: &[u8], now: Instant) -> io::Result<bool> {
        self.command(|session| session.send(owner, data, now))
    }

    pub(crate) fn transfer(&mut self, owner: &Owner, data: &[u8], now: Instant) -> io::Result<()> {
        self.command(|session| session.transfer(owner, data, now))
    }

    #[cfg(any(windows, test))]
    pub(crate) fn take_tool_window(
        &mut self,
        owner: &Owner,
        document: u32,
        request: u32,
    ) -> Option<u64> {
        let session = self.active().ok()?;
        if session.phase != Phase::Ready || session.check_deadline(Instant::now()).is_err() {
            return None;
        }
        session
            .bindings
            .values_mut()
            .find(|binding| binding.opened && &binding.owner == owner)?
            .packets
            .take_tool_window(document, request)
    }

    pub fn stop(&mut self, now: Instant) -> io::Result<()> {
        self.command(|session| session.stop(now))
    }

    /// Call regularly on the native supervisor, including while hidden. Any
    /// error is terminal. The caller must then stop the platform process tree.
    pub fn poll(&mut self, now: Instant, lease_current: bool) -> io::Result<Option<Event>> {
        if !lease_current || self.writer.is_finished() {
            self.revoke();
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let result = self.poll_inner(now);
        if result.is_err() || matches!(result, Ok(Some(Event::Shutdown))) {
            self.shutdown = result.is_ok();
            self.revoke();
        }
        result
    }

    pub(crate) fn drain_shutdown(&mut self, now: Instant) -> io::Result<bool> {
        let session = self.active()?;
        if session.phase != Phase::Stopping || !session.bindings.is_empty() {
            return Err(invalid());
        }
        // No live child needed for the buffered terminal response. The
        // owner still has to confirm all process exits before releasing data.
        match self.poll_inner(now) {
            Ok(Some(Event::Shutdown)) => {
                self.shutdown = true;
                self.revoke();
                Ok(true)
            }
            Ok(None | Some(Event::Heartbeat)) => Ok(false),
            _ => {
                self.revoke();
                Err(invalid())
            }
        }
    }

    fn poll_inner(&mut self, now: Instant) -> io::Result<Option<Event>> {
        let next = self.next_ping;
        let session = self.active()?;
        session.check_deadline(now)?;
        if now >= next && session.phase == Phase::Ready && !session.ping {
            session.heartbeat(now)?;
            self.next_ping = now + INTERVAL;
        }
        match self.incoming.as_ref().ok_or_else(invalid)?.try_recv() {
            Ok(data) => self.active()?.accept(data, now).map(Some),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }

    pub fn revoke(&mut self) {
        self.incoming.take();
        self.session.take();
    }

    /// Only call after the platform owner has confirmed tree exit and closed
    /// the peer endpoints. A protocol acknowledgement alone is insufficient.
    pub fn join_after_exit(mut self) -> io::Result<()> {
        self.revoke();
        let read = self.reader.join();
        let write = self.writer.join();
        read.map_err(|_| invalid())?;
        write.map_err(|_| invalid())??;
        if self.shutdown {
            Ok(())
        } else {
            Err(invalid())
        }
    }
}
