//! Production Fleet actors get an allowlisted environment and a private mount namespace.
//! Provider flags remain useful defense in depth. They cannot replace OS enforcement.
use super::contract::OrchestrationError;
use super::provider_private::unavailable as denied;
use std::collections::HashSet;
use std::path::Path;
use tokio::process::Command;

pub(super) fn command(
    binary: &str,
    cwd: &Path,
    env: &[(String, String)],
) -> Result<Command, OrchestrationError> {
    let mut keys = HashSet::new();
    for (key, value) in env {
        if !keys.insert(key.as_str())
            || (matches!(
                key.as_str(),
                "TAOMNI_MANAGED_PROVIDER" | "TAOMNI_PROVIDER_RESUME" | "TAOMNI_WORKTREE_READ_ONLY"
            ) && value != "1")
        {
            return Err(denied());
        }
    }
    let managed = keys.contains("TAOMNI_MANAGED_PROVIDER");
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
        if matches!(
            key.as_str(),
            "TAOMNI_MANAGED_PROVIDER" | "TAOMNI_PROVIDER_INSTANCE" | "TAOMNI_PROVIDER_RESUME"
        ) {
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
    use super::provider_private::{private_directory, private_file, valid_dispatch_id};
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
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
    let provider = get("TAOMNI_PROVIDER_INSTANCE")?;
    let program = which::which(binary)
        .map_err(|_| denied())?
        .canonicalize()
        .map_err(|_| denied())?;
    let root = cwd.canonicalize().map_err(|_| denied())?;
    let lease_dir = lease.parent().ok_or_else(denied)?;
    let lease_root = lease_dir.parent().ok_or_else(denied)?;
    let system_paths = [
        "/usr",
        "/lib",
        "/lib64",
        "/bin",
        "/etc",
        "/proc",
        "/dev",
        "/sys",
        "/home/worker",
    ];
    let overlaps = |a: &Path, b: &Path| a.starts_with(b) || b.starts_with(a);
    if root != cwd
        || !profile.is_absolute()
        || profile.canonicalize().map_err(|_| denied())? != profile
        || system_paths.iter().any(|p| overlaps(&root, Path::new(p)))
        || root == Path::new("/tmp")
        || profile.starts_with(&root)
        || !program.is_file()
        || program.starts_with(profile)
        || program.starts_with(lease_root)
        || !valid_dispatch_id(id)
        || overlaps(&program, &root)
        || overlaps(&root, lease_root)
        || lease_root.file_name() != Some(".leases".as_ref())
        || lease_dir.file_name() != Some(id.as_ref())
        || lease.file_name() != Some(format!("{id}.lease").as_ref())
    {
        return Err(denied());
    }
    private_directory(lease_root)?;
    private_directory(lease_dir)?;
    private_file(lease)?;
    let discovery = profile.join("orchestration.discovery.json");
    private_file(&discovery)?;
    let record: super::ipc::DiscoveryRecord =
        serde_json::from_slice(&std::fs::read(&discovery).map_err(|_| denied())?)
            .map_err(|_| denied())?;
    let socket = PathBuf::from(record.endpoint);
    if record.protocol != super::contract::ORCHESTRATION_PROTOCOL_V1
        || record.transport != "uds"
        || record.generation.is_empty()
        || record.instance_id.is_empty()
        || !socket.starts_with("/tmp")
        || socket.canonicalize().map_err(|_| denied())? != socket
        || !socket.symlink_metadata().is_ok_and(|m| {
            m.file_type().is_socket()
                && m.uid() == unsafe { libc::geteuid() }
                && m.mode() & 0o077 == 0
        })
        || overlaps(&root, &socket)
        || ["provider-homes", "provider-bindings", "provider-login"]
            .iter()
            .any(|name| overlaps(&root, &profile.join(name)))
    {
        return Err(denied());
    }
    private_directory(socket.parent().ok_or_else(denied)?)?;
    let cli = get("TAOMNI_CLI_BIN").ok().map(PathBuf::from);
    if let Some(cli) = &cli {
        if !cli.is_absolute()
            || cli.canonicalize().map_err(|_| denied())? != *cli
            || !cli.is_file()
            || overlaps(cli, &root)
            || overlaps(cli, lease_root)
        {
            return Err(denied());
        }
    }
    let network = std::env::var("TAOMNI_ORCH_PROVIDER_NETWORK").as_deref() == Ok("allow");
    let read_only = get("TAOMNI_WORKTREE_READ_ONLY").is_ok();
    let home = super::provider_home::prepare(&super::provider_home::HomeContext {
        profile,
        dispatch: id,
        generation: &record.generation,
        provider,
        program: &program,
        worktree: &root,
        read_only,
        network,
        resume: get("TAOMNI_PROVIDER_RESUME").is_ok(),
    })?;
    // A missing/disabled bubblewrap must fail launch. Never retry the naked program.
    let mut cmd = Command::new("/usr/bin/bwrap");
    cmd.args([
        "--die-with-parent",
        "--unshare-all",
        "--unshare-user",
        "--unshare-pid",
        "--disable-userns",
        "--new-session",
        "--cap-drop",
        "ALL",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
    ]);
    if network {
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
    for path in [lease_dir, &discovery, &socket] {
        cmd.arg("--ro-bind").arg(path).arg(path);
    }
    if let Some(cli) = cli {
        if !cli.starts_with("/usr") {
            cmd.arg("--ro-bind").arg(&cli).arg(&cli);
        }
    }
    if !program.starts_with("/usr") {
        cmd.arg("--ro-bind").arg(&program).arg(&program);
    }
    cmd.arg("--bind")
        .arg(home)
        .arg("/home/worker")
        .args([
            "--setenv",
            "HOME",
            "/home/worker",
            "--setenv",
            "XDG_CONFIG_HOME",
            "/home/worker/.config",
            "--setenv",
            "XDG_CACHE_HOME",
            "/home/worker/.cache",
            "--setenv",
            "XDG_DATA_HOME",
            "/home/worker/.local/share",
        ])
        .arg(if read_only { "--ro-bind" } else { "--bind" })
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
    use super::supervisor_actors::write_private_lease_file;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let profile = temp.path().join("profile");
    let lease = write_private_lease_file(&profile, "d", "fixture").unwrap();
    let endpoint = temp.path().join("fleet.sock");
    let _listener = UnixListener::bind(&endpoint).unwrap();
    std::fs::set_permissions(&endpoint, std::fs::Permissions::from_mode(0o600)).unwrap();
    let record = super::ipc::DiscoveryRecord {
        generation: "g".into(),
        protocol: super::contract::ORCHESTRATION_PROTOCOL_V1.into(),
        transport: "uds".into(),
        endpoint: endpoint.display().to_string(),
        instance_id: "instance".into(),
    };
    let discovery = profile.join("orchestration.discovery.json");
    std::fs::write(&discovery, serde_json::to_vec(&record).unwrap()).unwrap();
    std::fs::set_permissions(&discovery, std::fs::Permissions::from_mode(0o600)).unwrap();
    let cwd = temp.path().join("task");
    std::fs::create_dir(&cwd).unwrap();
    let mut env = vec![
        ("TAOMNI_PROFILE_DIR".into(), profile.display().to_string()),
        ("TAOMNI_LEASE_FILE".into(), lease.display().to_string()),
        ("TAOMNI_DISPATCH_ID".into(), "d".into()),
        ("TAOMNI_MANAGED_PROVIDER".into(), "1".into()),
        ("TAOMNI_PROVIDER_INSTANCE".into(), "codex".into()),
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
        assert!(args.contains(&"--unshare-pid".as_ref()));
        assert!(args.contains(&"--disable-userns".as_ref()));
        super::provider_home::remove_terminal_home(&profile, "d").unwrap();
        if flag == "--bind" {
            env.push(("TAOMNI_WORKTREE_READ_ONLY".into(), "1".into()));
        }
    }
    assert!(command("/usr/bin/true", lease.parent().unwrap(), &env).is_err());
    env.push(("TAOMNI_DISPATCH_ID".into(), "other".into()));
    assert!(command("/usr/bin/true", &cwd, &env).is_err());
}
