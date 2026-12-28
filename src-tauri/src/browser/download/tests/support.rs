//! Test harness: local scripted HTTP origin, in-memory hooks and helpers.

#[path = "engine_support.rs"]
mod engine_support;
pub(crate) use engine_support::FakeEngine;

use crate::browser::download::{ChooseOutcome, DownloadHooks, DownloadManager, DownloadRequest};
use crate::browser::model::{
    BrowserError, DownloadDelta, DownloadOffer, DownloadState, DownloadTask, DownloadTransport,
    ErrorCode,
};
use crate::browser::network::{EgressMode, ResolvedEgress};
use crate::proxy::ResolvedProxy;
use crate::runtime::paths::ProfilePaths;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub(crate) fn content_digest_header(bytes: &[u8]) -> String {
    format!("sha-256=:{}:", STANDARD.encode(Sha256::digest(bytes)))
}

pub(crate) fn body_of(len: usize) -> Vec<u8> {
    (0..len).map(|index| (index % 251) as u8).collect()
}

// ---------------------------------------------------------------------------
// Scripted local HTTP origin
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct RequestRecord {
    pub method: String,
    pub target: String,
    pub headers: HashMap<String, String>,
    pub line: String,
}

impl RequestRecord {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }
}

#[derive(Clone)]
pub(crate) struct ResourceOptions {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub content_type: String,
    pub content_encoding: Option<String>,
    pub content_digest: Option<String>,
    pub digest: Option<String>,
    /// Ignore `Range` and answer with a full 200 (server without range support).
    pub ignore_range: bool,
    /// Send the body in chunks of this size with a delay between chunks.
    pub chunk_size: usize,
    pub chunk_delay_ms: u64,
    /// Omit `Content-Length` and close the connection after the body (unknown total).
    pub no_content_length: bool,
    /// Only write this many body bytes, then close (short body / interrupted stream).
    pub truncate_body: Option<usize>,
    /// Write this many extra bytes beyond the declared range/length.
    pub extra_body_bytes: usize,
    /// Sleep after the body is written before closing the socket.
    pub hold_open_ms: u64,
    /// Sleep before sending any response headers.
    pub header_delay_ms: u64,
}

impl Default for ResourceOptions {
    fn default() -> Self {
        Self {
            etag: Some("\"v1\"".into()),
            last_modified: None,
            content_type: "application/octet-stream".into(),
            content_encoding: None,
            content_digest: None,
            digest: None,
            ignore_range: false,
            chunk_size: 0,
            chunk_delay_ms: 0,
            no_content_length: false,
            truncate_body: None,
            extra_body_bytes: 0,
            hold_open_ms: 0,
            header_delay_ms: 0,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct FixedReply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub chunk_size: usize,
    pub chunk_delay_ms: u64,
    pub hold_open_ms: u64,
}

impl FixedReply {
    pub(crate) fn new(status: u16) -> Self {
        Self {
            status,
            ..Default::default()
        }
    }

    pub(crate) fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.to_owned(), value.into()));
        self
    }

    pub(crate) fn body(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self
    }

    pub(crate) fn slow(mut self, chunk_size: usize, delay_ms: u64) -> Self {
        self.chunk_size = chunk_size;
        self.chunk_delay_ms = delay_ms;
        self
    }
}

#[derive(Clone)]
pub(crate) enum Reply {
    Resource(ResourceOptions),
    Fixed(FixedReply),
}

impl Reply {
    pub(crate) fn resource() -> Self {
        Self::Resource(ResourceOptions::default())
    }

    pub(crate) fn resource_with(options: ResourceOptions) -> Self {
        Self::Resource(options)
    }

    pub(crate) fn fixed(status: u16) -> Self {
        Self::Fixed(FixedReply::new(status))
    }

    /// Chainable body/header helpers for compact scripted fixed replies.
    pub(crate) fn body(self, body: impl Into<Vec<u8>>) -> Self {
        match self {
            Self::Fixed(fixed) => Self::Fixed(fixed.body(body)),
            other => other,
        }
    }

