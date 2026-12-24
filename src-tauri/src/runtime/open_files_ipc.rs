//! Profile-scoped local IPC so OS "Open With" requests reuse a running desktop
//! instance for the same profile data directory instead of launching a second one.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio_util::sync::CancellationToken;

const MAX_LINE_BYTES: usize = 1024 * 1024;
const HANDOFF_RETRY_WINDOW: Duration = Duration::from_secs(3);
const HANDOFF_RETRY_DELAY: Duration = Duration::from_millis(25);
const IO_TIMEOUT: Duration = Duration::from_secs(3);
const TOKEN_FILE_NAME: &str = "open-files-ipc.token";

#[derive(Serialize, Deserialize)]
struct OpenFilesRequest {
    token: String,
    paths: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct OpenFilesResponse {
    ok: bool,
    #[serde(default)]
    pid: Option<u32>,
    #[serde(default)]
    error: Option<String>,
}

pub(crate) enum HandoffOutcome {
    Forwarded,
    Primary(OpenFilesServer),
    SecondaryNoOp,
}

pub(crate) struct OpenFilesServer {
    endpoint: Option<ServerEndpoint>,
    token: String,
    token_path: PathBuf,
    #[cfg(unix)]
    socket_path: PathBuf,
}

enum ServerEndpoint {
    #[cfg(windows)]
    Windows {
        pipe_name: String,
        server: tokio::net::windows::named_pipe::NamedPipeServer,
    },
    #[cfg(unix)]
    Unix {
        listener: tokio::net::UnixListener,
        _lock_file: std::fs::File,
    },
}

impl Drop for OpenFilesServer {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.token_path);
        #[cfg(unix)]
        {
            let _ = std::fs::remove_file(&self.socket_path);
        }
    }
}

fn normalized_profile_key(data_dir: &Path) -> String {
    let resolved = std::fs::canonicalize(data_dir)
        .or_else(|_| std::path::absolute(data_dir))
        .unwrap_or_else(|_| data_dir.to_path_buf());
    let mut text = resolved.to_string_lossy().into_owned();
    #[cfg(windows)]
    {
        if let Some(stripped) = text.strip_prefix(r"\\?\") {
            text = stripped.to_string();
        }
        text = text
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase();
    }
    #[cfg(not(windows))]
    {
        text = text.trim_end_matches('/').to_string();
    }
    let digest = Sha256::digest(text.as_bytes());
    hex::encode(&digest[..16])
}

fn generate_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn write_token_file(data_dir: &Path, token: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(data_dir).map_err(|e| format!("create profile dir: {e}"))?;
    let token_path = data_dir.join(TOKEN_FILE_NAME);
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&token_path)
            .map_err(|e| format!("write token file: {e}"))?;
        file.write_all(token.as_bytes())
            .map_err(|e| format!("write token bytes: {e}"))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&token_path, token).map_err(|e| format!("write token file: {e}"))?;
    }
    Ok(token_path)
}

fn read_token_file(data_dir: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(data_dir.join(TOKEN_FILE_NAME)).ok()?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[cfg(windows)]
fn windows_pipe_name(data_dir: &Path) -> String {
    format!(
        r"\\.\pipe\taomni-open-files-{}",
        normalized_profile_key(data_dir)
    )
}

#[cfg(unix)]
fn unix_socket_path(data_dir: &Path) -> PathBuf {
    std::env::temp_dir().join(format!(
        "taomni-open-files-{}.sock",
        normalized_profile_key(data_dir)
    ))
}

#[cfg(windows)]
fn allow_foreground_for_owner(pid: u32) {
    // SAFETY: Standard Win32 call granting the receiving process permission to
    // raise its existing window to the foreground before this launcher exits.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid);
    }
}

