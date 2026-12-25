//! Verified resumable artifact download (TASK-22a): proxy without silent direct fallback,
//! Range/Content-Range validation, cancel stops I/O immediately, SHA-256 before atomic replace.

use super::contract::{ErrorCode, OrchestrationError};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DownloadReceipt {
    pub bytes_received: u64,
    pub resumed_from_bytes: u64,
    pub restarted_from_zero: bool,
    pub sha256_hex: String,
    pub direct_fallback_used: bool,
}

/// Verified resumable artifact download enforcing explicit proxy/direct routing without silent
/// direct fallback, Range/Content-Range validation, immediate cancel, and SHA-256 atomic replace.
pub async fn verified_resumable_download(
    url: &str,
    dest_path: &Path,
    partial_path: &Path,
    expected_sha256: &str,
    proxy_url: Option<&str>,
    direct_mode: bool,
    cancel: &AtomicBool,
) -> Result<DownloadReceipt, OrchestrationError> {
    use futures::StreamExt;
    use tokio::io::AsyncWriteExt;

    let mut builder = reqwest::Client::builder().timeout(std::time::Duration::from_secs(20));
    if direct_mode {
        builder = builder.no_proxy();
    } else if let Some(p) = proxy_url {
        let proxy = reqwest::Proxy::all(p).map_err(|_| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidProxy")
        })?;
        builder = builder.proxy(proxy);
    }
    let client = builder.build().map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.httpClientBuild",
        )
    })?;

    let existing_len = std::fs::metadata(partial_path)
        .map(|m| m.len())
        .unwrap_or(0);
    let mut req = client.get(url);
    if existing_len > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={existing_len}-"));
    }
    let resp = req.send().await.map_err(|e| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            true,
            "orch.error.downloadProxyOrNetFailed",
        )
        .with_details(json!({ "reason": e.to_string(), "directFallbackUsed": false }))
    })?;

    let (restarted, resumed_from) =
        if existing_len > 0 && resp.status() == reqwest::StatusCode::PARTIAL_CONTENT {
            let cr = resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if !cr.starts_with(&format!("bytes {existing_len}-")) {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    true,
                    "orch.error.invalidContentRange",
                ));
            }
            (false, existing_len)
        } else if resp.status().is_success() {
            (existing_len > 0, 0)
        } else {
            return Err(OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                true,
                "orch.error.downloadHttpStatus",
            ));
        };

    let mut file = if resumed_from > 0 {
        tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(partial_path)
            .await
    } else {
        tokio::fs::File::create(partial_path).await
    }
    .map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.partialFileOpen",
        )
    })?;

    let mut stream = resp.bytes_stream();
    let mut received = resumed_from;
    while let Some(chunk_res) = stream.next().await {
        if cancel.load(Ordering::Acquire) {
            drop(file);
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.downloadCancelled",
            ));
        }
        let chunk = chunk_res.map_err(|_| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                true,
                "orch.error.downloadStreamErr",
            )
        })?;
        file.write_all(&chunk).await.map_err(|_| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.partialWriteErr",
            )
        })?;
        received += chunk.len() as u64;
    }
    file.flush().await.ok();
    drop(file);

    let full_bytes = std::fs::read(partial_path).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.checksumReadErr",
        )
    })?;
    let actual_sha = hex::encode(Sha256::digest(&full_bytes));
    if actual_sha != expected_sha256 {
        let _ = std::fs::remove_file(partial_path);
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.checksumMismatch",
        ));
    }
    std::fs::rename(partial_path, dest_path).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.atomicReplaceFailed",
        )
    })?;
    Ok(DownloadReceipt {
        bytes_received: received,
        resumed_from_bytes: resumed_from,
        restarted_from_zero: restarted,
        sha256_hex: actual_sha,
        direct_fallback_used: false,
    })
}
