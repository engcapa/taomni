//! Production Fleet actors get an allowlisted environment and a private mount namespace.
//! Provider flags remain useful defense in depth. They cannot replace OS enforcement.
use super::contract::OrchestrationError;
use super::provider_private::unavailable as denied;
use std::collections::HashSet;
use std::path::Path;
use tokio::process::Command;

// Only the invocation that created a new HOME owns its rollback. A failed
// resume must never delete another attempt's existing context.
pub(super) struct PreparedCommand {
    command: Command,
    rollback: Rollback,
    #[cfg(target_os = "linux")]
    pub(super) broker: Option<super::model_gateway::Guard>,
    #[cfg(target_os = "linux")]
    pub(super) acp_sources: Option<super::acp_peer::Sources>,
    #[cfg(target_os = "linux")]
    acp_permit: Option<super::acp_peer::Permit>,
}

impl std::ops::Deref for PreparedCommand {
    type Target = Command;
    fn deref(&self) -> &Command {
        &self.command
    }
}
impl std::ops::DerefMut for PreparedCommand {
    fn deref_mut(&mut self) -> &mut Command {
        &mut self.command
    }
}
impl PreparedCommand {
    #[cfg(target_os = "linux")]
    pub(super) fn isolated_process(command: Command) -> Self {
        Self {
            command,
            rollback: Rollback(None),
            broker: None,
            acp_sources: None,
            acp_permit: None,
        }
    }
    #[cfg(target_os = "macos")]
    pub(super) fn text_helper(
        plan: &taomni_agent_isolation::macos::text::Plan,
    ) -> std::io::Result<Self> {
        let mut command = Command::from(plan.command()?);
        command.kill_on_drop(true);
        Ok(Self {
            command,
            rollback: Rollback(None),
        })
    }
    pub(super) fn into_command(mut self) -> Result<Command, OrchestrationError> {
        // A managed ACP launch must transfer the original sealed source
        // identities to its owned ActorProcess for every later turn.
        #[cfg(target_os = "linux")]
        if self.acp_sources.is_some() || self.acp_permit.is_some() {
            return Err(denied());
        }
        self.rollback.0 = None;
        Ok(self.command)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn acp_matches(&self, pin: Option<&super::acp_peer::Pin>) -> bool {
        match (&self.acp_sources, pin) {
            (None, None) => true,
            (Some(sources), Some(pin)) => sources.matches(pin),
            _ => false,
        }
    }

    #[cfg(target_os = "linux")]
    fn check_acp_sources(&self) -> std::io::Result<()> {
        if self.acp_sources.is_some() != self.acp_permit.is_some()
            || self.acp_sources.as_ref().is_some_and(|s| !s.current())
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "approved ACP launch source changed",
            ));
        }
        Ok(())
    }

    pub(super) fn spawn(&mut self) -> std::io::Result<tokio::process::Child> {
        #[cfg(target_os = "linux")]
        let child = {
            self.check_acp_sources()?;
            match &self.acp_permit {
                Some(permit) => permit.spawn(&mut self.command)?,
                None => self.command.spawn()?,
            }
        };
        #[cfg(not(target_os = "linux"))]
        let child = self.command.spawn()?;
        // Ownership moves to the supervisor. After spawn an OS exit proof is mandatory.
        self.rollback.0 = None;
        Ok(child)
    }
}
struct Rollback(Option<FreshHome>);
impl Drop for Rollback {
    fn drop(&mut self) {
        if let Some(home) = self.0.take() {
            home.cleanup();
        }
    }
}

