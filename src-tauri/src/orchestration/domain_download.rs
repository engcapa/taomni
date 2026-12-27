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
    crate::filebrowser::local_ops::rename_no_replace(partial, dest)
        .map_err(|_| failed("orch.error.atomicReplaceFailed"))
}

async fn hash_partial(
    file: &mut tokio::fs::File,
    cancel: &AtomicBool,
) -> Result<(u64, String), OrchestrationError> {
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
    Ok((size, hex::encode(hash.finalize())))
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
    if expected_sha256.len() != 64
        || !expected_sha256.bytes().all(|b| b.is_ascii_hexdigit())
        || expected_sha256.bytes().all(|b| b == b'0')
    {
        return Err(error(
            ErrorCode::InvalidInput,
            "orch.error.invalidDownloadChecksum",
        ));
    }
    let url = validated_source(url)?;
    let (dest_path, partial_path) = artifact_paths(dest_path, partial_path)?;
    let existing = open_partial(&partial_path)?;
    let mut offset = existing.as_ref().map_or(0, |(_, n, _)| *n);
    let mut artifact = existing.map(|(file, _, id)| (tokio::fs::File::from_std(file), id));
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

    // A crash/cancel can occur after the last byte, but before publication.
    // Verify the trusted digest locally first, even when offline. Never
    // depend on an untrusted server to say that a partial is complete.
    if let Some((file, _)) = artifact.as_mut() {
        let (size, digest) = hash_partial(file, cancel).await?;
        if size != offset {
            return Err(error(
                ErrorCode::Conflict,
                "orch.error.artifactPathUnverified",
            ));
        }
        if digest.eq_ignore_ascii_case(expected_sha256) {
            let (file, id) = artifact.take().expect("verified partial is open");
            publish_verified(file, &id, &partial_path, &dest_path, size, cancel).await?;
            return Ok(DownloadReceipt {
                bytes_received: size,
                resumed_from_bytes: size,
                restarted_from_zero: false,
                sha256_hex: digest,
                direct_fallback_used: false,
            });
        }
    }
    let mut restarted = false;
    loop {
        check_cancel(cancel)?;
        let mut request = client
            .get(url.clone())
            .header(reqwest::header::ACCEPT_ENCODING, "identity");
        if offset > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={offset}-"));
        }
        let response = tokio::select! { biased; _=wait_cancel(cancel)=>return Err(cancelled_error()), r=request.send()=>r.map_err(|_|OrchestrationError::new(ErrorCode::RuntimeUnavailable,true,"orch.error.downloadProxyOrNetFailed"))? };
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
                unsatisfied_total(header, offset)?;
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
        }
        if expected_total.is_some_and(|total| received != total) {
            return Err(invalid_range());
        }
        file.flush()
            .await
            .map_err(|_| failed("orch.error.partialWriteErr"))?;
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
        publish_verified(file, &id, &partial_path, &dest_path, size, cancel).await?;
        return Ok(DownloadReceipt {
            bytes_received: received,
            resumed_from_bytes: resumed_from,
            restarted_from_zero: restarted,
            sha256_hex: digest,
            direct_fallback_used: false,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn private_artifact_dir() -> tempfile::TempDir {
        // The transfer primitive requires a host-owned directory without group
        // or other write access. tempfile defaults depend on process umask.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tempfile::Builder::new()
                .permissions(fs::Permissions::from_mode(0o700))
                .tempdir()
                .unwrap()
        }
        #[cfg(not(unix))]
        tempfile::tempdir().unwrap()
    }

    async fn interrupted_partial(path: &Path, bytes: &[u8]) {
        // Reproduce a persisted Core-created partial, including its permissions.
        let (mut file, _) = new_partial(path).unwrap();
        file.write_all(bytes).await.unwrap();
        file.flush().await.unwrap();
        file.sync_all().await.unwrap();
    }

    #[test]
    fn range_requires_exact_bounded_suffix() {
        assert_eq!(suffix_total("bytes 12-43/44", 12).unwrap(), 44);
        for header in [
            "bytes 12-23/44",
            "bytes 12-44/44",
            "bytes 12-43/*",
            "bytes 12-43/45",
            "bytes 0-43/44",
            "bytes 12-43/44 garbage",
            "bytes 12-18446744073709551615/0",
        ] {
            assert!(suffix_total(header, 12).is_err(), "{header}");
        }
        assert!(suffix_total("bytes 0-43/44", 0).is_err());
    }
    #[test]
    fn unsatisfied_range_requires_a_real_bounded_end() {
        assert_eq!(unsatisfied_total("bytes */12", 12).unwrap(), 12);
        assert_eq!(unsatisfied_total("bytes */11", 12).unwrap(), 11);
        for bad in [
            "bytes */13",
            "bytes */*",
            "bytes */-1",
            "bytes */12 garbage",
            "bytes 0-11/12",
        ] {
            assert!(unsatisfied_total(bad, 12).is_err(), "{bad}");
        }
        assert!(unsatisfied_total("bytes */0", 0).is_err());
    }

    #[tokio::test]
    async fn completed_partial_is_recovered_without_network() {
        let dir = private_artifact_dir();
        let dest = dir.path().join("model");
        let partial = dir.path().join("model.part");
        let content = b"verified complete artifact";
        interrupted_partial(&partial, content).await;
        let receipt = verified_resumable_download(
            "https://unused.invalid/artifact",
            &dest,
            &partial,
            &hex::encode(Sha256::digest(content)),
            Some("http://127.0.0.1:1"),
            false,
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
        assert_eq!(receipt.resumed_from_bytes, content.len() as u64);
        assert_eq!(fs::read(dest).unwrap(), content);
        assert!(!partial.exists());
        assert!(!receipt.restarted_from_zero);
        assert!(!receipt.direct_fallback_used);
    }

    #[tokio::test]
    async fn invalid_partial_is_reset_once_and_never_published_on_checksum_failure() {
        use axum::{
            Router,
            http::{HeaderMap, StatusCode, header},
            routing::get,
        };
        use std::sync::{Arc, Mutex};
        let content = b"trusted artifact";
        let digest = hex::encode(Sha256::digest(content));
        for (prior, malformed_416, bad_full) in [
            (
                b"old full artifact with extra bytes".as_slice(),
                false,
                false,
            ),
            (b"bad".as_slice(), false, false),
            (b"bad".as_slice(), false, true),
            (
                b"old full artifact with extra bytes".as_slice(),
                true,
                false,
            ),
        ] {
            let seen = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
            let requests = seen.clone();
            let app = Router::new().route(
                "/artifact",
                get(move |headers: HeaderMap| {
                    let requests = requests.clone();
                    async move {
                        let range = headers
                            .get(header::RANGE)
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_owned);
                        requests.lock().unwrap().push(range.clone());
                        if let Some(range) = range {
                            let start: usize = range
                                .strip_prefix("bytes=")
                                .unwrap()
                                .strip_suffix('-')
                                .unwrap()
                                .parse()
                                .unwrap();
                            if start >= content.len() {
                                let total = if malformed_416 {
                                    start + 1
                                } else {
                                    content.len()
                                };
                                return (
                                    StatusCode::RANGE_NOT_SATISFIABLE,
                                    [(header::CONTENT_RANGE, format!("bytes */{total}"))],
                                    Vec::new(),
                                );
                            }
                            return (
                                StatusCode::PARTIAL_CONTENT,
                                [(
                                    header::CONTENT_RANGE,
                                    format!(
                                        "bytes {start}-{}/{}",
                                        content.len() - 1,
                                        content.len()
                                    ),
                                )],
                                content[start..].to_vec(),
                            );
                        }
                        let data = if bad_full {
                            b"untrusted content".to_vec()
                        } else {
                            content.to_vec()
                        };
                        (
                            StatusCode::OK,
                            [(header::CONTENT_RANGE, String::new())],
                            data,
                        )
                    }
                }),
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/artifact", listener.local_addr().unwrap());
            let server = tokio::spawn(async move {
                axum::serve(listener, app).await.unwrap();
            });
            let dir = private_artifact_dir();
            let dest = dir.path().join("model");
            let partial = dir.path().join("model.part");
            interrupted_partial(&partial, prior).await;
            let result = verified_resumable_download(
                &url,
                &dest,
                &partial,
                &digest,
                None,
                true,
                &AtomicBool::new(false),
            )
            .await;
            if malformed_416 {
                assert_eq!(
                    result.unwrap_err().message_key,
                    "orch.error.invalidContentRange"
                );
                assert_eq!(fs::read(&partial).unwrap(), prior);
                assert_eq!(seen.lock().unwrap().len(), 1);
            } else if bad_full {
                assert_eq!(
                    result.unwrap_err().message_key,
                    "orch.error.checksumMismatch"
                );
                assert!(!dest.exists());
                assert_eq!(fs::metadata(&partial).unwrap().len(), 0);
                assert_eq!(
                    seen.lock().unwrap().as_slice(),
                    &[Some(format!("bytes={}-", prior.len())), None]
                );
            } else {
                let receipt = result.unwrap();
                assert!(receipt.restarted_from_zero);
                assert_eq!(receipt.resumed_from_bytes, 0);
                assert_eq!(fs::read(&dest).unwrap(), content);
                assert!(!partial.exists());
                assert_eq!(
                    seen.lock().unwrap().as_slice(),
                    &[Some(format!("bytes={}-", prior.len())), None]
                );
            }
            server.abort();
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn group_writable_artifact_directory_is_rejected_without_access() {
        use std::os::unix::fs::PermissionsExt;
        let dir = private_artifact_dir();
        let dest = dir.path().join("model");
        let partial = dir.path().join("model.part");
        let content = b"verified complete artifact";
        interrupted_partial(&partial, content).await;
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o770)).unwrap();
        let err = verified_resumable_download(
            "https://unused.invalid/artifact",
            &dest,
            &partial,
            &hex::encode(Sha256::digest(content)),
            None,
            true,
            &AtomicBool::new(false),
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::ScopeDenied);
        assert_eq!(err.message_key, "orch.error.artifactPathUnverified");
        assert!(!dest.exists());
        assert_eq!(fs::read(partial).unwrap(), content);
    }

    #[tokio::test]
    async fn cancelled_before_transfer_does_not_touch_artifacts() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("model");
        let partial = dir.path().join("model.part");
        fs::write(&partial, b"resume").unwrap();
        let cancel = AtomicBool::new(true);
        let err = verified_resumable_download(
            "https://example.invalid/artifact",
            &dest,
            &partial,
            &"a".repeat(64),
            None,
            true,
            &cancel,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::Conflict);
        assert!(!dest.exists());
        assert_eq!(fs::read(partial).unwrap(), b"resume");
    }

    #[tokio::test]
    async fn placeholder_digest_is_rejected_before_any_transfer_or_file_access() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("model");
        let partial = dir.path().join("model.part");
        fs::write(&partial, b"resume").unwrap();
        // A deliberately invalid URL proves the published digest is checked
        // before even validating the transfer source or touching the partial.
        let err = verified_resumable_download(
            "not-an-artifact-url",
            &dest,
            &partial,
            &"0".repeat(64),
            None,
            true,
            &AtomicBool::new(false),
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidInput);
        assert_eq!(err.message_key, "orch.error.invalidDownloadChecksum");
        assert!(!dest.exists());
        assert_eq!(fs::read(partial).unwrap(), b"resume");
    }
}
