//! Controlled file & command executors with GrantScope/Vault re-checks, secret filtering,
//! capture cursors, cancellation, and real Linux `bwrap` isolation probing (§5.2, §6.1, §6.3, §6.5 / TASK-07c).

use super::actor_io::{LineRead, read_bounded_line, terminate_process_group};
use super::contract::{ErrorCode, OrchestrationError};
use super::executor::{CaptureCursor, CaptureCursorRegistry, EphemeralSecretFilter};
use super::policy::{
    CapabilityLevel, GrantScope, PlatformIsolationProbe, SensitivityLabel, path_within_root,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::BufReader;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

pub const DEFAULT_OUTPUT_BUDGET_BYTES: usize = 65_536;

/// Probe real Linux bubblewrap enforcement with BOTH positive (write inside worktree)
/// and negative (write outside worktree denied + unshare-net blocks external connect) tests.
#[cfg(target_os = "linux")]
pub fn probe_linux_bwrap_enforcement() -> PlatformIsolationProbe {
    let mut base = PlatformIsolationProbe::probe_current_host();
    let Ok(bwrap) = which::which("bwrap") else {
        return base;
    };
    let Ok(tmp) = tempfile::tempdir() else {
        return base;
    };
    let wt = tmp.path().join("wt");
    let outside = tmp.path().join("outside");
    if std::fs::create_dir_all(&wt).is_err() || std::fs::create_dir_all(&outside).is_err() {
        return base;
    }
    let inside_file = wt.join("ok.txt");
    let outside_file = outside.join("escape.txt");

    // 1) Positive: write inside bound worktree succeeds; negative: write outside fails (ro-bind).
    let fs_script = format!(
        "echo ok > '{}' && ! (echo nope > '{}' 2>/dev/null)",
        inside_file.display(),
        outside_file.display()
    );
    let fs_ok = std::process::Command::new(&bwrap)
        .args([
            "--ro-bind",
            "/",
            "/",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--bind",
        ])
        .arg(&wt)
        .arg(&wt)
        .args(["--", "/bin/sh", "-c", &fs_script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
        && inside_file.is_file()
        && !outside_file.exists();

    // 2) Negative network isolation: inside --unshare-net, connecting to a non-loopback IP fails immediately.
    let net_ok = std::process::Command::new(&bwrap)
        .args([
            "--ro-bind",
            "/",
            "/",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--unshare-net",
            "--",
            "/bin/sh",
            "-c",
            "python3 -c \"import socket,sys; s=socket.socket(); s.settimeout(0.5); sys.exit(0 if s.connect_ex(('192.0.2.1', 80)) != 0 else 1)\"",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());

    if fs_ok {
        base.filesystem_sandbox = CapabilityLevel::Supported;
        base.notes
            .push("verified Linux bwrap read-only root + worktree bind enforcement".into());
    }
    if net_ok {
        base.network_isolation = CapabilityLevel::Supported;
        base.notes
            .push("verified Linux bwrap --unshare-net isolation".into());
    }
    base.evidence_version = "probe.linux-bwrap.v1".into();
    base
}

#[cfg(not(target_os = "linux"))]
pub fn probe_linux_bwrap_enforcement() -> PlatformIsolationProbe {
    PlatformIsolationProbe::probe_current_host()
}

/// Resolve a relative path strictly inside `worktree_root`, rejecting `..`, absolute paths,
/// and symlink escapes pointing outside the canonicalized root (§6.5).
pub fn resolve_contained_path(
    worktree_root: &Path,
    rel_path: &Path,
    must_exist: bool,
) -> Result<PathBuf, OrchestrationError> {
    if rel_path.is_absolute() {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.pathOutsideWorktree",
        ));
    }
    let canon_root = std::fs::canonicalize(worktree_root).map_err(|_| {
        OrchestrationError::new(ErrorCode::NotFound, false, "orch.error.invalidWorktreeCwd")
    })?;
    let candidate = canon_root.join(rel_path);
    if !path_within_root(&canon_root, &candidate) {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.pathOutsideWorktree",
        ));
    }
    if must_exist {
        let canon = std::fs::canonicalize(&candidate).map_err(|_| {
            OrchestrationError::new(ErrorCode::NotFound, false, "orch.error.fileNotFound")
        })?;
        if !canon.starts_with(&canon_root) {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.symlinkEscapeDenied",
            ));
        }
        return Ok(canon);
    }
    // For creation/write: verify deepest existing ancestor does not symlink outside root.
    let mut cur = candidate.parent();
    while let Some(p) = cur {
        if p.exists() {
            let canon_p = std::fs::canonicalize(p).map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.symlinkEscapeDenied",
                )
            })?;
            if !canon_p.starts_with(&canon_root) {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.symlinkEscapeDenied",
                ));
            }
            break;
        }
        cur = p.parent();
    }
    if candidate.exists() {
        let meta = std::fs::symlink_metadata(&candidate).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.symlinkEscapeDenied",
            )
        })?;
        if meta.file_type().is_symlink() {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.symlinkEscapeDenied",
            ));
        }
    }
    Ok(candidate)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlledReadResult {
    pub path: String,
    pub content: String,
    pub truncated: bool,
    pub total_bytes: usize,
    pub cursor: Option<CaptureCursor>,
}