pub(super) struct FreshHome {
    profile: std::path::PathBuf,
    dispatch: String,
}
impl FreshHome {
    pub(super) fn from_env(env: &[(String, String)]) -> Option<Self> {
        let get = |k: &str| {
            env.iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.as_str())
        };
        if get("TAOMNI_MANAGED_PROVIDER") != Some("1") || get("TAOMNI_PROVIDER_RESUME").is_some() {
            return None;
        }
        Some(Self {
            profile: get("TAOMNI_PROFILE_DIR")?.into(),
            dispatch: get("TAOMNI_DISPATCH_ID")?.into(),
        })
    }

    fn cleanup(&self) {
        #[cfg(target_os = "linux")]
        if let Err(error) =
            super::provider_home::remove_terminal_home(&self.profile, &self.dispatch)
        {
            tracing::warn!(key = %error.message_key, "Failed to roll back provider HOME");
        }
    }

    pub(super) fn after_failed_start(
        home: Option<&Self>,
        proof: super::actor_io::ProcessExitProof,
    ) {
        if proof.confirmed_exited
            && let Some(home) = home
        {
            home.cleanup();
        }
    }
}

pub(super) fn command(
    binary: &str,
    cwd: &Path,
    env: &[(String, String)],
) -> Result<PreparedCommand, OrchestrationError> {
    prepare_command(binary, cwd, env, None)
}

struct ResidentProof<'a> {
    generation: &'a str,
    instance: &'a str,
    rotated_token: Option<&'a str>,
}

/// Reuse the precise lazy-resume admission path, with no process spawn and no
/// fresh HOME creation. A resident actor must satisfy the same authority as
/// a hibernated one before another turn can enter its existing context.
pub(super) fn verify_resident_binding(
    binary: &str,
    cwd: &Path,
    env: &[(String, String)],
    generation: &str,
    instance: &str,
    rotated_token: Option<&str>,
) -> Result<(), OrchestrationError> {
    let proof = ResidentProof {
        generation,
        instance,
        rotated_token,
    };
    // prepare_command enforces both managed and resume flags, so dropping
    // the prepared plan cannot remove or mutate the existing provider HOME.
    prepare_command(binary, cwd, env, Some(&proof)).map(|_| ())
}

