//! Verified artifact transfer primitive. A model manager must supply a trusted
//! HTTPS source, published digest and a private, host-owned artifact directory.
//! This helper alone does not register a model, tool or unrestricted downloader.
use super::contract::{ErrorCode, OrchestrationError};
use super::local_document::{file_identity, regular_file};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

#[path = "domain_download_request.rs"]
mod request;
#[cfg(test)]
#[path = "domain_download_tests.rs"]
mod tests;
pub(super) use request::{Monitor, Step};
use request::{Transfer, fetch};

const MAX_ARTIFACT_BYTES: u64 = 64 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DownloadReceipt {
    pub bytes_received: u64,
    pub resumed_from_bytes: u64,
    pub restarted_from_zero: bool,
    pub sha256_hex: String,
    pub direct_fallback_used: bool,
}

fn error(code: ErrorCode, key: &str) -> OrchestrationError {
    OrchestrationError::new(code, false, key)
}
fn failed(key: &str) -> OrchestrationError {
    error(ErrorCode::RuntimeUnavailable, key)
}
fn cancelled_error() -> OrchestrationError {
    error(ErrorCode::Conflict, "orch.error.downloadCancelled")
}
fn invalid_range() -> OrchestrationError {
    error(ErrorCode::Conflict, "orch.error.invalidContentRange")
}
fn check_cancel(cancel: &AtomicBool) -> Result<(), OrchestrationError> {
    if cancel.load(Ordering::Acquire) {
        Err(cancelled_error())
    } else {
        Ok(())
    }
}
async fn wait_cancel(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Acquire) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn validated_source(url: &str) -> Result<reqwest::Url, OrchestrationError> {
    let url = reqwest::Url::parse(url)
        .map_err(|_| error(ErrorCode::InvalidInput, "orch.error.invalidDownloadSource"))?;
    let scheme_ok = url.scheme() == "https"
        || cfg!(test)
            && url.scheme() == "http"
            && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"));
    if !scheme_ok
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(error(
            ErrorCode::InvalidInput,
            "orch.error.invalidDownloadSource",
        ));
    }
    Ok(url)
}

fn artifact_paths(dest: &Path, partial: &Path) -> Result<(PathBuf, PathBuf), OrchestrationError> {
    let denied = || error(ErrorCode::ScopeDenied, "orch.error.artifactPathUnverified");
    let parent = dest
        .parent()
        .ok_or_else(denied)?
        .canonicalize()
        .map_err(|_| denied())?;
    let other = partial
        .parent()
        .ok_or_else(denied)?
        .canonicalize()
        .map_err(|_| denied())?;
    if parent != other {
        return Err(denied());
    }
    let meta = fs::symlink_metadata(&parent).map_err(|_| denied())?;
    if !meta.is_dir() {
        return Err(denied());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o022 != 0 {
            return Err(denied());
        }
    }
    let dest = parent.join(dest.file_name().ok_or_else(denied)?);
    let partial = parent.join(partial.file_name().ok_or_else(denied)?);
    if dest == partial {
        return Err(denied());
    }
    match fs::symlink_metadata(&dest) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((dest, partial)),
        _ => Err(error(
            ErrorCode::Conflict,
            "orch.error.artifactDestinationExists",
        )),
    }
}

fn open_partial(path: &Path) -> Result<Option<(fs::File, u64, String)>, OrchestrationError> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(failed("orch.error.partialFileOpen")),
        Ok(_) => {}
    }
    let (file, meta) = regular_file(path)?;
    let identity = file_identity(&file)?;
    if meta.len() > MAX_ARTIFACT_BYTES {
        return Err(error(ErrorCode::Conflict, "orch.error.artifactTooLarge"));
    }
    let mut opts = fs::OpenOptions::new();
    opts.read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x0020_0000);
    }
    let writable = opts
        .open(path)
        .map_err(|_| failed("orch.error.partialFileOpen"))?;
    if file_identity(&writable)? != identity
        || writable
            .metadata()
            .map_err(|_| failed("orch.error.partialFileOpen"))?
            .len()
            != meta.len()
    {
        return Err(error(
            ErrorCode::Conflict,
            "orch.error.artifactPathUnverified",
        ));
    }
    Ok(Some((writable, meta.len(), identity)))
}