    pub(crate) fn header(self, name: &str, value: impl Into<String>) -> Self {
        match self {
            Self::Fixed(fixed) => Self::Fixed(fixed.header(name, value)),
            other => other,
        }
    }
}

struct ServerState {
    body: Vec<u8>,
    script: VecDeque<Reply>,
    default: Reply,
    requests: Vec<RequestRecord>,
    bytes_written: u64,
    stopped: bool,
}

pub(crate) struct TestServer {
    addr: SocketAddr,
    state: Arc<Mutex<ServerState>>,
    stop: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl TestServer {
    pub(crate) fn start(body: impl Into<Vec<u8>>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let addr = listener.local_addr().expect("local addr");
        let state = Arc::new(Mutex::new(ServerState {
            body: body.into(),
            script: VecDeque::new(),
            default: Reply::resource(),
            requests: Vec::new(),
            bytes_written: 0,
            stopped: false,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let accept_state = Arc::clone(&state);
        let accept_stop = Arc::clone(&stop);
        let accept_thread = std::thread::spawn(move || {
            while !accept_stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let conn_state = Arc::clone(&accept_state);
                        std::thread::spawn(move || {
                            let _ = handle_connection(stream, conn_state);
                        });
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            addr,
            state,
            stop,
            accept_thread: Some(accept_thread),
        }
    }

    pub(crate) fn port(&self) -> u16 {
        self.addr.port()
    }

    pub(crate) fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    pub(crate) fn set_body(&self, body: Vec<u8>) {
        self.state.lock().unwrap().body = body;
    }

    pub(crate) fn script(&self, replies: Vec<Reply>) {
        let mut state = self.state.lock().unwrap();
        state.script.clear();
        state.script.extend(replies);
    }

    pub(crate) fn push_reply(&self, reply: Reply) {
        self.state.lock().unwrap().script.push_back(reply);
    }

    pub(crate) fn set_default(&self, reply: Reply) {
        self.state.lock().unwrap().default = reply;
    }

    pub(crate) fn requests(&self) -> Vec<RequestRecord> {
        self.state.lock().unwrap().requests.clone()
    }

    pub(crate) fn request_count(&self) -> usize {
        self.state.lock().unwrap().requests.len()
    }

    pub(crate) fn bytes_written(&self) -> u64 {
        self.state.lock().unwrap().bytes_written
    }

    pub(crate) fn reset_requests(&self) {
        self.state.lock().unwrap().requests.clear();
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.addr);
        if let Some(thread) = self.accept_thread.take() {
            let _ = thread.join();
        }
    }
}

fn handle_connection(mut stream: TcpStream, state: Arc<Mutex<ServerState>>) -> std::io::Result<()> {
    // Winsock accepted sockets inherit the listener's nonblocking mode.
    // The per-connection thread waits for the first request and uses a timeout.
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 2048];
    loop {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            return Ok(());
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.windows(4).any(|window| window == b"\r\n\r\n") || buffer.len() > 64 * 1024 {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buffer);
    let head = text.split("\r\n\r\n").next().unwrap_or("").to_owned();
    let mut lines = head.split("\r\n");
    let line = lines.next().unwrap_or("").to_owned();
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let target = parts.next().unwrap_or("").to_owned();
    let mut headers = HashMap::new();
    for header in lines {
        if let Some((name, value)) = header.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let record = RequestRecord {
        method,
        target: target.clone(),
        headers,
        line: line.clone(),
    };
    let (reply, body) = {
        let mut state = state.lock().unwrap();
        state.requests.push(record.clone());
        let reply = state
            .script
            .pop_front()
            .unwrap_or_else(|| state.default.clone());
        let body = state.body.clone();
        (reply, body)
    };
    match reply {
        Reply::Resource(options) => write_resource(&mut stream, &state, &record, &body, &options),
        Reply::Fixed(fixed) => write_fixed(&mut stream, &state, &fixed),
    }
    Ok(())
}

fn write_response(
    stream: &mut TcpStream,
    state: &Arc<Mutex<ServerState>>,
    status: u16,
    headers: &[(String, String)],
    body: &[u8],
    chunk_size: usize,
    chunk_delay_ms: u64,
    hold_open_ms: u64,
) {
    let reason = match status {
        200 => "OK",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        416 => "Range Not Satisfiable",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Status",
    };
    let mut head = format!("HTTP/1.1 {status} {reason}\r\nConnection: close\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    let mut written = 0usize;
    if chunk_size == 0 {
        written += stream.write(body).unwrap_or(0);
        let _ = stream.flush();
    } else {
        for piece in body.chunks(chunk_size.max(1)) {
            if stream.write_all(piece).is_err() {
                break;
            }
            let _ = stream.flush();
            written += piece.len();
            if chunk_delay_ms > 0 {
                std::thread::sleep(Duration::from_millis(chunk_delay_ms));
            }
        }
    }
    if hold_open_ms > 0 {
        std::thread::sleep(Duration::from_millis(hold_open_ms));
    }
    state.lock().unwrap().bytes_written += written as u64;
}

fn write_fixed(stream: &mut TcpStream, state: &Arc<Mutex<ServerState>>, fixed: &FixedReply) {
    // Fixed replies are close-delimited unless the script explicitly sets
    // Content-Length, so tests can model short reads / wrong segment lengths.
    let headers = fixed.headers.clone();
    write_response(
        stream,
        state,
        fixed.status,
        &headers,
        &fixed.body,
        fixed.chunk_size,
        fixed.chunk_delay_ms,
        fixed.hold_open_ms,
    );
}

fn write_resource(
    stream: &mut TcpStream,
    state: &Arc<Mutex<ServerState>>,
    record: &RequestRecord,
    body: &[u8],
    options: &ResourceOptions,
) {
    if options.header_delay_ms > 0 {
        std::thread::sleep(Duration::from_millis(options.header_delay_ms));
    }
    let total = body.len();
    let mut status = 200u16;
    let mut slice: &[u8] = body;
    let mut content_range: Option<String> = None;
    let if_range_matches = match record.header("if-range") {
        Some(value) => options.etag.as_deref() == Some(value),
        None => true,
    };
    let range_start = if options.ignore_range || !if_range_matches {
        None
    } else {
        record
            .header("range")
            .and_then(|value| value.trim().strip_prefix("bytes="))
            .and_then(|value| value.split('-').next())
            .and_then(|value| value.trim().parse::<usize>().ok())
    };
    if let Some(start) = range_start {
        if start >= total {
            status = 416;
            slice = &[];
            content_range = Some(format!("bytes */{total}"));
        } else {
            status = 206;
            slice = &body[start..];
            content_range = Some(format!(
                "bytes {start}-{}/{}",
                total.saturating_sub(1),
                total
            ));
        }
    }
    let mut headers = vec![("Content-Type".to_owned(), options.content_type.clone())];
    if let Some(etag) = &options.etag {
        headers.push(("ETag".into(), etag.clone()));
    }
    if let Some(last_modified) = &options.last_modified {
        headers.push(("Last-Modified".into(), last_modified.clone()));
    }
    if let Some(encoding) = &options.content_encoding {
        headers.push(("Content-Encoding".into(), encoding.clone()));
    }
    if let Some(digest) = &options.content_digest {
        headers.push(("Content-Digest".into(), digest.clone()));
    }
    if let Some(digest) = &options.digest {
        headers.push(("Digest".into(), digest.clone()));
    }
    if let Some(range) = &content_range {
        headers.push(("Content-Range".into(), range.clone()));
    }
    let mut payload = slice.to_vec();
    for extra in 0..options.extra_body_bytes {
        payload.push(extra as u8);
    }
    let declared_len = if options.no_content_length {
        None
    } else {
        Some(payload.len())
    };
    if let Some(len) = declared_len {
        headers.push(("Content-Length".into(), len.to_string()));
    }
    let send_len = match options.truncate_body {
        Some(limit) => payload.len().min(limit),
        None => payload.len(),
    };
    let payload = &payload[..send_len];
    write_response(
        stream,
        state,
        status,
        &headers,
        payload,
        options.chunk_size,
        options.chunk_delay_ms,
        options.hold_open_ms,
    );
}

// ---------------------------------------------------------------------------
// Harness around DownloadManager
// ---------------------------------------------------------------------------

type Events = Arc<Mutex<Vec<(DownloadDelta, String)>>>;

pub(crate) struct Harness {
    _dir: Option<tempfile::TempDir>,
    pub paths: ProfilePaths,
    pub manager: DownloadManager,
    pub events: Events,
    route: Arc<Mutex<Result<ResolvedEgress, BrowserError>>>,
}

impl Harness {
    pub(crate) fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = ProfilePaths::isolated(dir.path());
        let mut harness = Self::open(paths);
        harness._dir = Some(dir);
        harness
    }

    /// Open a manager for an existing profile data directory (restart tests).
    pub(crate) fn open(paths: ProfilePaths) -> Self {
        let manager = DownloadManager::new(paths.clone());
        let events: Events = Arc::new(Mutex::new(Vec::new()));
        let route: Arc<Mutex<Result<ResolvedEgress, BrowserError>>> =
            Arc::new(Mutex::new(Ok(direct_route())));
        let emit_events = Arc::clone(&events);
        let proxy_route = Arc::clone(&route);
        manager.attach(DownloadHooks {
            emit: Arc::new(move |delta, owner| {
                emit_events.lock().unwrap().push((delta, owner));
            }),
            proxy: Arc::new(move || proxy_route.lock().unwrap().clone()),
        });
        Self {
            _dir: None,
            paths,
            manager,
            events,
            route,
        }
    }

    pub(crate) fn data_dir(&self) -> &Path {
        &self.paths.data
    }

    pub(crate) fn set_route(&self, route: ResolvedEgress) {
        *self.route.lock().unwrap() = Ok(route);
    }

    pub(crate) fn set_route_error(&self, error: BrowserError) {
        *self.route.lock().unwrap() = Err(error);
    }

    pub(crate) fn target_path(&self, dir: &Path, name: &str) -> PathBuf {
        dir.join(name)
    }

    pub(crate) fn make_offer(&self, url: &str, name: &str) -> DownloadOffer {
        self.make_offer_for(url, name, "main")
            .expect("create offer")
            .expect("offer present")
    }

    pub(crate) fn make_offer_for(
        &self,
        url: &str,
        name: &str,
        owner: &str,
    ) -> Result<Option<DownloadOffer>, BrowserError> {
        self.manager.create_offer(
            DownloadRequest {
                tab_id: "tab-1".into(),
                url: url.into(),
                method: "GET".into(),
                suggested_name: name.into(),
                size: None,
                mime: Some("application/octet-stream".into()),
                etag: None,
                last_modified: None,
                digest_sha256: None,
                transport: DownloadTransport::ManagedGet,
                final_url: Some(url.into()),
                status: Some(200),
                engine_transfer_id: None,
                route_version: None,
            },
            owner,
        )
    }

    /// Offer with explicit native-response identity metadata (final URL,
    /// ETag, MIME type, length, digest) as the Linux driver would provide.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn make_offer_with_identity(
        &self,
        url: &str,
        name: &str,
        final_url: Option<&str>,
        mime: Option<&str>,
        etag: Option<&str>,
        size: Option<u64>,
        digest_sha256: Option<&str>,
    ) -> Result<Option<DownloadOffer>, BrowserError> {
        self.manager.create_offer(
            DownloadRequest {
                tab_id: "tab-1".into(),
                url: url.into(),
                method: "GET".into(),
                suggested_name: name.into(),
                size,
                mime: mime.map(str::to_owned),
                etag: etag.map(str::to_owned),
                last_modified: None,
                digest_sha256: digest_sha256.map(str::to_owned),
                transport: DownloadTransport::ManagedGet,
                final_url: final_url.map(str::to_owned),
                status: Some(200),
                engine_transfer_id: None,
                route_version: None,
            },
            "main",
        )
    }

    pub(crate) fn choose(&self, offer_id: &str, target: &Path, overwrite: bool) -> ChooseOutcome {
        let outcome = self
            .manager
            .choose_with_outcome(offer_id, target.to_str(), false)
            .expect("choose");
        if overwrite
            && let Some(id) = outcome.decision_id.as_deref()
            && self
                .manager
                .snapshot()
                .2
                .iter()
                .any(|d| d.decision_id == id && d.kind == "overwrite")
        {
            return self
                .manager
                .answer_with_outcome(id, "overwrite")
                .expect("confirm existing file");
        }
        outcome
    }

    /// Create an offer and choose a fresh target, returning the created task id.
    pub(crate) fn start(&self, url: &str, dir: &Path, name: &str) -> (String, PathBuf) {
        let offer = self.make_offer(url, name);
        let target = dir.join(name);
        let outcome = self.choose(&offer.offer_id, &target, false);
        let task_id = outcome.task_id.expect("task created");
        (task_id, target)
    }

    pub(crate) fn events(&self) -> Vec<(DownloadDelta, String)> {
        self.events.lock().unwrap().clone()
    }

    pub(crate) fn clear_events(&self) {
        self.events.lock().unwrap().clear();
    }

    pub(crate) fn removed_offer_ids(&self) -> Vec<String> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(delta, _)| delta.removed_offer_id.clone())
            .collect()
    }

    pub(crate) fn removed_task_ids(&self) -> Vec<String> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(delta, _)| delta.removed_task_id.clone())
            .collect()
    }

