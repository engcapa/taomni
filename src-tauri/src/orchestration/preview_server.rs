//! One explicitly confirmed, immutable plain-text preview per desktop owner.
//! No filesystem routes, script execution, CORS, proxying, or outbound requests.
use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError};
use super::domain_auth::is_desktop_human;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

pub(super) struct Previews(Mutex<State>);
struct State {
    epoch: Option<u64>,
    active: Option<Preview>,
}

impl Default for Previews {
    fn default() -> Self {
        Self(Mutex::new(State {
            epoch: Some(1),
            active: None,
        }))
    }
}

struct Preview {
    id: String,
    owner: String,
    port: u16,
    until: Instant,
    stop: mpsc::Sender<()>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Preview {
    fn drop(&mut self) {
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
    pub(super) fn close(&self) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.epoch = None;
        state.active = None;
    }
    pub(super) fn unlock(&self, epoch: u64) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).epoch = Some(epoch);
    }
    pub(super) fn start(
        &self,
        actor: &AuthenticatedPrincipal,
        p: &Value,
        epoch: u64,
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
        let mut state = self.0.lock().map_err(|_| unavailable())?;
        if state.epoch != Some(epoch) {
            return Err(denied());
        }
        if state.active.as_ref().is_some_and(Preview::running) {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.previewBusy",
            ));
        }
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|_| unavailable())?;
        listener.set_nonblocking(true).map_err(|_| unavailable())?;
        let port = listener.local_addr().map_err(|_| unavailable())?.port();
        let until = Instant::now() + Duration::from_secs(ttl);
        let id = uuid::Uuid::new_v4().simple().to_string();
        let (stop, rx) = mpsc::channel();
        let content = text.to_owned();
        let path = format!("/{id}");
        let worker = std::thread::Builder::new()
            .name("fleet-preview".into())
            .spawn(move || {
                while Instant::now() < until {
                    match rx.recv_timeout(Duration::from_millis(20)) {
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        _ => break,
                    }
                    match listener.accept() {
                        Ok((mut client, _)) => {
                            let _ = serve(&mut client, &path, port, &content, until);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                        Err(_) => break,
                    }
                }
            })
            .map_err(|_| unavailable())?;
        let preview = Preview {
            id,
            owner: actor.subject.clone(),
            port,
            until,
            stop,
            worker: Some(worker),
        };
        let result = preview.receipt();
        state.active = Some(preview);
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
        let mut state = self.0.lock().map_err(|_| unavailable())?;
        if let Some(preview) = state.active.as_ref().filter(|v| v.id == id) {
            if preview.owner != actor.subject {
                return Err(denied());
            }
            if !stop {
                return Ok(preview.receipt());
            }
            state.active = None;
        }
        Ok(json!({"serverId":id,"running":false}))
    }
}

impl Preview {
    fn running(&self) -> bool {
        Instant::now() < self.until && self.worker.as_ref().is_some_and(|t| !t.is_finished())
    }
    fn receipt(&self) -> Value {
        json!({"serverId":self.id,"running":self.running(),"bindAddr":"127.0.0.1",
            "allocatedPort":self.port,"path":format!("/{}",self.id)})
    }
}

fn serve(
    client: &mut TcpStream,
    path: &str,
    port: u16,
    text: &str,
    until: Instant,
) -> std::io::Result<()> {
    let timeout = Duration::from_millis(150);
    client.set_read_timeout(Some(timeout))?;
    client.set_write_timeout(Some(timeout))?;
    let mut buf = [0u8; 4096];
    let mut len = 0;
    let deadline = until.min(Instant::now() + timeout);
    while len < buf.len() && Instant::now() < deadline {
        let n = client.read(&mut buf[len..])?;
        if n == 0 {
            return Ok(());
        }
        len += n;
        if buf[..len].ends_with(b"\r\n\r\n") {
            break;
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
        || Instant::now() >= until
    {
        return Ok(());
    }
    write!(
        client,
        "HTTP/1.1 200 OK\r\nConnection: close\r\nCache-Control: no-store\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Security-Policy: default-src 'none'\r\nX-Content-Type-Options: nosniff\r\nContent-Length: {}\r\n\r\n{text}",
        text.len()
    )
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