async fn handle_stream<S, F>(stream: S, expected_token: String, on_paths: F)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    F: FnOnce(Vec<String>),
{
    let (reader, mut writer) = tokio::io::split(stream);
    let mut limited = BufReader::new(tokio::io::AsyncReadExt::take(reader, MAX_LINE_BYTES as u64));
    let mut line = String::new();
    let read_res = tokio::time::timeout(IO_TIMEOUT, limited.read_line(&mut line)).await;
    let response = match read_res {
        Ok(Ok(n)) if n > 0 => match serde_json::from_str::<OpenFilesRequest>(line.trim()) {
            Ok(req)
                if subtle::ConstantTimeEq::ct_eq(
                    req.token.as_bytes(),
                    expected_token.as_bytes(),
                )
                .into() =>
            {
                on_paths(req.paths);
                OpenFilesResponse {
                    ok: true,
                    pid: Some(std::process::id()),
                    error: None,
                }
            }
            Ok(_) => OpenFilesResponse {
                ok: false,
                pid: None,
                error: Some("unauthorized".into()),
            },
            Err(_) => OpenFilesResponse {
                ok: false,
                pid: None,
                error: Some("invalid_request".into()),
            },
        },
        _ => OpenFilesResponse {
            ok: false,
            pid: None,
            error: Some("read_failed".into()),
        },
    };
    if let Ok(mut encoded) = serde_json::to_string(&response) {
        encoded.push('\n');
        let _ = tokio::time::timeout(IO_TIMEOUT, writer.write_all(encoded.as_bytes())).await;
        let _ = tokio::time::timeout(IO_TIMEOUT, writer.flush()).await;
    }
}

async fn exchange_request<S>(
    stream: S,
    token: String,
    paths: &[String],
) -> Result<OpenFilesResponse, String>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (reader, mut writer) = tokio::io::split(stream);
    let mut payload = serde_json::to_string(&OpenFilesRequest {
        token,
        paths: paths.to_vec(),
    })
    .map_err(|e| e.to_string())?;
    payload.push('\n');
    tokio::time::timeout(IO_TIMEOUT, writer.write_all(payload.as_bytes()))
        .await
        .map_err(|_| "write timed out".to_string())?
        .map_err(|e| e.to_string())?;
    tokio::time::timeout(IO_TIMEOUT, writer.flush())
        .await
        .map_err(|_| "flush timed out".to_string())?
        .map_err(|e| e.to_string())?;
    let mut limited = BufReader::new(tokio::io::AsyncReadExt::take(reader, MAX_LINE_BYTES as u64));
    let mut line = String::new();
    let bytes = tokio::time::timeout(IO_TIMEOUT, limited.read_line(&mut line))
        .await
        .map_err(|_| "read timed out".to_string())?
        .map_err(|e| e.to_string())?;
    if bytes == 0 {
        return Err("empty response".into());
    }
    serde_json::from_str::<OpenFilesResponse>(line.trim()).map_err(|e| e.to_string())
}

#[cfg(windows)]
async fn forward_windows(data_dir: &Path, pipe_name: &str, paths: &[String]) -> Result<(), String> {
    use tokio::net::windows::named_pipe::ClientOptions;

    const ERROR_FILE_NOT_FOUND: i32 = 2;
    const ERROR_PIPE_BUSY: i32 = 231;

    let deadline = Instant::now() + HANDOFF_RETRY_WINDOW;
    loop {
        match ClientOptions::new().open(pipe_name) {
            Ok(client) => {
                if let Some(token) = read_token_file(data_dir) {
                    match exchange_request(client, token, paths).await {
                        Ok(resp) if resp.ok => {
                            if let Some(pid) = resp.pid {
                                allow_foreground_for_owner(pid);
                            }
                            return Ok(());
                        }
                        Ok(resp) if resp.error.as_deref() == Some("unauthorized") => {
                            // Primary may still be writing its fresh token after winning the pipe.
                        }
                        Ok(resp) => {
                            return Err(resp.error.unwrap_or_else(|| "rejected".into()));
                        }
                        Err(err) if Instant::now() >= deadline => return Err(err),
                        Err(_) => {}
                    }
                }
            }
            Err(err) => {
                let code = err.raw_os_error();
                if !matches!(code, Some(ERROR_PIPE_BUSY | ERROR_FILE_NOT_FOUND)) {
                    return Err(err.to_string());
                }
            }
        }
        if Instant::now() >= deadline {
            return Err("timed out waiting for running Taomni instance".into());
        }
        tokio::time::sleep(HANDOFF_RETRY_DELAY).await;
    }
}

#[cfg(unix)]
async fn forward_unix(data_dir: &Path, socket_path: &Path, paths: &[String]) -> Result<(), String> {
    let deadline = Instant::now() + HANDOFF_RETRY_WINDOW;
    loop {
        match tokio::net::UnixStream::connect(socket_path).await {
            Ok(stream) => {
                if let Some(token) = read_token_file(data_dir) {
                    match exchange_request(stream, token, paths).await {
                        Ok(resp) if resp.ok => return Ok(()),
                        Ok(resp) if resp.error.as_deref() == Some("unauthorized") => {}
                        Ok(resp) => return Err(resp.error.unwrap_or_else(|| "rejected".into())),
                        Err(err) if Instant::now() >= deadline => return Err(err),
                        Err(_) => {}
                    }
                }
            }
            Err(err) if Instant::now() >= deadline => return Err(err.to_string()),
            Err(_) => {}
        }
        if Instant::now() >= deadline {
            return Err("timed out waiting for running Taomni instance".into());
        }
        tokio::time::sleep(HANDOFF_RETRY_DELAY).await;
    }
}

