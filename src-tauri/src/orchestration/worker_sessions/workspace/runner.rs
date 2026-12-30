//! The child sees a sealed copy per approved file and a private scratch tmpfs. bwrap's
//! separate status descriptor, never program output, supplies exit evidence.
use super::{Input, TIMEOUT_MS};
use crate::orchestration::{
    controlled_exec::check_linux_isolation,
    linux_sandbox,
    policy::CapabilityLevel,
    worker_sessions::{Failure, Projection, Review},
};
use Failure::*;
use std::{
    fs::File,
    io::{self, Seek, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::net::UnixStream,
    },
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    process::Command,
    time::timeout,
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;
type Result<T> = std::result::Result<T, Failure>;

pub(super) fn sealed(bytes: &[u8]) -> io::Result<File> {
    // SAFETY: the C string is terminated, and only the returned owned
    // anonymous descriptor is converted into a File.
    let fd = unsafe {
        libc::memfd_create(
            c"reviewed-input".as_ptr(),
            libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(bytes)?;
    file.rewind()?;
    let seals = libc::F_SEAL_WRITE | libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL;
    if unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, seals) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(file)
}

pub(in crate::orchestration::worker_sessions) fn status(
    bytes: &[u8],
    code: Option<i32>,
) -> Result<u8> {
    if bytes.len() > 4096 || !bytes.ends_with(b"\n") {
        return Err(Unconfirmed);
    }
    let mut lines = bytes.split(|b| *b == b'\n');
    let parse =
        |row: &[u8]| serde_json::from_slice::<serde_json::Value>(row).map_err(|_| Unconfirmed);
    let start = parse(lines.next().ok_or(Unconfirmed)?)?;
    let end = parse(lines.next().ok_or(Unconfirmed)?)?;
    let exit = end["exit-code"]
        .as_u64()
        .and_then(|n| u8::try_from(n).ok())
        .ok_or(Unconfirmed)?;
    if !start["child-pid"]
        .as_u64()
        .is_some_and(|n| n > 1 && n <= i32::MAX as u64)
        || start.get("exit-code").is_some()
        || end.as_object().is_none_or(|o| o.len() != 1)
        || code != Some(i32::from(exit))
        || lines.next() != Some(&[][..])
        || lines.next().is_some()
    {
        return Err(Unconfirmed);
    }
    Ok(exit)
}

type Sources = Vec<(String, File)>;

fn inputs(cmd: &mut Command, sources: &Sources) -> Vec<i32> {
    let mut dirs = std::collections::BTreeSet::new();
    dirs.insert(std::path::PathBuf::from("/review"));
    for (name, _) in sources {
        for dir in std::path::Path::new(name)
            .ancestors()
            .skip(1)
            .take_while(|d| d.starts_with("/review"))
        {
            dirs.insert(dir.to_owned());
        }
    }
    for dir in dirs {
        cmd.arg("--dir").arg(dir);
    }
    let mut fds = Vec::with_capacity(sources.len());
    for (name, file) in sources {
        let fd = file.as_raw_fd();
        cmd.args(["--perms", "0400", "--ro-bind-data"])
            .arg(fd.to_string())
            .arg(name);
        fds.push(fd);
    }
    fds
}

fn command(input: &Input, sources: &Sources, status_fd: i32) -> Command {
    let mut cmd = isolated(&input.sandbox.path, sources, status_fd, "/review");
    cmd.arg(&input.tool.path)
        .args(input.recipe.arguments())
        .stdin(if input.query.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(if input.query.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    cmd
}

// Only the fixed build/test recipes and verified setup generator can
// append their own typed argv. No environment or input directory is inherited.
pub(super) fn isolated(
    sandbox: &std::path::Path,
    sources: &Sources,
    status_fd: i32,
    cwd: &str,
) -> Command {
    let mut cmd = Command::new(sandbox);
    cmd.env_clear()
        .current_dir("/")
        .process_group(0)
        .kill_on_drop(true)
        .args(linux_sandbox::limited_args(64 * 1024 * 1024));
    let descriptors = inputs(&mut cmd, sources);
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
        "/tmp",
        "--setenv",
        "PATH",
        "/usr/bin:/bin",
        "--setenv",
        "LANG",
        "C",
        "--setenv",
        "TZ",
        "UTC",
        "--setenv",
        "CI",
        "1",
        "--json-status-fd",
    ])
    .arg(status_fd.to_string())
    .arg("--")
    .stderr(Stdio::null());
    // SAFETY: all allocation and path construction occurred before fork.
    // Only async-signal-safe descriptor and resource-limit calls are made.
    unsafe {
        cmd.pre_exec(move || {
            if libc::fcntl(status_fd, libc::F_SETFD, 0) < 0
                || descriptors
                    .iter()
                    .any(|fd| libc::fcntl(*fd, libc::F_SETFD, 0) < 0)
            {
                return Err(io::Error::last_os_error());
            }
            for (key, limit) in [
                (libc::RLIMIT_CORE, 0),
                (libc::RLIMIT_AS, 1536 * 1024 * 1024),
                (libc::RLIMIT_FSIZE, 32 * 1024 * 1024),
                (libc::RLIMIT_CPU, 20),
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

struct Document {
    source: Zeroizing<Vec<u8>>,
    headers: Vec<(String, Zeroizing<Vec<u8>>)>,
}

async fn prepare(
    review: Arc<Review>,
    stop: CancellationToken,
) -> Result<(Sources, Option<Document>)> {
    tokio::task::spawn_blocking(move || {
        let live = || !stop.is_cancelled() && review.check().is_ok();
        if !live() {
            return Err(Revoked);
        }
        let proof = check_linux_isolation(&live);
        if proof.filesystem_sandbox != CapabilityLevel::Supported
            || proof.network_isolation != CapabilityLevel::Supported
        {
            return Err(Failed);
        }
        let code: Zeroizing<Vec<u8>> = review
            .input()?
            .bytes(review.access.vault)
            .map_err(|_| Revoked)?;
        let input = review.input()?;
        let mut sources = vec![(
            input.recipe.input().to_owned(),
            sealed(&code).map_err(|_| Failed)?,
        )];
        let additional = input.additional(review.access.vault).map_err(|_| Revoked)?;
        let headers = if input.has_headers() {
            input.group_bytes(&code).map_err(|_| Revoked)?
        } else {
            input
                .header_bytes(&code)
                .map_err(|_| Revoked)?
                .into_iter()
                .collect()
        };
        for (name, data) in &headers {
            if !additional.is_empty() || stop.is_cancelled() || input.query.is_none() {
                return Err(Revoked);
            }
            sources.push((format!("/review/{name}"), sealed(data).map_err(|_| Failed)?));
        }
        for (name, data) in additional {
            if stop.is_cancelled() {
                return Err(Revoked);
            }
            sources.push((name, sealed(&data).map_err(|_| Failed)?));
        }
        if !live() {
            return Err(Revoked);
        }
        Ok((
            sources,
            input.query.is_some().then_some(Document {
                source: code,
                headers,
            }),
        ))
    })
    .await
    .map_err(|_| Failed)?
}

pub(super) async fn execute(review: Arc<Review>, stop: CancellationToken) -> Result<Projection> {
    let (source, document) = prepare(review.clone(), stop.clone()).await?;
    let input = review.input()?;
    let (reader, writer) = UnixStream::pair().map_err(|_| Failed)?;
    reader.set_nonblocking(true).map_err(|_| Failed)?;
    let reader = tokio::net::UnixStream::from_std(reader).map_err(|_| Failed)?;
    if source.is_empty()
        || source.len() > 16
        || source.iter().any(|(_, f)| f.as_raw_fd() <= 2)
        || writer.as_raw_fd() <= 2
    {
        return Err(Failed);
    }
    let mut cmd = command(input, &source, writer.as_raw_fd());
    review.check().map_err(|_| Revoked)?;
    let owner = review.owner.upgrade().ok_or(Revoked)?;
    let mut child = {
        // The same gate serializes Vault transitions and switching the
        // current active dispatch with the actual launch.
        let store = owner.store_guard().map_err(|_| Revoked)?;
        review.verify(&owner, &store).map_err(|_| Revoked)?;
        let _gate = owner
            .authority_guard(super::COMMAND, review.access.vault)
            .map_err(|_| Revoked)?;
        if stop.is_cancelled() || input.check().is_err() {
            return Err(Revoked);
        }
        cmd.spawn().map_err(|_| Failed)?
    };
    drop(writer);
    drop(source);
    drop(cmd);
    drop(owner);
    let pipes = (child.stdin.take(), child.stdout.take());
    let communicate = async {
        match (pipes, document, input.query.as_ref()) {
            ((None, None), None, None) if !input.recipe.scope().language() => Ok(None),
            ((Some(write), Some(read)), Some(doc), Some(query)) => {
                review.check().map_err(|_| Revoked)?;
                if input.has_headers() {
                    super::protocol::exchange_unit(
                        read,
                        write,
                        input.recipe,
                        query,
                        &doc.source,
                        Some(super::protocol::Headers::Tree(&doc.headers)),
                        input.digest(),
                    )
                    .await
                    .map(Some)
                } else if let [(name, data)] = doc.headers.as_slice() {
                    super::protocol::exchange_files(
                        read,
                        write,
                        input.recipe,
                        query,
                        &doc.source,
                        Some((name, data)),
                        input.digest(),
                    )
                    .await
                    .map(Some)
                } else {
                    super::protocol::exchange(
                        read,
                        write,
                        input.recipe,
                        query,
                        &doc.source,
                        input.digest(),
                    )
                    .await
                    .map(Some)
                }
            }
            _ => Err(Failed),
        }
    };
    let mut report = Vec::new();
    let mut read = BufReader::new(reader.take(4097));
    let completed = async {
        read.read_until(b'\n', &mut report)
            .await
            .map_err(|_| Unconfirmed)?;
        #[cfg(test)]
        if let Some(owner) = review.owner.upgrade()
            && let Ok(start) = serde_json::from_slice::<serde_json::Value>(&report)
            && let Some(pid) = start["child-pid"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
        {
            owner
                .worker_sessions
                .observed_workspace_child
                .store(pid, std::sync::atomic::Ordering::SeqCst);
        }
        let (exit, read_result, language) =
            tokio::join!(child.wait(), read.read_to_end(&mut report), communicate);
        read_result.map_err(|_| Unconfirmed)?;
        let exit = status(&report, exit.map_err(|_| Unconfirmed)?.code())?;
        Ok::<_, Failure>((exit, language?))
    };
    let outcome = tokio::select! {
        biased;
        _=stop.cancelled()=>None,
        _=tokio::time::sleep(Duration::from_millis(TIMEOUT_MS))=>None,
        result=completed=>Some(result),
    };
    let Some(result) = outcome else {
        // Killing a launcher is not a child exit receipt. Always reap the
        // owned process and keep the missing terminal evidence explicit.
        let _ = child.start_kill();
        let _ = timeout(Duration::from_secs(2), child.wait()).await;
        return Err(Unconfirmed);
    };
    let (exit, language) = result?;
    if stop.is_cancelled() {
        return Err(Revoked);
    }
    review.check().map_err(|_| Revoked)?;
    if let Some(answer) = language {
        return if exit == 0 {
            Ok(Projection::Language(answer))
        } else {
            Err(Failed)
        };
    }
    Ok(Projection::Process {
        recipe: input.recipe,
        exit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r141_only_a_complete_matching_bwrap_status_is_an_exit_receipt() {
        let good = b"{\"child-pid\":99,\"net-namespace\":17}\n{\"exit-code\":4}\n";
        assert_eq!(status(good, Some(4)), Ok(4));
        assert_eq!(status(good, Some(0)), Err(Unconfirmed));
        assert_eq!(status(good, None), Err(Unconfirmed));
        for invalid in [
            b"success\n".as_slice(),
            b"{\"exit-code\":0}\n",
            b"{\"child-pid\":0}\n{\"exit-code\":0}\n",
            b"{\"child-pid\":8}\n{\"exit-code\":0}",
            b"{\"child-pid\":8}\n{\"exit-code\":0}\n{}\n",
            b"{\"child-pid\":8}\n{\"exit-code\":0,\"result\":true}\n",
        ] {
            assert_eq!(status(invalid, Some(0)), Err(Unconfirmed));
        }
    }
}
