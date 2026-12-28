//! Migrated and new behavior tests for the local HTML preview backend.
mod document;
mod grant;
mod in_flight;
mod loopback;
mod network;
mod projects;
mod protocol;
mod session;

use crate::browser::local::{LocalOpened, LocalService};
use crate::browser::model::BrowserLocalGrant;
use crate::proxy::ResolvedProxy;
use crate::runtime::paths::ProfilePaths;
use base64::Engine;
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) const OWNER: &str = "main";
pub(crate) const OTHER_OWNER: &str = "browser-other";
pub(crate) const GENERATION: &str = "018f6811-b7b1-7000-8000-000000000001";

/// Isolated profile paths + a `LocalService` in its own scope.
pub(crate) struct Fixture {
    _directory: tempfile::TempDir,
    pub service: LocalService,
}

impl Fixture {
    pub(crate) fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let service = LocalService::new(ProfilePaths::isolated(directory.path()));
        Self {
            _directory: directory,
            service,
        }
    }

    pub(crate) fn dir(&self) -> &Path {
        self._directory.path()
    }

    pub(crate) fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.dir().join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, bytes).unwrap();
        path
    }

    pub(crate) fn html(&self, name: &str, body: &str) -> PathBuf {
        self.write(
            name,
            format!("<!doctype html><html><body>{body}</body></html>"),
        )
    }

    pub(crate) fn grant(
        &self,
        path: &Path,
        source: &str,
        owner: &str,
        generation: &str,
    ) -> BrowserLocalGrant {
        self.service
            .grant(
                path.to_str().unwrap(),
                source,
                None,
                owner,
                generation,
                None,
            )
            .unwrap()
    }

    pub(crate) fn open(
        &self,
        tab: &str,
        path: &Path,
        allow_network: bool,
        allow_scripts: bool,
        proxy_mode: &str,
        proxy: Option<ResolvedProxy>,
    ) -> LocalOpened {
        self.open_as(
            tab,
            path,
            OWNER,
            GENERATION,
            "local",
            allow_network,
            allow_scripts,
            proxy_mode,
            proxy,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open_as(
        &self,
        tab: &str,
        path: &Path,
        owner: &str,
        generation: &str,
        source: &str,
        allow_network: bool,
        allow_scripts: bool,
        proxy_mode: &str,
        proxy: Option<ResolvedProxy>,
    ) -> LocalOpened {
        let grant = self.grant(path, source, owner, generation);
        let consumed = self.service.consume_grant(&grant.grant_id, owner).unwrap();
        self.service
            .open(
                tab,
                owner,
                consumed,
                allow_network,
                allow_scripts,
                proxy_mode,
                proxy,
            )
            .unwrap()
    }

    /// Exercise the same one-document grant and token rotation as desktop consent;
    /// tests have no general allow-private policy flag or special network client.
    fn grant_local(&self, s: &LocalOpened, target: &str) -> LocalOpened {
        let origin = url::Url::parse(target)
            .unwrap()
            .origin()
            .ascii_serialization();
        self.service
            .set_development_origin(OWNER, &s.tab_id, &s.preview.token, Some(&origin))
            .unwrap()
    }

    pub(crate) fn open_local(&self, tab: &str, path: &Path) -> LocalOpened {
        self.open(tab, path, false, true, "app", None)
    }
}

pub(crate) fn request(url: &str) -> tauri::http::Request<Vec<u8>> {
    tauri::http::Request::builder()
        .uri(url)
        .body(Vec::new())
        .unwrap()
}

pub(crate) fn get(url: &str, owner: &str) -> tauri::http::Response<Vec<u8>> {
    crate::browser::local::protocol::serve(&request(url), owner)
}

pub(crate) fn token_prefix(url: &str) -> String {
    url.rsplit_once('/').unwrap().0.to_string()
}

/// Build the `_net/<base64url>` capability URL for one remote resource.
pub(crate) fn net_url(opened: &LocalOpened, target: &str) -> String {
    format!(
        "{}/_net/{}",
        token_prefix(&opened.preview.url),
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(target)
    )
}

pub(crate) fn body_text(response: &tauri::http::Response<Vec<u8>>) -> String {
    String::from_utf8_lossy(response.body()).into_owned()
}

/// Scripted local TCP HTTP server for transport tests. Each accepted
/// connection reads one request and writes the handler's raw response.
pub(crate) struct TestServer {
    pub(crate) endpoint: String,
    requests: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl TestServer {
    pub(crate) fn spawn<F>(count: usize, handler: F) -> Self
    where
        F: Fn(usize, &str) -> Vec<u8> + Send + 'static,
    {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};
        use std::time::Duration;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let observed = requests.clone();
        let handle = std::thread::spawn(move || {
            for index in 0..count {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut buffer = [0u8; 32768];
                let length = stream.read(&mut buffer).unwrap_or(0);
                let text = String::from_utf8_lossy(&buffer[..length]).into_owned();
                observed.lock().unwrap().push(text.clone());
                let response = handler(index, &text);
                let _ = stream.write_all(&response);
                let _ = stream.flush();
            }
        });
        Self {
            endpoint,
            requests,
            handle: Some(handle),
        }
    }

    pub(crate) fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }

    pub(crate) fn join(mut self) -> Vec<String> {
        if let Some(handle) = self.handle.take() {
            handle.join().unwrap();
        }
        self.requests()
    }
}

pub(crate) fn raw_response(status: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut head = format!("HTTP/1.1 {status}\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    ));
    let mut bytes = head.into_bytes();
    bytes.extend_from_slice(body);
    bytes
}

pub(crate) fn http_ok(content_type: &str, body: &[u8]) -> Vec<u8> {
    raw_response("200 OK", &[("Content-Type", content_type)], body)
}