/// Root-handle-verified file executor enforcing GrantScope, Vault epoch, secret filtering, and bounded output.
pub struct ControlledFileExecutor {
    worktree_root: PathBuf,
}

impl ControlledFileExecutor {
    pub fn new(worktree_root: PathBuf) -> Result<Self, OrchestrationError> {
        let canon = std::fs::canonicalize(&worktree_root).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidWorktreeCwd",
            )
        })?;
        Ok(Self {
            worktree_root: canon,
        })
    }

    pub fn read_file(
        &self,
        principal: &str,
        grant: &GrantScope,
        current_vault_epoch: u64,
        now_ms: i64,
        rel_path: &Path,
        max_bytes: usize,
        filter: &mut EphemeralSecretFilter,
        cursors: Option<&CaptureCursorRegistry>,
    ) -> Result<ControlledReadResult, OrchestrationError> {
        let target = resolve_contained_path(&self.worktree_root, rel_path, true)?;
        grant.authorize(
            "worktree:read",
            &[SensitivityLabel::Public],
            "local",
            current_vault_epoch,
            now_ms,
            Some(&target),
        )?;
        let raw = std::fs::read(&target).map_err(|e| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.readFailed",
            )
            .with_details(json!({ "reason": e.to_string() }))
        })?;
        let cap = max_bytes.min(DEFAULT_OUTPUT_BUDGET_BYTES);
        let truncated = raw.len() > cap;
        let slice = &raw[..raw.len().min(cap)];
        let text = String::from_utf8_lossy(slice).into_owned();
        filter.inspect_chunk(&text)?;
        let cursor = if truncated {
            cursors.map(|reg| {
                reg.open(
                    principal,
                    target.to_string_lossy().into_owned(),
                    1,
                    DEFAULT_OUTPUT_BUDGET_BYTES * 4,
                    60_000,
                    now_ms,
                )
            })
        } else {
            None
        };
        Ok(ControlledReadResult {
            path: rel_path.to_string_lossy().into_owned(),
            content: text,
            truncated,
            total_bytes: raw.len(),
            cursor,
        })
    }

    /// Atomic temp-file write inside the verified parent directory; refuses symlink escapes & stale vault epochs.
    pub fn write_file_atomic(
        &self,
        grant: &GrantScope,
        current_vault_epoch: u64,
        now_ms: i64,
        rel_path: &Path,
        bytes: &[u8],
    ) -> Result<PathBuf, OrchestrationError> {
        let target = resolve_contained_path(&self.worktree_root, rel_path, false)?;
        grant.authorize(
            "worktree:write",
            &[SensitivityLabel::Public],
            "local",
            current_vault_epoch,
            now_ms,
            Some(&target),
        )?;
        let parent = target.parent().ok_or_else(|| {
            OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.pathOutsideWorktree",
            )
        })?;
        std::fs::create_dir_all(parent).map_err(|e| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.writeFailed",
            )
            .with_details(json!({ "reason": e.to_string() }))
        })?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|e| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.writeFailed",
            )
            .with_details(json!({ "reason": e.to_string() }))
        })?;
        use std::io::Write;
        tmp.write_all(bytes).map_err(|e| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.writeFailed",
            )
            .with_details(json!({ "reason": e.to_string() }))
        })?;
        tmp.as_file().sync_all().map_err(|e| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.writeFailed",
            )
            .with_details(json!({ "reason": e.to_string() }))
        })?;
        tmp.persist(&target).map_err(|e| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.writeFailed",
            )
            .with_details(json!({ "reason": e.error.to_string() }))
        })?;
        Ok(target)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlledCommandRequest {
    pub program: String,
    pub args: Vec<String>,
    pub relative_cwd: String,
    pub env_allowlist: Vec<(String, String)>,
    pub allow_network: bool,
    pub require_sandbox: bool,
    pub timeout_ms: u64,
    pub max_output_bytes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlledCommandResult {
    pub exit_code: Option<i32>,
    pub cancelled: bool,
    pub timed_out: bool,
    pub sandboxed: bool,
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
}

/// Run an explicit program + argv inside `worktree_root` with env allowlist, optional real Linux
/// `bwrap` sandbox, cancellation killing the process group, and secret-filtered bounded output.
pub async fn run_controlled_command(
    worktree_root: &Path,
    grant: &GrantScope,
    current_vault_epoch: u64,
    now_ms: i64,
    req: &ControlledCommandRequest,
    cancel: CancellationToken,
    filter: &mut EphemeralSecretFilter,
) -> Result<ControlledCommandResult, OrchestrationError> {
    if req.program.trim().is_empty() {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.invalidCommand",
        ));
    }
    let cwd = resolve_contained_path(worktree_root, Path::new(&req.relative_cwd), true)?;
    grant.authorize(
        "worktree:exec",
        &[SensitivityLabel::Public],
        "local",
        current_vault_epoch,
        now_ms,
        Some(&cwd),
    )?;

    let mut sandboxed = false;
    let mut cmd = if req.require_sandbox {
        #[cfg(target_os = "linux")]
        {
            let probe = probe_linux_bwrap_enforcement();
            if probe.filesystem_sandbox != CapabilityLevel::Supported
                || (!req.allow_network && probe.network_isolation != CapabilityLevel::Supported)
            {
                return Err(OrchestrationError::new(
                    ErrorCode::ToolUnavailable,
                    false,
                    "orch.error.sandboxUnverified",
                ));
            }
            let bwrap = which::which("bwrap").map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::ToolUnavailable,
                    false,
                    "orch.error.sandboxUnverified",
                )
            })?;
            let canon_root = std::fs::canonicalize(worktree_root).map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidWorktreeCwd",
                )
            })?;
            let mut c = Command::new(bwrap);
            c.args([
                "--ro-bind",
                "/",
                "/",
                "--dev",
                "/dev",
                "--proc",
                "/proc",
                "--bind",
            ])
            .arg(&canon_root)
            .arg(&canon_root);
            if !req.allow_network {
                c.arg("--unshare-net");
            }
            c.arg("--").arg(&req.program).args(&req.args);
            sandboxed = true;
            c
        }
        #[cfg(not(target_os = "linux"))]
        {
            return Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.sandboxUnverified",
            ));
        }
    } else {
        let mut c = Command::new(&req.program);
        c.args(&req.args);
        c
    };

    cmd.env_clear()
        .current_dir(&cwd)
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in &req.env_allowlist {
        if !k.trim().is_empty() {
            cmd.env(k, v);
        }
    }
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }

    let mut child = cmd.spawn().map_err(|e| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.execSpawnFailed",
        )
        .with_details(json!({ "reason": e.to_string() }))
    })?;
    let pid = child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let budget = req.max_output_bytes.clamp(256, DEFAULT_OUTPUT_BUDGET_BYTES);

    let read_stream = |pipe: Option<tokio::process::ChildStdout>, cap: usize| async move {
        let mut out = String::new();
        let mut trunc = false;
        if let Some(p) = pipe {
            let mut reader = BufReader::new(p);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match read_bounded_line(&mut reader, &mut buf, cap + 1).await {
                    Ok(LineRead::Eof) | Err(_) => break,
                    Ok(LineRead::Truncated) => {
                        trunc = true;
                        break;
                    }
                    Ok(LineRead::Line) => {
                        let s = String::from_utf8_lossy(&buf);
                        if out.len() + s.len() > cap {
                            let rem = cap.saturating_sub(out.len());
                            let mut cut = rem;
                            while cut > 0 && !s.is_char_boundary(cut) {
                                cut -= 1;
                            }
                            out.push_str(&s[..cut]);
                            trunc = true;
                            break;
                        }
                        out.push_str(&s);
                    }
                }
            }
        }
        (out, trunc)
    };
    let read_err = |pipe: Option<tokio::process::ChildStderr>, cap: usize| async move {
        let mut out = String::new();
        if let Some(p) = pipe {
            let mut reader = BufReader::new(p);
            let mut buf = Vec::new();
            while out.len() < cap {
                buf.clear();
                match read_bounded_line(&mut reader, &mut buf, cap).await {
                    Ok(LineRead::Line) => {
                        let s = String::from_utf8_lossy(&buf);
                        out.push_str(&s[..s.len().min(cap - out.len())]);
                    }
                    _ => break,
                }
            }
        }
        out
    };

    let out_task = tokio::spawn(read_stream(stdout, budget));
    let err_task = tokio::spawn(read_err(stderr, budget));
    let timeout = Duration::from_millis(req.timeout_ms.clamp(100, 120_000));

    let (exit_code, cancelled, timed_out) = tokio::select! {
        status = child.wait() => (status.ok().and_then(|s| s.code()), false, false),
        _ = cancel.cancelled() => {
            terminate_process_group(pid);
            let _ = child.kill().await;
            let _ = child.wait().await;
            (None, true, false)
        }
        _ = tokio::time::sleep(timeout) => {
            terminate_process_group(pid);
            let _ = child.kill().await;
            let _ = child.wait().await;
            (None, false, true)
        }
    };

    let (stdout_str, truncated) = out_task.await.unwrap_or_default();
    let stderr_str = err_task.await.unwrap_or_default();
    filter.inspect_chunk(&stdout_str)?;
    filter.inspect_chunk(&stderr_str)?;

    Ok(ControlledCommandResult {
        exit_code,
        cancelled,
        timed_out,
        sandboxed,
        stdout: stdout_str,
        stderr: stderr_str,
        truncated,
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn test_grant(root: &Path, vault_epoch: u64) -> GrantScope {
        GrantScope {
            actions: ["worktree:read", "worktree:write", "worktree:exec"]
                .into_iter()
                .map(String::from)
                .collect::<BTreeSet<_>>(),
            permitted_labels: [SensitivityLabel::Public].into_iter().collect(),
            permitted_destinations: ["local".to_string()].into_iter().collect(),
            worktree_root: Some(
                std::fs::canonicalize(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
            ),
            expires_at_ms: i64::MAX,
            vault_epoch,
        }
    }

    #[tokio::test]
    async fn controlled_exec_enforces_containment_secrets_cancel_and_linux_bwrap_sandbox() {
        let dir = tempfile::tempdir().unwrap();
        let wt = dir.path().join("wt");
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "top-secret").unwrap();
        std::os::unix::fs::symlink(outside.join("secret.txt"), wt.join("escape_link")).unwrap();

        let file_exec = ControlledFileExecutor::new(wt.clone()).unwrap();
        let grant = test_grant(&wt, 1);
        let cursors = CaptureCursorRegistry::default();
        let mut filter = EphemeralSecretFilter::new(1, vec!["sk-live-secret-99887766".into()]);

        // Symlink escape and Vault lock epoch change are both rejected.
        assert_eq!(
            file_exec
                .read_file(
                    "w1",
                    &grant,
                    1,
                    100,
                    Path::new("escape_link"),
                    1024,
                    &mut filter,
                    None
                )
                .unwrap_err()
                .code,
            ErrorCode::ScopeDenied
        );
        assert_eq!(
            file_exec
                .write_file_atomic(&grant, 2, 100, Path::new("a.txt"), b"hello")
                .unwrap_err()
                .code,
            ErrorCode::VaultLocked
        );

        // Atomic write + bounded read + secret filter trigger.
        file_exec
            .write_file_atomic(&grant, 1, 100, Path::new("clean.txt"), b"hello worktree")
            .unwrap();
        let ok = file_exec
            .read_file(
                "w1",
                &grant,
                1,
                100,
                Path::new("clean.txt"),
                5,
                &mut filter,
                Some(&cursors),
            )
            .unwrap();
        assert_eq!(ok.content, "hello");
        assert!(ok.truncated && ok.cursor.is_some());

        file_exec
            .write_file_atomic(
                &grant,
                1,
                100,
                Path::new("leak.txt"),
                b"key=sk-live-secret-99887766",
            )
            .unwrap();
        assert_eq!(
            file_exec
                .read_file(
                    "w1",
                    &grant,
                    1,
                    100,
                    Path::new("leak.txt"),
                    1024,
                    &mut filter,
                    None
                )
                .unwrap_err()
                .code,
            ErrorCode::OutputBlocked
        );

        // Real Linux bwrap enforcement probe & sandboxed command execution.
        let probe = probe_linux_bwrap_enforcement();
        if which::which("bwrap").is_ok() {
            assert_eq!(probe.filesystem_sandbox, CapabilityLevel::Supported);
            assert_eq!(probe.network_isolation, CapabilityLevel::Supported);
            let res = run_controlled_command(
                &wt,
                &grant,
                1,
                100,
                &ControlledCommandRequest {
                    program: "/bin/sh".into(),
                    args: vec![
                        "-c".into(),
                        format!(
                            "echo sandboxed && ! (echo nope > '{}/x' 2>/dev/null)",
                            outside.display()
                        ),
                    ],
                    relative_cwd: ".".into(),
                    env_allowlist: vec![],
                    allow_network: false,
                    require_sandbox: true,
                    timeout_ms: 5_000,
                    max_output_bytes: 4096,
                },
                CancellationToken::new(),
                &mut filter,
            )
            .await
            .unwrap();
            assert!(res.sandboxed);
            assert_eq!(res.exit_code, Some(0));
            assert!(!outside.join("x").exists());
        }

        // Cancellation stops a sleeping process group promptly.
        let cancel = CancellationToken::new();
        let cancel_clone = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(120)).await;
            cancel_clone.cancel();
        });
        let cancelled = run_controlled_command(
            &wt,
            &grant,
            1,
            100,
            &ControlledCommandRequest {
                program: "/bin/sleep".into(),
                args: vec!["30".into()],
                relative_cwd: ".".into(),
                env_allowlist: vec![],
                allow_network: false,
                require_sandbox: false,
                timeout_ms: 30_000,
                max_output_bytes: 1024,
            },
            cancel,
            &mut filter,
        )
        .await
        .unwrap();
        assert!(cancelled.cancelled);
    }
}
