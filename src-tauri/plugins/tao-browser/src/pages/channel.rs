use super::{Admission, Platform, connected::Connection};
use crate::session::Event;
use std::{
    io::{self, ErrorKind},
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tungstenite::{
    Error, HandshakeError, Message, WebSocket, accept_hdr_with_config,
    handshake::server::{Request, Response},
    protocol::WebSocketConfig,
};
use uuid::Uuid;

const TIMEOUT: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(4);
type Socket = WebSocket<TcpStream>;

fn closed() -> io::Error {
    io::Error::from(ErrorKind::ConnectionAborted)
}

fn permitted(request: &Request, host: &str) -> bool {
    let headers = request.headers();
    let single = |name| {
        let mut values = headers.get_all(name).iter();
        let value = values.next()?.to_str().ok()?;
        values.next().is_none().then_some(value)
    };
    request.uri().scheme().is_none()
        && request.uri().authority().is_none()
        && request.uri().path() == "/page"
        && request.uri().query().is_none()
        && single("host") == Some(host)
        && matches!(
            single("origin"),
            Some("tauri://localhost" | "http://tauri.localhost" | "https://tauri.localhost")
        )
        && !headers.contains_key("sec-websocket-protocol")
        && !headers.contains_key("authorization")
}

// A WebView can close TCP without sending a WebSocket close frame on
// window teardown. Discard that transport only. A malformed WebSocket,
// invalid payload or failed owner check must still fail the session.
fn disconnected(err: &Error) -> bool {
    matches!(
        err,
        Error::ConnectionClosed
            | Error::Protocol(tungstenite::error::ProtocolError::ResetWithoutClosingHandshake)
    ) || matches!(err, Error::Io(e) if matches!(e.kind(),
            ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset |
            ErrorKind::ConnectionAborted | ErrorKind::NotConnected))
}

fn pending(err: &Error) -> bool {
    matches!(err, Error::Io(e) if e.kind() == ErrorKind::WouldBlock)
}

fn wait(valid: bool, deadline: Instant) -> io::Result<()> {
    if !valid || Instant::now() >= deadline {
        return Err(closed());
    }
    thread::sleep(TICK);
    Ok(())
}

// A detached page has one drain budget. A late close or end notification
// cannot extend it again before the platform's bounded process-tree reap.
fn retirement_deadline(prior: Option<Instant>, now: Instant) -> Instant {
    prior.unwrap_or(now + TIMEOUT)
}

// A single absolute deadline also covers partial HTTP and WebSocket frames.
fn pair(
    listener: TcpListener,
    proof: Uuid,
    token: Uuid,
    live: impl Fn() -> bool,
) -> io::Result<Socket> {
    let until = Instant::now() + TIMEOUT;
    listener.set_nonblocking(true)?;
    let host = listener.local_addr()?.to_string();
    let stream = loop {
        match listener.accept() {
            Ok((sock, peer)) if peer.ip().is_loopback() => break sock,
            Err(e) if e.kind() == ErrorKind::WouldBlock => wait(live(), until)?,
            _ => return Err(closed()),
        }
    };
    drop(listener);
    stream.set_nonblocking(true)?;
    stream.set_nodelay(true)?;
    let config = WebSocketConfig::default()
        .max_frame_size(Some(65536))
        .max_message_size(Some(65536))
        .write_buffer_size(0)
        .max_write_buffer_size(4096 * 4096 * 4 + 1024);
    let mut attempt = accept_hdr_with_config(
        stream,
        |request: &Request, response: Response| {
            if permitted(request, &host) {
                Ok(response)
            } else {
                Err(tungstenite::http::Response::builder()
                    .status(403)
                    .body(None)
                    .unwrap())
            }
        },
        Some(config),
    );
    let mut socket = loop {
        match attempt {
            Ok(socket) => break socket,
            Err(HandshakeError::Interrupted(handshake)) => {
                wait(live(), until)?;
                attempt = handshake.handshake();
            }
            Err(_) => return Err(closed()),
        }
    };
    socket
        .send(Message::text(proof.to_string()))
        .map_err(|_| closed())?;
    loop {
        match socket.read() {
            Ok(Message::Text(secret))
                if secret.as_str() == token.to_string() && live() && Instant::now() < until =>
            {
                return Ok(socket);
            }
            Err(e) if pending(&e) => wait(live(), until)?,
            _ => return Err(closed()),
        }
    }
}

// Do not infer a running sandbox or an active policy from configured
// preferences. The signed CEF engine reports the policy of its verified
// context. The supervisor supplies the live process verdict separately.
fn attest(data: &mut [u8], expected: &str, verified: bool) -> io::Result<()> {
    let receipt = match expected {
        "restrictedFixture" => 0x101u32,
        "chromeDefault" => 0x201u32,
        _ => return Err(closed()),
    };
    if data.len() != 28 || data[16..20] != receipt.to_le_bytes() {
        return Err(closed());
    }
    data[18] = u8::from(verified);
    Ok(())
}

/// Monotonic for one host. Neither counter advances on timeout or revocation.
/// No address, private-tab identity or lease material leaves the native owner.
#[derive(Default)]
pub(super) struct Retirements {
    closed: AtomicU64,
    shutdown: AtomicU64,
}

impl Retirements {
    pub fn snapshot(&self) -> serde_json::Value {
        let shutdown = self.shutdown.load(Ordering::Acquire);
        serde_json::json!({
            "closed": self.closed.load(Ordering::Acquire),
            "shutdown": shutdown,
        })
    }
}

pub(super) fn serve(
    listener: TcpListener,
    secrets: (Uuid, Uuid),
    mut downloads: Option<crate::downloads::live::Connection>,
    mut recovery: Option<crate::recovery::Binding>,
    page: Admission,
    root: Arc<super::contexts::Root>,
    platform: Arc<dyn Platform>,
    stop: &AtomicBool,
    verified: &AtomicBool,
    retirements: &Retirements,
) -> io::Result<()> {
    let owner = &page.owner;
    let live = || !stop.load(Ordering::Acquire) && platform.current(owner.generation);
    // A trusted route revocation still owes the native close and shutdown
    // receipts. Dropping the pipes instead leaves the profile quarantined.
    // This predicate is only for retirement, never WebView I/O or admission.
    let can_finish = || {
        platform.current(owner.generation)
            && (!stop.load(Ordering::Acquire)
                || platform.reviewed_launch() && verified.load(Ordering::Acquire))
    };
    let mut socket = pair(listener, secrets.0, secrets.1, live)?;
    let context = root.context(owner, page.ephemeral)?;
    let mut media = super::media::Binding::new(&root, owner.identity, page.denials.clone());
    if !live() {
        return Err(closed());
    }
    let mut engine = Connection::open(root.pool.clone(), context, platform.as_ref(), &page, live)?;
    let until = Instant::now() + TIMEOUT;
    let mut ready = false;
    let mut flushing = None;
    let mut waiting_for_end = None;
    // Unmount closes the WebSocket immediately after a forced close. The
    // native owner still owes us the page receipt, end and (if final) Q.
    let mut detached = None;
    let mut lost = false;
    loop {
        let now = Instant::now();
        if !engine.current()
            || !ready && now >= until
            || detached.or(waiting_for_end).is_some_and(|end| now >= end)
        {
            return Err(closed());
        }
        if !live() {
            if !ready || !can_finish() || !engine.sandbox_verified() {
                return Err(closed());
            }
            // Detach the client before sending the owner-bound forced close.
            // An unmount or native close may have already started the drain.
            flushing = None;
            lost = true;
            if detached.is_none() {
                detached = Some(retirement_deadline(waiting_for_end, now));
                if waiting_for_end.is_none() {
                    engine.disconnect()?;
                }
            }
        }
        // A native warm-up can complete after the open receipt. Do not
        // derive isolation from an issued launch or a successful pipe pair.
        if ready && !verified.load(Ordering::Acquire) && engine.sandbox_verified() {
            verified.store(true, Ordering::Release);
        }
        if let Some(deadline) = flushing {
            match socket.flush() {
                Ok(()) => flushing = None,
                Err(e) if pending(&e) => {
                    wait(can_finish(), deadline)?;
                    continue;
                }
                Err(e) if ready && disconnected(&e) => {
                    flushing = None;
                    if waiting_for_end.is_none() {
                        engine.disconnect()?;
                        lost = true;
                    }
                    detached = Some(waiting_for_end.unwrap_or(deadline).min(deadline));
                }
                Err(_) => return Err(closed()),
            }
        }
        if ready
            && waiting_for_end.is_none()
            && detached.is_none()
            && engine.sandbox_verified()
            && let Some(transfers) = &mut downloads
        {
            transfers.activate()?;
            if let Some(next) = transfers.pending()? {
                engine.transfer(&next)?;
            }
        }
        let mut idle = true;
        if let Some(event) = engine.poll()? {
            idle = false;
            match event {
                Event::Opened(id) if &id == owner && !ready => {
                    if let Err(e) = socket.send(Message::text("ready")) {
                        if !disconnected(&e) {
                            return Err(closed());
                        }
                        engine.disconnect()?;
                        lost = true;
                        detached = Some(now + TIMEOUT);
                    }
                    verified.store(engine.sandbox_verified(), Ordering::Release);
                    ready = true;
                }
                Event::Resume(id, sequence)
                    if &id == owner && ready && engine.sandbox_verified() =>
                {
                    recovery.as_mut().ok_or_else(closed)?.committed(sequence);
                }
                Event::Transfer(id, data) if &id == owner && ready && engine.sandbox_verified() => {
                    downloads.as_ref().ok_or_else(closed)?.event(&data)?;
                }
                Event::Page(id, mut data) if &id == owner && ready => {
                    if data[3] == 6 && platform.reviewed_launch() {
                        let policy =
                            if cfg!(windows) && !crate::profile::ordinary_page(&page.destination) {
                                "restrictedFixture"
                            } else {
                                platform.transport()
                            };
                        attest(&mut data, policy, engine.sandbox_verified())?;
                    }
                    media.event(&mut data)?;
                    if matches!(data[3], 3 | 12) {
                        // A crashed renderer must not erase its last useful
                        // recovery checkpoint or count as an orderly close.
                        lost |= data[3] == 12;
                        // The renderer drops its WebSocket on the close receipt.
                        // Retain the session through end and, on the last page, Q.
                        if let Some(transfers) = &downloads {
                            transfers.deactivate()?;
                        }
                        if !lost && let Some(binding) = &mut recovery {
                            binding.closed();
                        }
                        if !page.ephemeral && data[3] == 3 && live() {
                            retirements.closed.fetch_add(1, Ordering::Release);
                        }
                        waiting_for_end =
                            Some(retirement_deadline(detached.or(waiting_for_end), now));
                    }
                    if let Some(deadline) = detached {
                        wait(can_finish(), deadline)?;
                        continue;
                    }
                    if let Err(e) = socket.send(Message::Binary(data.into())) {
                        if disconnected(&e) {
                            if waiting_for_end.is_none() {
                                engine.disconnect()?;
                                lost = true;
                            }
                            detached = Some(retirement_deadline(waiting_for_end, now));
                            continue;
                        }
                        if !pending(&e) {
                            return Err(closed());
                        }
                        // Tungstenite retains the unwritten suffix. Never resend a frame.
                        flushing = Some(retirement_deadline(waiting_for_end, now));
                        continue;
                    }
                }
                Event::Heartbeat => (),
                Event::Disconnected(id) if &id == owner => {
                    if !engine.finish()? {
                        return Ok(());
                    }
                    let deadline = retirement_deadline(detached.or(waiting_for_end), now);
                    while can_finish() && Instant::now() < deadline {
                        if engine.shutdown_received()? {
                            if !page.ephemeral && live() {
                                retirements.shutdown.fetch_add(1, Ordering::Release);
                            }
                            return Ok(());
                        }
                        wait(can_finish(), deadline)?;
                    }
                    return Err(closed());
                }
                _ => return Err(closed()),
            }
        }
        if let Some(deadline) = detached.or(waiting_for_end) {
            wait(can_finish() && engine.current(), deadline)?;
            continue;
        }
        if !live() {
            continue;
        }
        match socket.read() {
            Ok(Message::Binary(bytes)) if ready && live() && engine.current() => {
                let prepared = media.command(&bytes)?;
                if engine.send(prepared.as_deref().unwrap_or(&bytes))? {
                    detached = Some(now + TIMEOUT);
                }
                if let Some(binding) = &mut recovery {
                    binding.command(&bytes);
                }
            }
            // Revocation can race a successful non-blocking read. Never
            // forward this client command into the closing native channel.
            Ok(Message::Binary(_) | Message::Close(_)) if !live() && can_finish() => continue,
            Err(ref e) if !live() && can_finish() && disconnected(e) => continue,
            Err(e) if pending(&e) => {
                if idle {
                    thread::sleep(TICK);
                }
            }
            received
                if ready
                    && live()
                    && engine.current()
                    && (matches!(received, Ok(Message::Close(_)))
                        || received.as_ref().is_err_and(disconnected)) =>
            {
                // A window may be destroyed before the renderer can write
                // its command. Only the bound owner can be cancelled here.
                engine.disconnect()?;
                lost = true;
                detached = Some(now + TIMEOUT);
            }
            _ => return Err(closed()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neither_end_nor_shutdown_can_extend_a_detached_pages_deadline() {
        let now = Instant::now();
        let first = retirement_deadline(None, now);
        assert_eq!(first, now + TIMEOUT);
        assert_eq!(retirement_deadline(Some(first), first - TICK), first);
        let expired = retirement_deadline(Some(now), now + TIMEOUT);
        assert!(wait(true, expired).is_err());
        assert!(wait(false, first).is_err());
    }

    #[test]
    fn requires_a_matching_engine_policy_and_a_separate_sandbox_verdict() {
        let mut packet = [0u8; 28];
        for (mode, expected) in [(1, "restrictedFixture"), (2, "chromeDefault")] {
            packet[16..20].copy_from_slice(&[1, mode, 0, 0]);
            assert!(attest(&mut packet, "unavailable", true).is_err());
            assert!(attest(&mut packet, expected, false).is_ok());
            assert_eq!(packet[18], 0);
            let other = if mode == 1 {
                "chromeDefault"
            } else {
                "restrictedFixture"
            };
            assert!(attest(&mut packet, other, true).is_err());
            assert!(attest(&mut packet, expected, true).is_ok());
            assert_eq!(packet[18], 1);
            assert!(attest(&mut packet, expected, true).is_err());
        }
        assert!(attest(&mut packet[..12], "chromeDefault", true).is_err());
    }

    #[test]
    fn requires_packaged_origin_exact_authority_and_unique_headers() {
        let host = "127.0.0.1:40832";
        let valid = Request::builder()
            .uri("/page")
            .header("Host", host)
            .header("Origin", "tauri://localhost")
            .body(())
            .unwrap();
        assert!(permitted(&valid, host));
        assert!(!permitted(&valid, "localhost:40832"));
        for path in ["/page?url", "/", "http://127.0.0.1/page", "/page/"] {
            let mut request = valid.clone();
            *request.uri_mut() = path.parse().unwrap();
            assert!(!permitted(&request, host));
        }
        for value in [
            "null",
            "http://localhost:1980",
            "https://tauri.localhost.evil",
        ] {
            let mut request = valid.clone();
            request
                .headers_mut()
                .insert("origin", value.parse().unwrap());
            assert!(!permitted(&request, host));
        }
        for name in ["origin", "host", "authorization", "sec-websocket-protocol"] {
            let mut request = valid.clone();
            request
                .headers_mut()
                .append(name, "tauri://localhost".parse().unwrap());
            assert!(!permitted(&request, host));
        }
    }
}
