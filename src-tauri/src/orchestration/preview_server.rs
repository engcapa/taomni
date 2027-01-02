//! One explicitly confirmed, immutable plain-text preview per desktop owner.
//! No filesystem routes, script execution, CORS, proxying, or outbound requests.
use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError};
use super::domain_auth::is_desktop_human;
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

const IO_BUDGET: Duration = Duration::from_millis(150);
const IO_POLL: Duration = Duration::from_millis(5);

// The short fence is separate from listener ownership. Vault/shutdown
// retire it under the service gate without joining or binding a socket.
pub(super) struct Previews {
    active: Mutex<Option<Preview>>,
    fence: Arc<Mutex<Fence>>,
}

struct Fence {
    epoch: u64,
    open: bool,
    shutdown: bool,
    active: Option<Arc<Lease>>,
}

struct Lease {
    id: String,
    owner: String,
    epoch: u64,
    until: Instant,
}

#[derive(Clone)]
struct Permit {
    fence: Arc<Mutex<Fence>>,
    lease: Arc<Lease>,
}

impl Permit {
    fn matches(&self, fence: &Fence) -> bool {
        fence.open
            && !fence.shutdown
            && fence.epoch == self.lease.epoch
            && fence
                .active
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(active, &self.lease))
            && Instant::now() < self.lease.until
    }

    fn live(&self) -> bool {
        self.fence.lock().is_ok_and(|fence| self.matches(&fence))
    }

    fn revoke(&self) {
        let mut fence = self.fence.lock().unwrap_or_else(|e| e.into_inner());
        if fence
            .active
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, &self.lease))
        {
            fence.active = None;
        }
    }

    // Each nonblocking, bounded socket write linearizes against retirement
    // under this fence, NOT the service authority gate. Bytes already
    // accepted by the OS before retirement cannot be recalled; no new
    // write is submitted after retirement or the monotonic deadline.
    fn write(
        &self,
        client: &mut TcpStream,
        bytes: &[u8],
        deadline: Instant,
    ) -> io::Result<Option<usize>> {
        let fence = self
            .fence
            .lock()
            .map_err(|_| io::Error::other("preview fence"))?;
        if !self.matches(&fence) || Instant::now() >= deadline {
            return Ok(None);
        }
        client.write(&bytes[..bytes.len().min(16 * 1024)]).map(Some)
    }
}

impl Default for Previews {
    fn default() -> Self {
        Self {
            active: Mutex::new(None),
            fence: Arc::new(Mutex::new(Fence {
                epoch: 1,
                open: true,
                shutdown: false,
                active: None,
            })),
        }
    }
}

struct Preview {
    port: u16,
    permit: Permit,
    stop: mpsc::Sender<()>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.permit.revoke();
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.invalidLocalPreview",
    )
}
fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.loopbackBindFailed",
    )
}

impl Previews {
    // No join, socket operation, or listener-state lock under the caller's
    // authority gate. Shutdown permanently prevents a later unlock.
    pub(super) fn retire(&self, shutdown: bool) {
        let mut fence = self.fence.lock().unwrap_or_else(|e| e.into_inner());
        fence.open = false;
        fence.shutdown |= shutdown;
        fence.active = None;
    }

