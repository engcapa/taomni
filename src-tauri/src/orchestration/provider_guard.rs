//! Production Fleet actors get an allowlisted environment and a private mount namespace.
//! Provider flags remain useful defense in depth. They cannot replace OS enforcement.
use super::contract::{ErrorCode, OrchestrationError};
use std::path::Path;
use tokio::process::Command;

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.providerIsolationUnavailable",
    )
}

pub(super) fn command(
    binary: &str,
    cwd: &Path,
    env: &[(String, String)],
) -> Result<Command, OrchestrationError> {
    let managed = env.iter().any(|(k, _)| k == "TAOMNI_MANAGED_PROVIDER");
    let mut cmd = if managed {
        sandbox(binary, cwd, env)?
    } else {
        Command::new(binary)
    };
    cmd.env_clear();
    #[cfg(unix)]
    cmd.env("PATH", "/usr/bin:/bin").env("LANG", "C.UTF-8");
    #[cfg(windows)]
    for key in ["SystemRoot", "WINDIR", "TEMP", "TMP", "PATH"] {
        if let Some(v) = std::env::var_os(key) {
            cmd.env(key, v);
        }
    }
    for (key, value) in env {
        if key == "TAOMNI_MANAGED_PROVIDER" {
            continue;
        }
        if !matches!(
            key.as_str(),
            "TAOMNI_RUN_ID"
                | "TAOMNI_TASK_ID"
                | "TAOMNI_DISPATCH_ID"
                | "TAOMNI_AGENT_ID"
                | "TAOMNI_LEASE_FILE"
                | "TAOMNI_CLI_BIN"
                | "TAOMNI_PROFILE_DIR"
                | "TAOMNI_WORKTREE_READ_ONLY"
        ) && !(cfg!(test)
            && (key.starts_with("FAKE_") || key.starts_with("TEST_") || key == "TAOMNI_QA_CLI"))
        {
            return Err(denied());
        }
        cmd.env(key, value);
    }
    cmd.kill_on_drop(true);
    Ok(cmd)
}

#[cfg(not(target_os = "linux"))]
fn sandbox(_: &str, _: &Path, _: &[(String, String)]) -> Result<Command, OrchestrationError> {
    Err(denied())
}

