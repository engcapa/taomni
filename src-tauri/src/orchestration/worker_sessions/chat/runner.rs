//! Launch only the sibling CPU decoder in a new Linux namespace. The
//! prompt goes through stdin after the launcher reports a real child.
//! The child can read only runtime libraries and the selected model.
use super::{Answer, Failure, Input, Review, fingerprint};
use crate::orchestration::{
    controlled_exec::check_linux_isolation,
    linux_sandbox,
    policy::CapabilityLevel,
    worker_sessions::{LOCAL_CHAT, Resource, workspace::child_status},
};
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

fn input(review: &Review) -> Result<&Input> {
    let Resource::Chat(input) = &review.resource else {
        return Err(Revoked);
    };
    Ok(input)
}

fn command(launcher: &Path, cli: &Path, weights: &Path, status_fd: i32) -> Command {
    let mut cmd = Command::new(launcher);
    cmd.env_clear()
        .current_dir("/")
        .process_group(0)
        .kill_on_drop(true)
        .args(linux_sandbox::inference_args())
        .args(["--dir", "/inference", "--ro-bind"])
        .arg(cli)
        .args(["/inference/decoder", "--ro-bind"])
        .arg(weights)
        .args([
            "/inference/weights.gguf",
            "--remount-ro",
            "/",
            "--remount-ro",
            "/dev",
            "--chdir",
            "/inference",
            "--clearenv",
            "--setenv",
            "HOME",
            "/tmp",
            "--setenv",
            "LANG",
            "C",
            "--json-status-fd",
        ])
        .arg(status_fd.to_string())
        .args(["--", "/inference/decoder", "--taomni-local-chat-v1"])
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
                (libc::RLIMIT_AS, 7 * 1024 * 1024 * 1024),
                (libc::RLIMIT_FSIZE, 3 * 1024 * 1024 * 1024),
                (libc::RLIMIT_CPU, 120),
                (libc::RLIMIT_NPROC, 128),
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

async fn prepare(review: Arc<Review>, stop: CancellationToken) -> Result<()> {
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

fn started(line: &[u8]) -> bool {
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

pub(super) async fn run(review: Arc<Review>, stop: CancellationToken) -> Result<Answer> {
    prepare(review.clone(), stop.clone()).await?;
    let input = input(&review)?;
    let (read, writer) = UnixStream::pair().map_err(|_| Failed)?;
    read.set_nonblocking(true).map_err(|_| Failed)?;
    let read = tokio::net::UnixStream::from_std(read).map_err(|_| Failed)?;
    if writer.as_raw_fd() <= 2 {
        return Err(Failed);
    }
    let mut cmd = command(
        &input.sandbox.path,
        &input.cli.path,
        &input.image.pathname(),
        writer.as_raw_fd(),
    );
    let owner = review.owner.upgrade().ok_or(Revoked)?;
    let mut child = {
        input.check().map_err(|_| Revoked)?;
        let store = owner.store_guard().map_err(|_| Revoked)?;
        review.verify(&owner, &store).map_err(|_| Revoked)?;
        let _gate = owner
            .authority_guard(LOCAL_CHAT, review.access.vault)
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
        let request = input.request(&review.token).map_err(|_| Failed)?;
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
        Answer::parse(&output, &review.token, input.image.id(), input.vault).map_err(|_| Failed)
    };
    let outcome = tokio::select! {
        biased;
        _=stop.cancelled()=>Err(Unconfirmed),
        _=tokio::time::sleep(Duration::from_secs(75))=>Err(Unconfirmed),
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
fn r366_launch_only_maps_runtime_libraries_and_pinned_files_without_a_host_network() {
    let cmd = command(
        Path::new("/usr/bin/bwrap"),
        Path::new("/bundle/cli"),
        Path::new("/data/selected.gguf"),
        8,
    );
    let args = cmd
        .as_std()
        .get_args()
        .map(|a| a.to_str().unwrap())
        .collect::<Vec<_>>();
    assert!(args.ends_with(&["--", "/inference/decoder", "--taomni-local-chat-v1"]));
    for absent in [
        "/usr",
        "/usr/bin",
        "/etc/hosts",
        "/home",
        "/bin",
        "--share-net",
        "--bind",
    ] {
        assert!(!args.contains(&absent));
    }
    for flag in [
        "--json-status-fd",
        "--disable-userns",
        "--unshare-all",
        "--die-with-parent",
        "--clearenv",
        "--new-session",
    ] {
        assert!(args.contains(&flag));
    }
    assert!(args.windows(3).any(|v| v
        == [
            "--ro-bind",
            "/data/selected.gguf",
            "/inference/weights.gguf"
        ]));
    assert!(started(b"{\"child-pid\":42}\n"));
    for malformed in [
        "{}",
        "{\"child-pid\":1}\n",
        "{\"child-pid\":2,\"exit-code\":0}\n",
    ] {
        assert!(!started(malformed.as_bytes()));
    }
}