    pub(super) fn close(&self) {
        self.retire(false);
        *self.active.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub(super) fn unlock(&self, epoch: u64) {
        let mut fence = self.fence.lock().unwrap_or_else(|e| e.into_inner());
        if fence.shutdown || epoch < fence.epoch || (!fence.open && epoch == fence.epoch) {
            return;
        }
        if fence.epoch != epoch {
            fence.active = None;
        }
        fence.epoch = epoch;
        fence.open = true;
    }

    fn issue(&self, lease: Arc<Lease>) -> Result<Permit, OrchestrationError> {
        let mut fence = self.fence.lock().map_err(|_| unavailable())?;
        if !fence.open || fence.shutdown || fence.epoch != lease.epoch || fence.active.is_some() {
            return Err(denied());
        }
        fence.active = Some(lease.clone());
        Ok(Permit {
            fence: self.fence.clone(),
            lease,
        })
    }

    pub(super) fn start(
        &self,
        actor: &AuthenticatedPrincipal,
        p: &Value,
        epoch: u64,
    ) -> Result<Value, OrchestrationError> {
        self.start_observed(actor, p, epoch, |_| {})
    }

    // The observer is a no-op in production and lets the loopback
    // regression synchronize after an actual partial socket read.
    fn start_observed(
        &self,
        actor: &AuthenticatedPrincipal,
        p: &Value,
        epoch: u64,
        mut observed: impl FnMut(usize) + Send + 'static,
    ) -> Result<Value, OrchestrationError> {
        let ttl = p["ttlSecs"].as_u64().unwrap_or(0);
        let text = p["text"].as_str().unwrap_or("");
        if !is_desktop_human(actor)
            || actor.channel != "desktop:main"
            || p["humanConfirmed"] != true
            || p["bindAddr"] != "127.0.0.1"
            || p["serviceKind"] != "http"
            || !(1..=super::domain_p2::MAX_TUNNEL_TTL_SECS).contains(&ttl)
            || text.is_empty()
            || text.len() > 64 * 1024
            || text.contains('\0')
        {
            return Err(denied());
        }
        let mut active = self.active.lock().map_err(|_| unavailable())?;
        {
            let fence = self.fence.lock().map_err(|_| unavailable())?;
            if !fence.open || fence.shutdown || fence.epoch != epoch {
                return Err(denied());
            }
        }
        if active.as_ref().is_some_and(Preview::running) {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.previewBusy",
            ));
        }
        // Release the previous inactive listener before allocating another
        // one. This mutex is never acquired by service authority retirement.
        *active = None;
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|_| unavailable())?;
        listener.set_nonblocking(true).map_err(|_| unavailable())?;
        let port = listener.local_addr().map_err(|_| unavailable())?.port();
        let until = Instant::now() + Duration::from_secs(ttl);
        let id = uuid::Uuid::new_v4().simple().to_string();
        let permit = self.issue(Arc::new(Lease {
            id: id.clone(),
            owner: actor.subject.clone(),
            epoch,
            until,
        }))?;
        let worker_permit = permit.clone();
        let (stop, rx) = mpsc::channel();
        let content = text.to_owned();
        let path = format!("/{id}");
        let worker = std::thread::Builder::new()
            .name("fleet-preview".into())
            .spawn(move || {
                while worker_permit.live() {
                    match rx.recv_timeout(Duration::from_millis(20)) {
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        _ => break,
                    }
                    if !worker_permit.live() {
                        break;
                    }
                    match listener.accept() {
                        Ok((mut client, _)) => {
                            let _ = serve(
                                &mut client,
                                &path,
                                port,
                                &content,
                                &worker_permit,
                                &mut observed,
                            );
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                        Err(_) => break,
                    }
                }
            })
            .map_err(|_| {
                permit.revoke();
                unavailable()
            })?;
        let preview = Preview {
            port,
            permit,
            stop,
            worker: Some(worker),
        };
        if !preview.running() {
            return Err(denied());
        }
        let result = preview.receipt();
        *active = Some(preview);
        Ok(result)
    }
    pub(super) fn status(
        &self,
        actor: &AuthenticatedPrincipal,
        id: &str,
        stop: bool,
    ) -> Result<Value, OrchestrationError> {
        if !is_desktop_human(actor) || actor.channel != "desktop:main" {
            return Err(denied());
        }
        let mut active = self.active.lock().map_err(|_| unavailable())?;
        if let Some(preview) = active.as_ref().filter(|v| v.permit.lease.id == id) {
            if preview.permit.lease.owner != actor.subject {
                return Err(denied());
            }
            if !stop {
                return Ok(preview.receipt());
            }
            *active = None;
        }
        Ok(json!({"serverId":id,"running":false}))
    }
}

impl Preview {
    fn running(&self) -> bool {
        self.permit.live() && self.worker.as_ref().is_some_and(|t| !t.is_finished())
    }
    fn receipt(&self) -> Value {
        let id = &self.permit.lease.id;
        json!({"serverId":id,"running":self.running(),"bindAddr":"127.0.0.1",
            "allocatedPort":self.port,"path":format!("/{id}")})
    }
}