#[cfg(target_os = "linux")]
fn sandbox(
    binary: &str,
    cwd: &Path,
    env: &[(String, String)],
) -> Result<Command, OrchestrationError> {
    use std::os::unix::fs::{DirBuilderExt, FileTypeExt};
    use std::path::PathBuf;
    let get = |k: &str| {
        env.iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.as_str())
            .ok_or_else(denied)
    };
    let profile = Path::new(get("TAOMNI_PROFILE_DIR")?);
    let lease = Path::new(get("TAOMNI_LEASE_FILE")?);
    let id = get("TAOMNI_DISPATCH_ID")?;
    let program = which::which(binary)
        .map_err(|_| denied())?
        .canonicalize()
        .map_err(|_| denied())?;
    let root = cwd.canonicalize().map_err(|_| denied())?;
    if root != cwd
        || !profile.is_absolute()
        || root.starts_with("/usr")
        || profile.starts_with(&root)
        || !program.is_file()
        || program.starts_with(&root)
        || id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        || !lease.is_file()
        || lease.parent().and_then(Path::file_name) != Some(id.as_ref())
    {
        return Err(denied());
    }
    let home = profile.join("provider-homes").join(id);
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&home)
        .map_err(|_| denied())?;
    if home.canonicalize().map_err(|_| denied())? != home {
        return Err(denied());
    }
    let discovery = profile.join("orchestration.discovery.json");
    let record: super::ipc::DiscoveryRecord =
        serde_json::from_slice(&std::fs::read(&discovery).map_err(|_| denied())?)
            .map_err(|_| denied())?;
    let socket = PathBuf::from(record.endpoint);
    if !socket.starts_with("/tmp")
        || !socket
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_socket())
    {
        return Err(denied());
    }
    // A missing/disabled bubblewrap must fail launch. Never retry the naked program.
    let mut cmd = Command::new("/usr/bin/bwrap");
    cmd.args([
        "--die-with-parent",
        "--unshare-all",
        "--cap-drop",
        "ALL",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
    ]);
    if std::env::var("TAOMNI_ORCH_PROVIDER_NETWORK").as_deref() == Ok("allow") {
        cmd.arg("--share-net");
    }
    for src in [
        "/usr",
        "/lib",
        "/lib64",
        "/bin",
        "/etc/ssl",
        "/etc/resolv.conf",
        "/etc/hosts",
        "/etc/ld.so.cache",
    ] {
        if Path::new(src).exists() {
            cmd.args(["--ro-bind", src, src]);
        }
    }
    for path in [lease.parent().ok_or_else(denied)?, &discovery, &socket] {
        cmd.arg("--ro-bind").arg(path).arg(path);
    }
    if let Ok(cli) = get("TAOMNI_CLI_BIN") {
        if !Path::new(cli).starts_with("/usr") {
            cmd.args(["--ro-bind", cli, cli]);
        }
    }
    if !program.starts_with("/usr") {
        cmd.arg("--ro-bind").arg(&program).arg(&program);
    }
    cmd.arg("--bind")
        .arg(home)
        .arg("/home/worker")
        .args(["--setenv", "HOME", "/home/worker"])
        .arg(if get("TAOMNI_WORKTREE_READ_ONLY").is_ok() {
            "--ro-bind"
        } else {
            "--bind"
        })
        .arg(&root)
        .arg(&root)
        .arg("--chdir")
        .arg(&root)
        .arg("--")
        .arg(program);
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provider_rejects_unapproved_environment_and_missing_host_context() {
        let cwd = Path::new(".");
        for key in [
            "LD_PRELOAD",
            "GITHUB_TOKEN",
            "HOME",
            "TAOMNI_MANAGED_PROVIDER",
        ] {
            assert!(command("claude", cwd, &[(key.into(), "x".into())]).is_err());
        }
        let cmd = command("claude", cwd, &[("TAOMNI_TASK_ID".into(), "task".into())]).unwrap();
        assert!(cmd.as_std().get_envs().any(|(k, _)| k == "TAOMNI_TASK_ID"));
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn managed_launch_plan_mounts_only_one_dispatch_and_honors_read_only() {
    use std::os::unix::net::UnixListener;
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let profile = temp.path().join("profile");
    let lease = profile.join("leases/d/d.lease");
    std::fs::create_dir_all(lease.parent().unwrap()).unwrap();
    std::fs::write(&lease, "fixture").unwrap();
    let endpoint = temp.path().join("fleet.sock");
    let _listener = UnixListener::bind(&endpoint).unwrap();
    let record = super::ipc::DiscoveryRecord {
        generation: "g".into(),
        protocol: super::contract::ORCHESTRATION_PROTOCOL_V1.into(),
        transport: "uds".into(),
        endpoint: endpoint.display().to_string(),
        instance_id: "instance".into(),
    };
    std::fs::write(
        profile.join("orchestration.discovery.json"),
        serde_json::to_vec(&record).unwrap(),
    )
    .unwrap();
    let cwd = temp.path().join("task");
    std::fs::create_dir(&cwd).unwrap();
    let mut env = vec![
        ("TAOMNI_PROFILE_DIR".into(), profile.display().to_string()),
        ("TAOMNI_LEASE_FILE".into(), lease.display().to_string()),
        ("TAOMNI_DISPATCH_ID".into(), "d".into()),
        ("TAOMNI_MANAGED_PROVIDER".into(), "1".into()),
    ];
    for flag in ["--bind", "--ro-bind"] {
        let cmd = command("/usr/bin/true", &cwd, &env).unwrap();
        let args = cmd.as_std().get_args().collect::<Vec<_>>();
        assert_eq!(cmd.as_std().get_program(), "/usr/bin/bwrap");
        assert!(!args.contains(&profile.as_os_str()));
        assert!(
            args.windows(3)
                .any(|v| v[0] == flag && v[1] == cwd.as_os_str() && v[2] == cwd.as_os_str())
        );
        env.push(("TAOMNI_WORKTREE_READ_ONLY".into(), "1".into()));
    }
}