/// Bind the profile-scoped open-files listener, or forward `pending_paths` to
/// an already-running desktop instance for the same profile data directory.
pub(crate) async fn try_handoff_or_bind(
    data_dir: &Path,
    pending_paths: &[String],
) -> Result<HandoffOutcome, String> {
    #[cfg(windows)]
    {
        use tokio::net::windows::named_pipe::ServerOptions;
        const ERROR_ACCESS_DENIED: i32 = 5;

        let pipe_name = windows_pipe_name(data_dir);
        match ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create(&pipe_name)
        {
            Ok(server) => {
                let token = generate_token();
                let token_path = write_token_file(data_dir, &token)?;
                Ok(HandoffOutcome::Primary(OpenFilesServer {
                    endpoint: Some(ServerEndpoint::Windows { pipe_name, server }),
                    token,
                    token_path,
                }))
            }
            Err(err) if err.raw_os_error() == Some(ERROR_ACCESS_DENIED) => {
                if pending_paths.is_empty() {
                    return Ok(HandoffOutcome::SecondaryNoOp);
                }
                forward_windows(data_dir, &pipe_name, pending_paths).await?;
                Ok(HandoffOutcome::Forwarded)
            }
            Err(err) => Err(format!("create open-files pipe: {err}")),
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(data_dir).map_err(|e| format!("create profile dir: {e}"))?;
        let lock_path = data_dir.join("open-files-ipc.lock");
        let lock_file = std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|e| format!("open lock file: {e}"))?;
        let socket_path = unix_socket_path(data_dir);
        match lock_file.try_lock() {
            Ok(()) => {
                let _ = std::fs::remove_file(&socket_path);
                let listener = tokio::net::UnixListener::bind(&socket_path)
                    .map_err(|e| format!("bind open-files socket: {e}"))?;
                let _ =
                    std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600));
                let token = generate_token();
                let token_path = write_token_file(data_dir, &token)?;
                Ok(HandoffOutcome::Primary(OpenFilesServer {
                    endpoint: Some(ServerEndpoint::Unix {
                        listener,
                        _lock_file: lock_file,
                    }),
                    token,
                    token_path,
                    socket_path,
                }))
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                if pending_paths.is_empty() {
                    return Ok(HandoffOutcome::SecondaryNoOp);
                }
                forward_unix(data_dir, &socket_path, pending_paths).await?;
                Ok(HandoffOutcome::Forwarded)
            }
            Err(std::fs::TryLockError::Error(err)) => Err(format!("lock open-files ipc: {err}")),
        }
    }
}

impl OpenFilesServer {
    pub(crate) async fn serve(self, app: tauri::AppHandle, cancel: CancellationToken) {
        self.serve_with(cancel, move |paths| {
            super::open_files::deliver(&app, paths);
        })
        .await;
    }

