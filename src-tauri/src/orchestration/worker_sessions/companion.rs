//! One-shot Linux helper shared by the offline CPU model and HTML reader.
//! Each mode has a fixed argv and a private mount namespace. The text
//! browser never receives the model, network, user's home or workspace.
use super::{Failure, Resource, Result as Checked, Review, denied};
use crate::orchestration::{
    cli_install::resolve_managed_cli_binary,
    controlled_exec::check_linux_isolation,
    linux_sandbox::{self, BWRAP},
    model_gateway::fingerprint,
    policy::CapabilityLevel,
    worker_sessions::workspace::child_status,
};
use std::{os::unix::fs::MetadataExt, path::PathBuf};
#[cfg(test)]
thread_local! {
    pub(super) static TEST_CLI:std::cell::RefCell<Option<PathBuf>>=const{std::cell::RefCell::new(None)};
}
use Failure::*;
use std::{
    io,
    os::{fd::AsRawFd, unix::net::UnixStream},
    path::Path,
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
    time::timeout,
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, Failure>;

#[derive(Clone, PartialEq, Eq)]
struct Program {
    path: PathBuf,
    stamp: (u64, u64, i64, i64, u64),
}

impl Program {
    fn capture(path: &Path, system: bool) -> Checked<Self> {
        let meta = path.symlink_metadata().map_err(|_| denied())?;
        if !path.is_absolute()
            || path.canonicalize().map_err(|_| denied())? != path
            || !meta.is_file()
            || meta.mode() & 0o6022 != 0
            || meta.mode() & 0o111 == 0
            || meta.len() == 0
            || meta.len() > 256 * 1024 * 1024
            || meta.nlink() != 1
            || (meta.uid() != 0 && (system || meta.uid() != unsafe { libc::geteuid() }))
        {
            return Err(denied());
        }
        let parent = path
            .parent()
            .ok_or_else(denied)?
            .symlink_metadata()
            .map_err(|_| denied())?;
        if !parent.is_dir()
            || parent.mode() & 0o022 != 0
            || (parent.uid() != 0 && (system || parent.uid() != unsafe { libc::geteuid() }))
        {
            return Err(denied());
        }
        Ok(Self {
            path: path.into(),
            stamp: (
                meta.dev(),
                meta.ino(),
                meta.ctime(),
                meta.ctime_nsec(),
                meta.len(),
            ),
        })
    }
    fn companion() -> Checked<Self> {
        #[cfg(test)]
        if let Some(path) = TEST_CLI.with(|p| p.borrow().clone()) {
            return Self::capture(&path, false);
        }
        let exe = std::env::current_exe().map_err(|_| denied())?;
        let cli = resolve_managed_cli_binary(&exe)?;
        Self::capture(&cli.path, false)
    }
}

pub(super) fn configured() -> bool {
    cfg!(target_pointer_width = "64")
        && Program::capture(Path::new(BWRAP), true).is_ok()
        && Program::companion().is_ok()
}

pub(super) struct Companion {
    cli: Program,
    pub(super) cli_sha: String,
    sandbox: Program,
}

impl Companion {
    pub(super) fn capture() -> Checked<Self> {
        let cli = Program::companion()?;
        let cli_sha = fingerprint(&cli.path)?;
        let sandbox = Program::capture(Path::new(BWRAP), true)?;
        let captured = Self {
            cli,
            cli_sha,
            sandbox,
        };
        captured.check()?;
        Ok(captured)
    }
    pub(super) fn check(&self) -> Checked<()> {
        if Program::capture(Path::new(BWRAP), true)? != self.sandbox
            || Program::capture(&self.cli.path, false)? != self.cli
        {
            return Err(denied());
        }
        Ok(())
    }
}

fn input(review: &Review) -> Result<&Companion> {
    match &review.resource {
        Resource::Chat(data) => Ok(&data.companion),
        Resource::Web(data) => Ok(&data.companion),
        _ => Err(Revoked),
    }
}

pub(super) fn command(
    launcher: &Path,
    cli: &Path,
    weights: Option<&Path>,
    status_fd: i32,
) -> Command {
    let mut cmd = Command::new(launcher);
    cmd.env_clear()
        .current_dir("/")
        .process_group(0)
        .kill_on_drop(true)
        .args(linux_sandbox::inference_args());
    let (cwd, home, program, mode) = if let Some(path) = weights {
        cmd.args(["--dir", "/inference", "--ro-bind"])
            .arg(cli)
            .args(["/inference/decoder", "--ro-bind"])
            .arg(path)
            .arg("/inference/weights.gguf");
        (
            "/inference",
            "/tmp",
            "/inference/decoder",
            "--taomni-local-chat-v1",
        )
    } else {
        cmd.args(["--dir", "/tmp/browser", "--ro-bind"])
            .arg(cli)
            .arg("/reader");
        (
            "/tmp/browser",
            "/tmp/browser",
            "/reader",
            "--taomni-browser-text-v1",
        )
    };
    let (memory, files, cpu, threads) = if weights.is_some() {
        (
            7u64 * 1024 * 1024 * 1024,
            3u64 * 1024 * 1024 * 1024,
            120,
            128,
        )
    } else {
        (512 * 1024 * 1024, 0, 4, 16)
    };
    cmd.args([
        "--remount-ro",
        "/",
        "--remount-ro",
        "/dev",
        "--chdir",
        cwd,
        "--clearenv",
        "--setenv",
        "HOME",
        home,
        "--setenv",
        "LANG",
        "C",
        "--json-status-fd",
    ])
    .arg(status_fd.to_string())
    .args(["--", program, mode])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    // SAFETY: only setrlimit and fcntl operate on precomputed integers
    // during the interval between fork and exec.
    unsafe {
        cmd.pre_exec(move || {
            if libc::fcntl(status_fd, libc::F_SETFD, 0) < 0 {
                return Err(io::Error::last_os_error());
            }
            for (key, limit) in [
                (libc::RLIMIT_CORE, 0),
                (libc::RLIMIT_AS, memory),
                (libc::RLIMIT_FSIZE, files),
                (libc::RLIMIT_CPU, cpu),
                (libc::RLIMIT_NPROC, threads),
            ] {
                let value = libc::rlimit {
                    rlim_cur: limit,
                    rlim_max: limit,
                };
                if libc::setrlimit(key, &value) != 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    cmd
}

pub(super) async fn prepare(review: Arc<Review>, stop: CancellationToken) -> Result<()> {
    tokio::task::spawn_blocking(move || {
        let live = || !stop.is_cancelled() && review.check().is_ok();
        if !live() {
            return Err(Revoked);
        }
        let capabilities = check_linux_isolation(&live);
        if capabilities.filesystem_sandbox != CapabilityLevel::Supported
            || capabilities.network_isolation != CapabilityLevel::Supported
        {
            return Err(Failed);
        }
        let input = input(&review)?;
        if fingerprint(&input.cli.path).map_err(|_| Revoked)? != input.cli_sha || !live() {
            return Err(Revoked);
        }
        Ok(())
    })
    .await
    .map_err(|_| Failed)?
}

pub(super) fn started(line: &[u8]) -> bool {
    if line.len() > 4096 || !line.ends_with(b"\n") {
        return false;
    }
    let Ok(status) = serde_json::from_slice::<serde_json::Value>(line) else {
        return false;
    };
    status["child-pid"]
        .as_i64()
        .is_some_and(|n| (2..=i32::MAX as i64).contains(&n))
        && status.get("exit-code").is_none()
}

pub(super) async fn exchange(
    review: &Review,
    stop: CancellationToken,
    request: Zeroizing<Vec<u8>>,
) -> Result<Zeroizing<Vec<u8>>> {
    let input = input(review)?;
    let weights = match &review.resource {
        Resource::Chat(data) => Some(data.image.pathname()),
        Resource::Web(_) => None,
        _ => return Err(Revoked),
    };
    let (read, writer) = UnixStream::pair().map_err(|_| Failed)?;
    read.set_nonblocking(true).map_err(|_| Failed)?;
    let read = tokio::net::UnixStream::from_std(read).map_err(|_| Failed)?;
    if writer.as_raw_fd() <= 2 {
        return Err(Failed);
    }
    let mut cmd = command(
        &input.sandbox.path,
        &input.cli.path,
        weights.as_deref(),
        writer.as_raw_fd(),
    );
    let owner = review.owner.upgrade().ok_or(Revoked)?;
    let mut child = {
        review.resource.check().map_err(|_| Revoked)?;
        let store = owner.store_guard().map_err(|_| Revoked)?;
        review.verify(&owner, &store).map_err(|_| Revoked)?;
        let _gate = owner
            .authority_guard(review.access.scope.command(), review.access.vault)
            .map_err(|_| Revoked)?;
        if stop.is_cancelled() {
            return Err(Revoked);
        }
        cmd.spawn().map_err(|_| Failed)?
    };
    drop(writer);
    drop(cmd);
    drop(owner);
    let mut status = BufReader::new(read.take(4097));
    let mut report = Vec::new();
    let exchange = async {
        status
            .read_until(b'\n', &mut report)
            .await
            .map_err(|_| Unconfirmed)?;
        if !started(&report) {
            return Err(Unconfirmed);
        }
        review.check().map_err(|_| Revoked)?;
        if stop.is_cancelled() {
            return Err(Revoked);
        }

        let mut stdin = child.stdin.take().ok_or(Unconfirmed)?;
        stdin.write_all(&request).await.map_err(|_| Unconfirmed)?;
        stdin.shutdown().await.map_err(|_| Unconfirmed)?;
        drop(stdin);
        drop(request);
        let mut output = Zeroizing::new(Vec::new());
        let mut stdout = child.stdout.take().ok_or(Unconfirmed)?.take(16 * 1024 + 1);
        let (exit, done, body) = tokio::join!(
            child.wait(),
            status.read_to_end(&mut report),
            stdout.read_to_end(&mut *output)
        );
        done.map_err(|_| Unconfirmed)?;
        body.map_err(|_| Unconfirmed)?;
        if child_status(&report, exit.map_err(|_| Unconfirmed)?.code())? != 0 {
            return Err(Failed);
        }
        review.check().map_err(|_| Revoked)?;
        Ok(output)
    };
    let outcome = tokio::select! {
        biased;
        _=stop.cancelled()=>Err(Unconfirmed),
        _=tokio::time::sleep(Duration::from_secs(if weights.is_some(){75}else{10}))=>Err(Unconfirmed),
        result=exchange=>result,
    };
    if outcome.is_err() && child.id().is_some() {
        let _ = child.start_kill();
        let _ = timeout(Duration::from_secs(2), child.wait()).await;
        return Err(Unconfirmed);
    }
    if stop.is_cancelled() && outcome.is_ok() {
        return Err(Revoked);
    }
    outcome
}

#[test]
fn r376_reader_has_a_new_empty_home_no_model_mount_no_network_and_no_external_url() {
    let cmd = command(
        Path::new("/usr/bin/bwrap"),
        Path::new("/bundle/cli"),
        None,
        8,
    );
    let args = cmd
        .as_std()
        .get_args()
        .map(|a| a.to_str().unwrap())
        .collect::<Vec<_>>();
    assert!(args.ends_with(&["--", "/reader", "--taomni-browser-text-v1"]));
    assert!(args.windows(2).any(|a| a == ["--dir", "/tmp/browser"]));
    assert!(
        args.windows(3)
            .any(|a| a == ["--setenv", "HOME", "/tmp/browser"])
    );
    assert!(args.windows(2).any(|a| a == ["--tmpfs", "/tmp"]));
    for flag in [
        "--unshare-all",
        "--disable-userns",
        "--clearenv",
        "--die-with-parent",
        "--new-session",
    ] {
        assert!(args.contains(&flag));
    }
    assert!(
        args.iter()
            .all(|a| !a.contains("https:") && !a.contains("inference") && !a.contains("workspace"))
    );
    for path in [
        "/home",
        "/usr",
        "/usr/bin",
        "--share-net",
        "--bind",
        "/etc/resolv.conf",
    ] {
        assert!(!args.contains(&path));
    }
}