fn serve(
    client: &mut TcpStream,
    path: &str,
    port: u16,
    text: &str,
    permit: &Permit,
    observed: &mut impl FnMut(usize),
) -> io::Result<()> {
    client.set_nonblocking(true)?;
    let mut buf = [0u8; 4096];
    let mut len = 0;
    let deadline = permit.lease.until.min(Instant::now() + IO_BUDGET);
    while len < buf.len() && permit.live() && Instant::now() < deadline {
        match client.read(&mut buf[len..]) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                len += n;
                observed(len);
                if buf[..len].ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(IO_POLL.min(deadline.saturating_duration_since(Instant::now())))
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let request = std::str::from_utf8(&buf[..len]).unwrap_or("");
    let host = format!("127.0.0.1:{port}");
    let hosts = request
        .lines()
        .filter_map(|s| s.split_once(':'))
        .filter(|(k, _)| k.eq_ignore_ascii_case("Host"))
        .map(|(_, v)| v.trim())
        .collect::<Vec<_>>();
    if !request.starts_with(&format!("GET {path} HTTP/1.1\r\n"))
        || !request.ends_with("\r\n\r\n")
        || hosts != [host.as_str()]
        || Instant::now() >= deadline
    {
        return Ok(());
    }
    let response = format!(
        "HTTP/1.1 200 OK\r\nConnection: close\r\nCache-Control: no-store\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Security-Policy: default-src 'none'\r\nX-Content-Type-Options: nosniff\r\nContent-Length: {}\r\n\r\n{text}",
        text.len()
    );
    let deadline = permit.lease.until.min(Instant::now() + IO_BUDGET);
    let mut sent = 0;
    while sent < response.len() {
        match permit.write(client, &response.as_bytes()[sent..], deadline) {
            Ok(None | Some(0)) => break,
            Ok(Some(n)) => sent += n,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(IO_POLL.min(deadline.saturating_duration_since(Instant::now())))
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[test]
fn preview_serves_only_confirmed_text_and_dies_on_lock() {
    use super::contract::{ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest};
    let svc = super::service::OrchestrationService::open_in_memory("preview").unwrap();
    let actor = AuthenticatedPrincipal::desktop_human("main", super::store::now_ms());
    let req = OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: "start".into(),
        command: "domain.execute".into(),
        params: json!({"action":"server.start","bindAddr":"127.0.0.1",
        "humanConfirmed":true,"ttlSecs":20,"serviceKind":"http","text":"approved text"}),
    };
    let response = svc.execute(&actor, req.clone());
    assert!(response.ok, "{response:?}");
    let result = response.result.unwrap();
    let port = result["allocatedPort"].as_u64().unwrap() as u16;
    let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    write!(
        client,
        "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n",
        result["path"].as_str().unwrap()
    )
    .unwrap();
    let mut body = String::new();
    client.read_to_string(&mut body).unwrap();
    assert!(body.ends_with("approved text"));
    assert_eq!(
        svc.execute(&actor, req.clone()).result.unwrap()["serverId"],
        result["serverId"]
    );
    svc.on_vault_locked(super::store::now_ms()).unwrap();
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    svc.on_vault_unlocked();
    // A committed start request is fenced, not an authorization receipt
    // that survives a Vault epoch change. Reconcile under a fresh request.
    let old = svc.execute(&actor, req.clone());
    assert_eq!(old.error.unwrap().code, ErrorCode::Unauthorized);
    assert!(old.result.is_none());
    let status = svc.execute(
        &actor,
        OrchestrationRequest {
            request_id: "reconcile-after-unlock".into(),
            params: json!({"action":"server.status","serverId":result["serverId"]}),
            ..req
        },
    );
    assert!(status.ok, "{status:?}");
    assert_eq!(status.result.unwrap()["running"], false);
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[cfg(test)]
#[path = "preview_fence_tests.rs"]
mod fence_tests;

#[test]
fn r2985_service_lock_and_shutdown_publish_the_veto_before_loopback_teardown() {
    use super::contract::{ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest};
    for permanent in [false, true] {
        let svc = Arc::new(
            super::service::OrchestrationService::open_in_memory("preview-fence").unwrap(),
        );
        let actor = AuthenticatedPrincipal::desktop_human("main", super::store::now_ms());
        let req = OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "preview".into(),
            command: "domain.execute".into(),
            params: json!({"action":"server.start","bindAddr":"127.0.0.1",
                "humanConfirmed":true,"ttlSecs":20,"serviceKind":"http","text":"approved disposable text"}),
        };
        let started = svc.execute(&actor, req.clone());
        assert!(started.ok, "{started:?}");
        let receipt = started.result.unwrap();
        let port = receipt["allocatedPort"].as_u64().unwrap() as u16;
        let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write!(
            client,
            "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n",
            receipt["path"].as_str().unwrap()
        )
        .unwrap();
        let revoker = svc.clone();
        let join = std::thread::spawn(move || {
            if permanent {
                revoker.shutdown();
            } else {
                revoker.on_vault_locked(super::store::now_ms()).unwrap();
            }
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        while !(if permanent {
            svc.is_frozen()
        } else {
            svc.is_vault_locked()
        }) && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(if permanent {
            svc.is_frozen()
        } else {
            svc.is_vault_locked()
        });
        // The actual service admission veto is visible, not just a
        // completed teardown. A final request fragment cannot authorize a write.
        let _ = client.write_all(b"\r\n");
        let mut data = Vec::new();
        match client.read_to_end(&mut data) {
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::ConnectionReset
                        | io::ErrorKind::ConnectionAborted
                        | io::ErrorKind::BrokenPipe
                ) => {}
            Err(e) => panic!("unexpected client result: {e}"),
        }
        assert!(data.is_empty());
        join.join().unwrap();
        assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
        svc.on_vault_unlocked();
        let fresh = svc.execute(
            &actor,
            OrchestrationRequest {
                request_id: "fresh".into(),
                ..req
            },
        );
        assert_eq!(fresh.ok, !permanent);
        svc.shutdown();
    }
}