    pub(crate) fn task(&self, task_id: &str) -> Option<DownloadTask> {
        self.manager
            .snapshot()
            .0
            .into_iter()
            .find(|task| task.id == task_id)
    }

    pub(crate) fn tasks(&self) -> Vec<DownloadTask> {
        self.manager.snapshot().0
    }

    /// Wait until the task satisfies `predicate`; panics with the last observed
    /// state on timeout.
    pub(crate) async fn wait_for(
        &self,
        task_id: &str,
        timeout: Duration,
        predicate: impl Fn(&DownloadTask) -> bool,
    ) -> DownloadTask {
        let deadline = Instant::now() + timeout;
        let mut last = None;
        loop {
            if let Some(task) = self.task(task_id) {
                if predicate(&task) {
                    return task;
                }
                last = Some(task);
            }
            if Instant::now() >= deadline {
                panic!("timed out waiting for task {task_id}; last={last:?}");
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    pub(crate) async fn wait_state(
        &self,
        task_id: &str,
        state: DownloadState,
        timeout: Duration,
    ) -> DownloadTask {
        self.wait_for(task_id, timeout, |task| task.state == state)
            .await
    }

    pub(crate) async fn wait_terminal(&self, task_id: &str, timeout: Duration) -> DownloadTask {
        self.wait_for(task_id, timeout, |task| task.state.is_terminal())
            .await
    }

    pub(crate) fn wait_for_sync(
        &self,
        task_id: &str,
        timeout: Duration,
        predicate: impl Fn(&DownloadTask) -> bool,
    ) -> DownloadTask {
        let deadline = Instant::now() + timeout;
        let mut last = None;
        loop {
            if let Some(task) = self.task(task_id) {
                if predicate(&task) {
                    return task;
                }
                last = Some(task);
            }
            if Instant::now() >= deadline {
                panic!("timed out waiting for task {task_id}; last={last:?}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

pub(crate) fn direct_route() -> ResolvedEgress {
    ResolvedEgress::direct(EgressMode::None)
}

pub(crate) fn http_proxy_route(port: u16) -> ResolvedEgress {
    ResolvedEgress {
        mode: EgressMode::Custom,
        proxy: Some(ResolvedProxy {
            kind: "http".into(),
            host: "127.0.0.1".into(),
            port,
            username: String::new(),
            password: String::new(),
        }),
        label: format!("http://127.0.0.1:{port}"),
        version: format!(
            "custom-{}",
            &sha256_hex(format!("127.0.0.1:{port}").as_bytes())[..16]
        ),
    }
}

pub(crate) fn not_found_error() -> BrowserError {
    BrowserError::new(ErrorCode::NotFound, false).detail("http-404")
}

pub(crate) const WAIT: Duration = Duration::from_secs(10);
