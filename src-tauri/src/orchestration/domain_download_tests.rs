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
                                format!("bytes {start}-{}/{}", content.len() - 1, content.len()),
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