// Range-to-end requests must get exactly the requested suffix, not just a
// matching start prefix or an unrelated successful status.
fn suffix_total(header: &str, offset: u64) -> Result<u64, OrchestrationError> {
    let (interval, total) = header
        .strip_prefix("bytes ")
        .and_then(|v| v.split_once('/'))
        .ok_or_else(invalid_range)?;
    let (start, end) = interval.split_once('-').ok_or_else(invalid_range)?;
    let parse = |v: &str| -> Result<u64, OrchestrationError> {
        if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
            return Err(invalid_range());
        }
        v.parse().map_err(|_| invalid_range())
    };
    let (start, end, total) = (parse(start)?, parse(end)?, parse(total)?);
    if offset == 0
        || start != offset
        || start > end
        || end.checked_add(1) != Some(total)
        || total > MAX_ARTIFACT_BYTES
    {
        return Err(invalid_range());
    }
    Ok(total)
}

/// A 416 can justify a zero-offset retry only when the server gives an
/// exact bounded length which really excludes our requested offset.
fn unsatisfied_total(header: &str, offset: u64) -> Result<u64, OrchestrationError> {
    let total = header.strip_prefix("bytes */").ok_or_else(invalid_range)?;
    if total.is_empty() || !total.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid_range());
    }
    let total: u64 = total.parse().map_err(|_| invalid_range())?;
    if offset == 0 || total > offset || total > MAX_ARTIFACT_BYTES {
        return Err(invalid_range());
    }
    Ok(total)
}

fn new_partial(path: &Path) -> Result<(tokio::fs::File, String), OrchestrationError> {
    let mut opts = fs::OpenOptions::new();
    opts.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts
        .open(path)
        .map_err(|_| failed("orch.error.partialFileOpen"))?;
    let identity = file_identity(&file)?;
    Ok((tokio::fs::File::from_std(file), identity))
}

async fn reset_partial(file: &mut tokio::fs::File) -> Result<(), OrchestrationError> {
    file.set_len(0)
        .await
        .map_err(|_| failed("orch.error.partialWriteErr"))?;
    file.sync_all()
        .await
        .map_err(|_| failed("orch.error.partialWriteErr"))
}

async fn publish_verified(
    mut file: tokio::fs::File,
    identity: &str,
    partial: &Path,
    dest: &Path,
    size: u64,
    cancel: &AtomicBool,
    monitor: &dyn Monitor,
) -> Result<(), OrchestrationError> {
    file.flush()
        .await
        .map_err(|_| failed("orch.error.partialWriteErr"))?;
    file.sync_all()
        .await
        .map_err(|_| failed("orch.error.partialWriteErr"))?;
    // Do not publish a swapped pathname. The caller owns the private parent;
    // a hostile same-UID filesystem writer still requires OS containment.
    let (named, meta) = regular_file(partial)?;
    if file_identity(&named)? != identity || meta.len() != size {
        return Err(error(
            ErrorCode::Conflict,
            "orch.error.artifactPathUnverified",
        ));
    }
    drop(named);
    drop(file);
    check_cancel(cancel)?;
    let modified = meta
        .modified()
        .map_err(|_| failed("orch.error.checksumReadErr"))?;
    monitor.publish(identity, modified, &mut || {
        check_cancel(cancel)?;
        crate::filebrowser::local_ops::rename_no_replace(partial, dest)
            .map_err(|_| failed("orch.error.atomicReplaceFailed"))
    })
}

pub(super) async fn hash_partial(
    file: &mut tokio::fs::File,
    cancel: &AtomicBool,
) -> Result<(u64, String), OrchestrationError> {
    let read_error = |_| failed("orch.error.checksumReadErr");
    let before = file.metadata().await.map_err(read_error)?;
    file.seek(io::SeekFrom::Start(0))
        .await
        .map_err(|_| failed("orch.error.checksumReadErr"))?;
    let mut hash = Sha256::new();
    let mut size = 0_u64;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let n = tokio::select! { biased; _=wait_cancel(cancel)=>return Err(cancelled_error()), n=file.read(&mut buffer)=>n.map_err(|_|failed("orch.error.checksumReadErr"))? };
        if n == 0 {
            break;
        }
        size = size
            .checked_add(n as u64)
            .filter(|n| *n <= MAX_ARTIFACT_BYTES)
            .ok_or_else(|| error(ErrorCode::Conflict, "orch.error.artifactTooLarge"))?;
        hash.update(&buffer[..n]);
    }
    let after = file.metadata().await.map_err(read_error)?;
    if before.len() != size
        || after.len() != size
        || before.modified().map_err(read_error)? != after.modified().map_err(read_error)?
    {
        return Err(error(
            ErrorCode::Conflict,
            "orch.error.artifactPathUnverified",
        ));
    }
    Ok((size, hex::encode(hash.finalize())))
}