fn prepare_command(
    binary: &str,
    cwd: &Path,
    env: &[(String, String)],
    resident: Option<&ResidentProof<'_>>,
) -> Result<PreparedCommand, OrchestrationError> {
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
    if resident.is_some() && (!managed || !keys.contains("TAOMNI_PROVIDER_RESUME")) {
        return Err(denied());
    }
    let mut cmd = if managed {
        sandbox(binary, cwd, env, resident)?
    } else {
        PreparedCommand {
            command: Command::new(binary),
            rollback: Rollback(None),
            #[cfg(target_os = "linux")]
            broker: None,
            #[cfg(target_os = "linux")]
            acp_sources: None,
            #[cfg(target_os = "linux")]
            acp_permit: None,
        }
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
fn sandbox(
    _: &str,
    _: &Path,
    _: &[(String, String)],
    _: Option<&ResidentProof<'_>>,
) -> Result<PreparedCommand, OrchestrationError> {
    Err(denied())
}

#[cfg(target_os = "linux")]
fn sandbox(
    binary: &str,
    cwd: &Path,
    env: &[(String, String)],
    resident: Option<&ResidentProof<'_>>,
) -> Result<PreparedCommand, OrchestrationError> {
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
    let overlaps = |a: &Path, b: &Path| a.starts_with(b) || b.starts_with(a);
    if root != cwd
        || !profile.is_absolute()
        || profile.canonicalize().map_err(|_| denied())? != profile
        || !super::linux_sandbox::is_safe_worktree(&root)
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
    if let Some(token) = resident.and_then(|proof| proof.rotated_token) {
        use std::io::Read;
        use std::os::unix::fs::OpenOptionsExt;
        let expected = zeroize::Zeroizing::new(format!("{token}\n"));
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(lease)
            .map_err(|_| denied())?;
        let mut actual = zeroize::Zeroizing::new(Vec::new());
        file.take(expected.len() as u64 + 1)
            .read_to_end(&mut actual)
            .map_err(|_| denied())?;
        if actual.as_slice() != expected.as_bytes() {
            return Err(denied());
        }
    }
    let discovery = profile.join("orchestration.discovery.json");
    private_file(&discovery)?;
    let record: super::ipc::DiscoveryRecord =
        serde_json::from_slice(&std::fs::read(&discovery).map_err(|_| denied())?)
            .map_err(|_| denied())?;
    let socket = PathBuf::from(record.endpoint);
    if record.cli_pairing != super::ipc::cli_pairing()
        || record.protocol != super::contract::ORCHESTRATION_PROTOCOL_V1
        || resident.is_some_and(|proof| {
            record.generation != proof.generation || record.instance_id != proof.instance
        })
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
        || [
            "provider-homes",
            "provider-bindings",
            "provider-login",
            "provider-history",
        ]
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
    // Sharing the host network would also expose local listeners and arbitrary
    // destinations. The model broker is a single private socket. It never
    // requires a shared network namespace or an ambient route.
    if std::env::var("TAOMNI_ORCH_PROVIDER_NETWORK").as_deref() == Ok("allow") {
        return Err(denied());
    }
    let network = false;
    let read_only = get("TAOMNI_WORKTREE_READ_ONLY").is_ok();
    let acp = super::acp_peer::Mount::resolve(
        get("TAOMNI_AGENT_ID").ok(),
        provider,
        &program,
        cli.as_deref(),
        &root,
        profile,
        resident.is_some(),
    )?;
    let broker = super::model_gateway::plan(
        profile,
        id,
        provider,
        &program,
        cli.as_deref(),
        &root,
        read_only,
    )?;
    if acp.is_some() && broker.is_some() {
        return Err(denied());
    }
    if let Some(expected) = super::provider_label::owner_agent(provider)
        && (broker.is_none()
            || acp.is_some()
            || resident.is_some()
            || get("TAOMNI_AGENT_ID")? != expected
            || cli.as_ref() != Some(&program))
    {
        return Err(denied());
    }
    let guard = if resident.is_none() {
        broker
            .as_ref()
            .map(|plan| plan.start(id, get("TAOMNI_RUN_ID")?, get("TAOMNI_TASK_ID")?, lease))
            .transpose()?
    } else {
        None
    };
    let home = super::provider_home::prepare_bound(
        &super::provider_home::HomeContext {
            profile,
            dispatch: id,
            generation: &record.generation,
            provider,
            program: &program,
            worktree: &root,
            read_only,
            network,
            resume: get("TAOMNI_PROVIDER_RESUME").is_ok(),
        },
        acp.as_ref().map(|mount| mount.pin().binding()),
    )?;
    let rollback = Rollback(FreshHome::from_env(env));
    // A missing/disabled bubblewrap must fail launch. Never retry the naked program.
    let mut cmd = Command::new(super::linux_sandbox::BWRAP);
    cmd.args(super::linux_sandbox::base_args());
    for path in [lease_dir, &discovery, &socket] {
        cmd.arg("--ro-bind").arg(path).arg(path);
    }
    if let Some(cli) = &cli {
        if acp.is_none() && !cli.starts_with("/usr") {
            cmd.arg("--ro-bind").arg(&cli).arg(&cli);
        }
    }
    if broker.is_none() && acp.is_none() && !program.starts_with("/usr") {
        cmd.arg("--ro-bind").arg(&program).arg(&program);
    }
    cmd.arg("--bind").arg(&home).arg("/home/worker").args([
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
    ]);
    if broker.is_none() && super::billing_admission::attested_launch(id) {
        let (dir, name) = super::provider_home::credential_target(provider).ok_or_else(denied)?;
        cmd.arg("--ro-bind")
            .arg(home.join(dir).join(name))
            .arg(Path::new("/home/worker").join(dir).join(name));
    }
    cmd.arg(if read_only { "--ro-bind" } else { "--bind" })
        .arg(&root)
        .arg(&root)
        .arg("--chdir")
        .arg(&root);
    let mut acp_sources = None;
    let mut acp_permit = None;
    if let Some(plan) = broker {
        if let Some(guard) = &guard {
            plan.attach(&mut cmd, guard);
        }
    } else if let Some(mount) = acp {
        if resident.is_none() {
            acp_permit = Some(super::acp_peer::Permit::install(&mut cmd));
            acp_sources = Some(mount.attach(&mut cmd)?);
        }
    } else {
        cmd.arg("--").arg(program);
    }
    Ok(PreparedCommand {
        command: cmd,
        rollback,
        broker: guard,
        acp_sources,
        acp_permit,
    })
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
pub(super) struct ManagedLaunchFixture {
    _listener: std::os::unix::net::UnixListener,
    _temp: tempfile::TempDir,
    pub(super) profile: std::path::PathBuf,
    pub(super) lease: std::path::PathBuf,
    pub(super) cwd: std::path::PathBuf,
    pub(super) env: Vec<(String, String)>,
}

#[cfg(all(test, target_os = "linux"))]
impl ManagedLaunchFixture {
    pub(super) fn new() -> Self {
        use super::supervisor_actors::write_private_lease_file;
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::net::UnixListener;
        // tempfile's default directory mode depends on umask; use the same
        // explicitly private endpoint requirements as the production listener.
        let temp = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .unwrap();
        let root = temp.path().canonicalize().unwrap();
        let profile = root.join("profile");
        let lease = write_private_lease_file(&profile, "d", "fixture").unwrap();
        let endpoint = root.join("fleet.sock");
        let listener = UnixListener::bind(&endpoint).unwrap();
        std::fs::set_permissions(&endpoint, std::fs::Permissions::from_mode(0o600)).unwrap();
        let record = super::ipc::DiscoveryRecord {
            cli_pairing: crate::orchestration::ipc::cli_pairing(),
            generation: "g".into(),
            protocol: super::contract::ORCHESTRATION_PROTOCOL_V1.into(),
            transport: "uds".into(),
            endpoint: endpoint.display().to_string(),
            instance_id: "instance".into(),
        };
        let discovery = profile.join("orchestration.discovery.json");
        std::fs::write(&discovery, serde_json::to_vec(&record).unwrap()).unwrap();
        std::fs::set_permissions(&discovery, std::fs::Permissions::from_mode(0o600)).unwrap();
        let cwd = root.join("task");
        std::fs::create_dir(&cwd).unwrap();
        let env = vec![
            ("TAOMNI_PROFILE_DIR".into(), profile.display().to_string()),
            ("TAOMNI_LEASE_FILE".into(), lease.display().to_string()),
            ("TAOMNI_DISPATCH_ID".into(), "d".into()),
            ("TAOMNI_MANAGED_PROVIDER".into(), "1".into()),
            ("TAOMNI_PROVIDER_INSTANCE".into(), "codex".into()),
        ];
        Self {
            _listener: listener,
            _temp: temp,
            profile,
            lease,
            cwd,
            env,
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn managed_launch_plan_mounts_only_one_dispatch_and_honors_read_only() {
    let fixture = ManagedLaunchFixture::new();
    let profile = &fixture.profile;
    let lease = &fixture.lease;
    let cwd = &fixture.cwd;
    let mut env = fixture.env.clone();
    for flag in ["--bind", "--ro-bind"] {
        let cmd = command("/usr/bin/true", cwd, &env).unwrap();
        let args = cmd.as_std().get_args().collect::<Vec<_>>();
        assert_eq!(cmd.as_std().get_program(), "/usr/bin/bwrap");
        assert!(!args.contains(&profile.as_os_str()));
        assert!(
            args.windows(3)
                .any(|v| v[0] == flag && v[1] == cwd.as_os_str() && v[2] == cwd.as_os_str())
        );
        assert!(args.contains(&"--unshare-pid".as_ref()));
        assert!(args.contains(&"--disable-userns".as_ref()));
        super::provider_home::remove_terminal_home(profile, "d").unwrap();
        if flag == "--bind" {
            env.push(("TAOMNI_WORKTREE_READ_ONLY".into(), "1".into()));
        }
    }
    assert!(command("/usr/bin/true", lease.parent().unwrap(), &env).is_err());
    env.push(("TAOMNI_DISPATCH_ID".into(), "other".into()));
    assert!(command("/usr/bin/true", cwd, &env).is_err());
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn resident_followup_revalidates_identity_without_recreating_home() {
    use super::provider_private::{ensure_private_directory, write_private_file};
    use std::os::unix::fs::PermissionsExt;
    let fixture = ManagedLaunchFixture::new();
    let login = fixture.profile.join("provider-login");
    ensure_private_directory(&login).unwrap();
    let seed = login.join("codex");
    ensure_private_directory(&seed).unwrap();
    let credential = seed.join("credential.json");
    write_private_file(&credential, b"fixture-first").unwrap();
    let binary = fixture.profile.parent().unwrap().join("fixture-provider");
    let binary_text = binary.to_str().unwrap();
    std::fs::write(&binary, b"fixture executable").unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();

    // Keep the original prepared context owned; the resident gate must not
    // start this file, rotate its credential or create missing contexts.
    let initial = command(binary_text, &fixture.cwd, &fixture.env).unwrap();
    let home = fixture.profile.join("provider-homes/d");
    let mut resume = fixture.env.clone();
    resume.push(("TAOMNI_PROVIDER_RESUME".into(), "1".into()));
    let verify = |generation, instance, token| {
        verify_resident_binding(
            binary_text,
            &fixture.cwd,
            &resume,
            generation,
            instance,
            token,
        )
    };
    assert!(verify("g", "instance", Some("fixture")).is_ok());
    assert!(verify("other", "instance", Some("fixture")).is_err());
    assert!(verify("g", "different-instance", Some("fixture")).is_err());
    assert!(verify("g", "instance", Some("different-token")).is_err());
    assert!(
        verify_resident_binding(
            binary_text,
            &fixture.cwd,
            &fixture.env,
            "g",
            "instance",
            None
        )
        .is_err()
    );

    let old_binary = binary.with_extension("previous");
    std::fs::rename(&binary, &old_binary).unwrap();
    std::fs::write(&binary, b"new executable").unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(verify("g", "instance", None).is_err());
    std::fs::rename(&old_binary, &binary).unwrap();
    assert!(verify("g", "instance", None).is_ok());

    let old_worktree = fixture.cwd.with_extension("previous");
    std::fs::rename(&fixture.cwd, &old_worktree).unwrap();
    std::fs::create_dir(&fixture.cwd).unwrap();
    assert!(verify("g", "instance", None).is_err());
    std::fs::remove_dir(&fixture.cwd).unwrap();
    std::fs::rename(&old_worktree, &fixture.cwd).unwrap();
    assert!(verify("g", "instance", None).is_ok());

    write_private_file(&credential, b"fixture-rotated").unwrap();
    assert!(verify("g", "instance", None).is_err());
    std::fs::remove_file(&credential).unwrap();
    assert!(verify("g", "instance", None).is_err());
    assert_eq!(
        std::fs::read(home.join(".codex/auth.json")).unwrap(),
        b"fixture-first"
    );
    assert!(fixture.profile.join("provider-bindings/d.json").exists());
    drop(initial);
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn failed_setup_removes_only_the_fresh_credential_copy() {
    use super::provider_private::{ensure_private_directory, write_private_file};
    let fixture = ManagedLaunchFixture::new();
    let login = fixture.profile.join("provider-login");
    ensure_private_directory(&login).unwrap();
    let seed = login.join("codex");
    ensure_private_directory(&seed).unwrap();
    write_private_file(&seed.join("credential.json"), b"synthetic").unwrap();
    let home = fixture.profile.join("provider-homes/d");
    let fail = |env: &[(String, String)]| {
        assert!(
            super::actor_io::prepare_windowless_command(
                "/usr/bin/true",
                &[],
                &fixture.cwd,
                Some("invalid"),
                env
            )
            .is_err()
        );
    };
    fail(&fixture.env);
    assert!(!home.exists());
    assert!(!fixture.profile.join("provider-bindings/d.json").exists());
    assert!(seed.join("credential.json").exists());
    let prepared = command("/usr/bin/true", &fixture.cwd, &fixture.env).unwrap();
    let mut resume = fixture.env.clone();
    resume.push(("TAOMNI_PROVIDER_RESUME".into(), "1".into()));
    fail(&resume);
    assert!(home.join(".codex/auth.json").exists());
    drop(prepared);
    assert!(!home.exists());
}

#[cfg(all(test, target_os = "linux"))]
#[path = "provider_acp_image_tests.rs"]
mod acp_image_tests;