    async fn serve_with<F>(mut self, cancel: CancellationToken, on_paths: F)
    where
        F: Fn(Vec<String>) + Send + Sync + 'static,
    {
        let callback = std::sync::Arc::new(on_paths);
        let Some(endpoint) = self.endpoint.take() else {
            return;
        };
        match endpoint {
            #[cfg(windows)]
            ServerEndpoint::Windows {
                pipe_name,
                mut server,
            } => {
                use tokio::net::windows::named_pipe::ServerOptions;
                loop {
                    tokio::select! {
                        _ = cancel.cancelled() => break,
                        res = server.connect() => {
                            if let Err(err) = res {
                                tracing::warn!(%err, "open-files pipe accept failed");
                                break;
                            }
                        }
                    }
                    let connected = server;
                    let token = self.token.clone();
                    let cb = callback.clone();
                    let next_server = ServerOptions::new()
                        .reject_remote_clients(true)
                        .create(&pipe_name);
                    tokio::spawn(async move {
                        handle_stream(connected, token, move |paths| cb(paths)).await;
                    });
                    match next_server {
                        Ok(next) => server = next,
                        Err(err) => {
                            tracing::warn!(%err, "open-files pipe recreate failed");
                            break;
                        }
                    }
                }
            }
            #[cfg(unix)]
            ServerEndpoint::Unix {
                listener,
                _lock_file,
            } => loop {
                let stream = tokio::select! {
                    _ = cancel.cancelled() => break,
                    res = listener.accept() => match res {
                        Ok((stream, _)) => stream,
                        Err(err) => {
                            tracing::warn!(%err, "open-files socket accept failed");
                            break;
                        }
                    }
                };
                let token = self.token.clone();
                let cb = callback.clone();
                tokio::spawn(async move {
                    handle_stream(stream, token, move |paths| cb(paths)).await;
                });
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[tokio::test]
    async fn forwards_files_to_primary_and_isolates_profiles() {
        let root = tempfile::tempdir().unwrap();
        let profile_a = root.path().join("profile-a");
        let profile_b = root.path().join("profile-b");

        let HandoffOutcome::Primary(server_a) = try_handoff_or_bind(&profile_a, &[]).await.unwrap()
        else {
            panic!("expected primary for profile A");
        };
        // A second profile gets its own independent primary listener.
        let HandoffOutcome::Primary(server_b) = try_handoff_or_bind(&profile_b, &[]).await.unwrap()
        else {
            panic!("expected primary for profile B");
        };

        let received_a: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
        let received_a_cb = received_a.clone();
        let cancel = CancellationToken::new();
        let task_a = tokio::spawn(server_a.serve_with(cancel.clone(), move |paths| {
            received_a_cb.lock().unwrap().push(paths);
        }));
        let task_b = tokio::spawn(server_b.serve_with(cancel.clone(), |_| {}));

        // No-arg second launch does not exit or forward.
        assert!(matches!(
            try_handoff_or_bind(&profile_a, &[]).await.unwrap(),
            HandoffOutcome::SecondaryNoOp
        ));

        // Second launch with files hands off to profile A.
        let batch = vec![
            r"C:\tmp\打开 100% #1.txt".to_string(),
            r"C:\tmp\alpha.txt".to_string(),
        ];
        assert!(matches!(
            try_handoff_or_bind(&profile_a, &batch).await.unwrap(),
            HandoffOutcome::Forwarded
        ));

        // Concurrent second handoffs both arrive intact.
        let b1 = vec!["one.txt".to_string()];
        let b2 = vec!["two.txt".to_string()];
        let (r1, r2) = tokio::join!(
            try_handoff_or_bind(&profile_a, &b1),
            try_handoff_or_bind(&profile_a, &b2),
        );
        assert!(matches!(r1.unwrap(), HandoffOutcome::Forwarded));
        assert!(matches!(r2.unwrap(), HandoffOutcome::Forwarded));

        let got = received_a.lock().unwrap().clone();
        assert_eq!(got.len(), 3);
        assert!(got.contains(&batch));
        assert!(got.contains(&b1));
        assert!(got.contains(&b2));

        cancel.cancel();
        let _ = task_a.await;
        let _ = task_b.await;

        // After shutdown, a fresh launch becomes primary again.
        let HandoffOutcome::Primary(_rebound) =
            try_handoff_or_bind(&profile_a, &batch).await.unwrap()
        else {
            panic!("expected rebound primary after shutdown");
        };
    }

    #[tokio::test]
    async fn rejects_request_with_wrong_token() {
        let root = tempfile::tempdir().unwrap();
        let profile = root.path().join("profile-auth");
        let HandoffOutcome::Primary(server) = try_handoff_or_bind(&profile, &[]).await.unwrap()
        else {
            panic!("expected primary");
        };
        let received: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
        let received_cb = received.clone();
        let cancel = CancellationToken::new();
        let task = tokio::spawn(server.serve_with(cancel.clone(), move |paths| {
            received_cb.lock().unwrap().push(paths);
        }));

        #[cfg(windows)]
        {
            let client = tokio::net::windows::named_pipe::ClientOptions::new()
                .open(windows_pipe_name(&profile))
                .unwrap();
            let resp = exchange_request(client, "wrong-token".into(), &["a.txt".into()])
                .await
                .unwrap();
            assert!(!resp.ok);
            assert_eq!(resp.error.as_deref(), Some("unauthorized"));
        }
        #[cfg(unix)]
        {
            let client = tokio::net::UnixStream::connect(unix_socket_path(&profile))
                .await
                .unwrap();
            let resp = exchange_request(client, "wrong-token".into(), &["a.txt".into()])
                .await
                .unwrap();
            assert!(!resp.ok);
            assert_eq!(resp.error.as_deref(), Some("unauthorized"));
        }
        assert!(received.lock().unwrap().is_empty());

        cancel.cancel();
        let _ = task.await;
    }
}