fn validate_digest(expected_sha256: &str) -> Result<(), OrchestrationError> {
    if expected_sha256.len() != 64
        || !expected_sha256.bytes().all(|b| b.is_ascii_hexdigit())
        || expected_sha256.bytes().all(|b| b == b'0')
    {
        return Err(error(
            ErrorCode::InvalidInput,
            "orch.error.invalidDownloadChecksum",
        ));
    }
    Ok(())
}

/// Cancellation interrupts pending HTTP connection/body reads. A cancelled or
/// invalid transfer cannot replace the currently installed model; partial data
/// remains separate for inspection or an explicit restart.
pub async fn verified_resumable_download(
    url: &str,
    dest_path: &Path,
    partial_path: &Path,
    expected_sha256: &str,
    proxy_url: Option<&str>,
    direct_mode: bool,
    cancel: &AtomicBool,
) -> Result<DownloadReceipt, OrchestrationError> {
    check_cancel(cancel)?;
    validate_digest(expected_sha256)?;
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(20));
    if !direct_mode {
        let proxy =
            proxy_url.ok_or_else(|| error(ErrorCode::InvalidInput, "orch.error.invalidProxy"))?;
        builder = builder.proxy(
            reqwest::Proxy::all(proxy)
                .map_err(|_| error(ErrorCode::InvalidInput, "orch.error.invalidProxy"))?,
        );
    }
    let client = builder
        .build()
        .map_err(|_| failed("orch.error.httpClientBuild"))?;

    transfer(
        Transfer {
            url,
            dest_path,
            partial_path,
            expected_sha256,
            expected_bytes: None,
        },
        &client,
        cancel,
        &(),
    )
    .await
}

pub(super) use request::Transfer as Download;

