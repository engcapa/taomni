//! Shared windowless process-actor I/O primitives for Claude Code, Codex, and ACP (§5.1–§5.2).

use super::adapters::LivenessState;
use super::contract::{ErrorCode, OrchestrationError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, BufReader};
use tokio::process::ChildStderr;

pub const MAX_STDERR_BYTES: usize = 16 * 1024;
pub const MAX_STDOUT_LINE_BYTES: usize = 4 * 1024 * 1024;
pub const DEFAULT_STOP_GRACE_MS: u64 = 1_500;

/// The receiving process may parse an unterminated last line at EOF.
/// Keep the outer brace until the live request is still admissible on
/// the *writable* poll. A failed writer must be closed, never reused.
pub(super) async fn write_guarded_decision(
    pipe: &mut (impl tokio::io::AsyncWrite + Unpin),
    payload: &str,
    current: &(dyn Fn() -> bool + Send + Sync),
) -> std::io::Result<()> {
    use std::io::ErrorKind;
    use std::pin::Pin;
    use std::task::Poll;
    use tokio::io::AsyncWriteExt;

    let head = payload
        .strip_suffix('}')
        .filter(|text| text.starts_with('{') && !text.contains(['\r', '\n']))
        .ok_or(ErrorKind::InvalidData)?;
    if !current() {
        return Err(ErrorKind::PermissionDenied.into());
    }
    pipe.write_all(head.as_bytes()).await?;
    let mut remaining = b"}\n".as_slice();
    while !remaining.is_empty() {
        let written = std::future::poll_fn(|cx| {
            if !current() {
                return Poll::Ready(Err(ErrorKind::PermissionDenied.into()));
            }
            tokio::io::AsyncWrite::poll_write(Pin::new(&mut *pipe), cx, remaining)
        })
        .await?;
        if written == 0 {
            return Err(ErrorKind::WriteZero.into());
        }
        remaining = &remaining[written..];
    }
    pipe.flush().await
}

/// Exact binding key for a provider-native permission request (§5.1).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionKey {
    pub actor_generation: u64,
    pub provider_request_id: String,
    pub session_ref: String,
    pub turn_ref: Option<String>,
    pub tool_call_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PendingPermission {
    pub key: PermissionKey,
    pub raw_request_id: Value,
    pub tool_name: String,
    pub tool_input: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PermissionDecision {
    AllowOnce { updated_input: Option<Value> },
    DenyOnce { message: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProcessExitProof {
    pub pid: Option<u32>,
    pub exit_code: Option<i32>,
    pub confirmed_exited: bool,
    pub liveness: LivenessState,
}

pub enum LineRead {
    Line,
    Truncated,
    Eof,
}

/// Low-level command builder. Successful return transfers ownership of the
/// prepared resources to the caller. Fleet actors retain the rollback guard
/// through OS spawn with prepare_windowless_command instead.
pub fn configure_windowless_command(
    binary: &str,
    args: &[String],
    worktree_cwd: &Path,
    proxy_url: Option<&str>,
    extra_env: &[(String, String)],
) -> Result<tokio::process::Command, OrchestrationError> {
    prepare_windowless_command(binary, args, worktree_cwd, proxy_url, extra_env)
        .and_then(super::provider_guard::PreparedCommand::into_command)
}

pub(super) fn prepare_windowless_command(
    binary: &str,
    args: &[String],
    worktree_cwd: &Path,
    proxy_url: Option<&str>,
    extra_env: &[(String, String)],
) -> Result<super::provider_guard::PreparedCommand, OrchestrationError> {
    if !worktree_cwd.is_dir() {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.invalidWorktreeCwd",
        ));
    }
    let mut cmd = super::provider_guard::command(binary, worktree_cwd, extra_env)?;
    cmd.args(args)
        .current_dir(worktree_cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(target_os = "linux")]
    {
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    if let Some(proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        let parsed = url::Url::parse(proxy).map_err(|_| super::provider_private::unavailable())?;
        if !matches!(parsed.scheme(), "http" | "https" | "socks5" | "socks5h")
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return Err(super::provider_private::unavailable());
        }
        cmd.env("HTTP_PROXY", proxy)
            .env("HTTPS_PROXY", proxy)
            .env("ALL_PROXY", proxy)
            .env("NO_PROXY", "127.0.0.1,localhost");
    }
    Ok(cmd)
}

pub fn terminate_process_group(pid: Option<u32>) {
    #[cfg(unix)]
    if let Some(pid) = pid {
        // SAFETY: child was spawned with `process_group(0)` so `-pid` targets only its private group.
        unsafe {
            libc::kill(-(pid as i32), libc::SIGTERM);
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
    }
}

pub async fn read_bounded_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    out: &mut Vec<u8>,
    limit: usize,
) -> std::io::Result<LineRead> {
    out.clear();
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return Ok(if out.is_empty() {
                LineRead::Eof
            } else {
                LineRead::Line
            });
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if out.len() + take > limit {
                reader.consume(take);
                return Ok(LineRead::Truncated);
            }
            out.extend_from_slice(&available[..take]);
            reader.consume(take);
            return Ok(LineRead::Line);
        }
        let len = available.len();
        if out.len() + len > limit {
            reader.consume(len);
            loop {
                let rem = reader.fill_buf().await?;
                if rem.is_empty() {
                    return Ok(LineRead::Truncated);
                }
                if let Some(pos) = rem.iter().position(|&b| b == b'\n') {
                    reader.consume(pos + 1);
                    return Ok(LineRead::Truncated);
                }
                let rlen = rem.len();
                reader.consume(rlen);
            }
        }
        out.extend_from_slice(available);
        reader.consume(len);
    }
}

pub fn spawn_bounded_stderr_drain(stderr: ChildStderr, target: Arc<StdMutex<String>>) {
    tokio::spawn(async move {
        let mut reader = BufReader::new(stderr);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match read_bounded_line(&mut reader, &mut buf, 64 * 1024).await {
                Ok(LineRead::Eof) | Err(_) => break,
                Ok(LineRead::Line) | Ok(LineRead::Truncated) => {
                    let text = String::from_utf8_lossy(&buf);
                    let mut guard = target.lock().unwrap_or_else(|e| e.into_inner());
                    guard.push_str(&text);
                    if guard.len() > MAX_STDERR_BYTES {
                        let keep = guard.len() - MAX_STDERR_BYTES;
                        let mut cut = keep;
                        while cut < guard.len() && !guard.is_char_boundary(cut) {
                            cut += 1;
                        }
                        guard.drain(..cut);
                    }
                }
            }
        }
    });
}
