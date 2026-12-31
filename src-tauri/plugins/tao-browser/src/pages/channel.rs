use super::{Admission, EngineLease, Platform};
use crate::session::{Event, driver::Driver};
use std::{
    io::{self, ErrorKind},
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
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

struct Running {
    context: super::contexts::Context,
    driver: Option<Driver>,
    lease: Box<dyn EngineLease>,
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(mut driver) = self.driver.take() {
            driver.revoke();
            if self.lease.terminate_and_wait().is_ok() {
                let _ = driver.join_after_exit();
            } else {
                self.context.quarantine();
            }
        }
    }
}

pub(super) fn serve(
    listener: TcpListener,
    secrets: (Uuid, Uuid),
    page: Admission,
    root: Arc<super::contexts::Root>,
    platform: Arc<dyn Platform>,
    stop: &AtomicBool,
) -> io::Result<()> {
    let owner = &page.owner;
    let live = || !stop.load(Ordering::Acquire) && platform.current(owner.generation);
    let mut socket = pair(listener, secrets.0, secrets.1, live)?;
    let context = root.context(owner, page.ephemeral)?;
    if !live() {
        return Err(closed());
    }
    let (driver, lease) = platform.start(
        owner,
        &page.destination,
        &page.network,
        context.root(),
        context.cache(),
    )?;
    let mut engine = Running {
        context,
        driver: Some(driver),
        lease,
    };
    let driver = engine.driver.as_mut().ok_or_else(closed)?;
    let until = Instant::now() + TIMEOUT;
    let mut ready = false;
    let mut flushing = None;
    let mut waiting_for_end = None;
    loop {
        let now = Instant::now();
        if !live() || !engine.context.current() || !engine.lease.current() || !ready && now >= until
        {
            return Err(closed());
        }
        if let Some(deadline) = flushing {
            match socket.flush() {
                Ok(()) => flushing = None,
                Err(e) if pending(&e) => {
                    wait(live(), deadline)?;
                    continue;
                }
                Err(_) => return Err(closed()),
            }
        }
        let mut idle = true;
        if let Some(event) = driver.poll(now, live() && engine.lease.current())? {
            idle = false;
            match event {
                Event::Paired => driver.open(owner.clone(), now)?,
                Event::Opened(id) if &id == owner && !ready => {
                    socket.send(Message::text("ready")).map_err(|_| closed())?;
                    ready = true;
                }
                Event::Page(id, data) if &id == owner && ready => {
                    if data[3] == 3 {
                        // The renderer drops its WebSocket on the close receipt.
                        // Keep the private driver alive for end, Q and tree exit.
                        waiting_for_end = Some(now + TIMEOUT);
                    }
                    if let Err(e) = socket.send(Message::Binary(data.into())) {
                        if !pending(&e) {
                            return Err(closed());
                        }
                        // Tungstenite retains the unwritten suffix. Never resend a frame.
                        flushing = Some(now + TIMEOUT);
                        continue;
                    }
                }
                Event::Heartbeat => (),
                Event::Disconnected(id) if &id == owner => {
                    driver.stop(now)?;
                    while live() && engine.lease.current() {
                        match driver.poll(Instant::now(), live() && engine.lease.current())? {
                            Some(Event::Shutdown) => return Ok(()),
                            Some(Event::Heartbeat) | None => wait(live(), now + TIMEOUT)?,
                            _ => return Err(closed()),
                        }
                    }
                    return Err(closed());
                }
                _ => return Err(closed()),
            }
        }
        if let Some(deadline) = waiting_for_end {
            wait(live() && engine.lease.current(), deadline)?;
            continue;
        }
        match socket.read() {
            Ok(Message::Binary(bytes)) if ready && live() && engine.lease.current() => {
                driver.send(owner, &bytes, Instant::now())?
            }
            Err(e) if pending(&e) => {
                if idle {
                    thread::sleep(TICK);
                }
            }
            _ => return Err(closed()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