pub(super) async fn transfer(
    spec: Transfer<'_>,
    client: &reqwest::Client,
    cancel: &AtomicBool,
    monitor: &dyn Monitor,
) -> Result<DownloadReceipt, OrchestrationError> {
    check_cancel(cancel)?;
    let Transfer {
        url,
        dest_path,
        partial_path,
        expected_sha256,
        expected_bytes,
    } = spec;
    validate_digest(expected_sha256)?;
    if expected_bytes.is_some_and(|size| size == 0 || size > MAX_ARTIFACT_BYTES) {
        return Err(invalid_range());
    }
    monitor.before_io()?;
    let url = validated_source(url)?;
    let (dest_path, partial_path) = artifact_paths(dest_path, partial_path)?;
    let existing = open_partial(&partial_path)?;
    let mut offset = existing.as_ref().map_or(0, |(_, n, _)| *n);
    let mut artifact = existing.map(|(file, _, id)| (tokio::fs::File::from_std(file), id));
    if expected_bytes.is_some_and(|n| offset > n) {
        return Err(invalid_range());
    }
    // A crash/cancel can occur after the last byte, but before publication.
    // Verify the trusted digest locally first, even when offline. Never
    // depend on an untrusted server to say that a partial is complete.
    let mut restarted = false;
    if let Some((file, _)) = artifact
        .as_mut()
        .filter(|_| expected_bytes.is_none_or(|n| n == offset))
    {
        monitor.progress(Step::Verifying, offset, false);
        let (size, digest) = hash_partial(file, cancel).await?;
        if size != offset {
            return Err(error(
                ErrorCode::Conflict,
                "orch.error.artifactPathUnverified",
            ));
        }
        if digest.eq_ignore_ascii_case(expected_sha256) {
            let (file, id) = artifact.take().expect("verified partial is open");
            publish_verified(file, &id, &partial_path, &dest_path, size, cancel, monitor).await?;
            return Ok(DownloadReceipt {
                bytes_received: size,
                resumed_from_bytes: size,
                restarted_from_zero: false,
                sha256_hex: digest,
                direct_fallback_used: false,
            });
        }
        if expected_bytes == Some(offset) {
            check_cancel(cancel)?;
            reset_partial(file).await?;
            offset = 0;
            restarted = true;
        }
    }
    loop {
        check_cancel(cancel)?;
        monitor.progress(Step::Connecting, offset, restarted);
        let response = fetch(client, &url, offset, cancel, monitor).await?;
        let (resumed_from, expected_total) = match response.status() {
            reqwest::StatusCode::PARTIAL_CONTENT => {
                let header = response
                    .headers()
                    .get(reqwest::header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(invalid_range)?;
                let total = suffix_total(header, offset)?;
                if response
                    .content_length()
                    .is_some_and(|n| n != total - offset)
                {
                    return Err(invalid_range());
                }
                (offset, Some(total))
            }
            reqwest::StatusCode::RANGE_NOT_SATISFIABLE => {
                let header = response
                    .headers()
                    .get(reqwest::header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(invalid_range)?;
                let total = unsatisfied_total(header, offset)?;
                if expected_bytes.is_some_and(|n| n != total) {
                    return Err(invalid_range());
                }
                // The trusted digest already rejected the partial. Retry
                // once without Range on the same client/proxy, never direct
                // fallback. The second request has offset zero, so any 416
                // then is rejected above rather than looping.
                let (file, _) = artifact.as_mut().ok_or_else(invalid_range)?;
                check_cancel(cancel)?;
                reset_partial(file).await?;
                offset = 0;
                restarted = true;
                continue;
            }
            reqwest::StatusCode::OK => {
                if response
                    .headers()
                    .get(reqwest::header::CONTENT_RANGE)
                    .is_some_and(|v| !v.as_bytes().is_empty())
                {
                    return Err(invalid_range());
                }
                let total = response.content_length();
                if total.is_some_and(|n| n > MAX_ARTIFACT_BYTES) {
                    return Err(error(ErrorCode::Conflict, "orch.error.artifactTooLarge"));
                }
                restarted |= offset > 0;
                (0, total)
            }
            _ => {
                return Err(OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    true,
                    "orch.error.downloadHttpStatus",
                ));
            }
        };
        check_cancel(cancel)?;
        let expected_total = request::checked_total(expected_bytes, expected_total)?;
        monitor.before_io()?;
        if artifact.is_none() {
            artifact = Some(new_partial(&partial_path)?);
        }
        let (file, _) = artifact.as_mut().expect("partial opened");
        if resumed_from == 0 {
            reset_partial(file).await?;
        }
        file.seek(io::SeekFrom::Start(resumed_from))
            .await
            .map_err(|_| failed("orch.error.partialWriteErr"))?;
        let mut stream = response.bytes_stream();
        let mut received = resumed_from;
        monitor.progress(Step::Downloading, received, restarted);
        loop {
            let next = tokio::select! { biased; _=wait_cancel(cancel)=>return Err(cancelled_error()), item=stream.next()=>item };
            let Some(chunk) = next else {
                break;
            };
            let chunk = chunk.map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    true,
                    "orch.error.downloadStreamErr",
                )
            })?;
            let new_size = received
                .checked_add(chunk.len() as u64)
                .filter(|n| {
                    *n <= MAX_ARTIFACT_BYTES && expected_total.is_none_or(|total| *n <= total)
                })
                .ok_or_else(invalid_range)?;
            tokio::select! { biased; _=wait_cancel(cancel)=>return Err(cancelled_error()), r=file.write_all(&chunk)=>r.map_err(|_|failed("orch.error.partialWriteErr"))? };
            received = new_size;
            monitor.progress(Step::Downloading, received, restarted);
        }
        if expected_total.is_some_and(|total| received != total) {
            return Err(invalid_range());
        }
        file.flush()
            .await
            .map_err(|_| failed("orch.error.partialWriteErr"))?;
        monitor.progress(Step::Verifying, received, restarted);
        let (size, digest) = hash_partial(file, cancel).await?;
        if size != received || !digest.eq_ignore_ascii_case(expected_sha256) {
            // Never leave a known corrupted prefix for the next attempt. A
            // resumed suffix may belong to a different artifact; make one
            // full authenticated retry, then preserve a clean empty partial
            // and report the checksum failure if that fails too.
            reset_partial(file).await?;
            if resumed_from > 0 && !restarted {
                offset = 0;
                restarted = true;
                continue;
            }
            return Err(error(ErrorCode::Conflict, "orch.error.checksumMismatch"));
        }
        let (file, id) = artifact.take().expect("verified partial is open");
        publish_verified(file, &id, &partial_path, &dest_path, size, cancel, monitor).await?;
        return Ok(DownloadReceipt {
            bytes_received: received,
            resumed_from_bytes: resumed_from,
            restarted_from_zero: restarted,
            sha256_hex: digest,
            direct_fallback_used: false,
        });
    }
}
