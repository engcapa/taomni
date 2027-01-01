//! A single root-owned file in the dedicated user's restricted SFTP root.
//! Require the canonical path and file handle to agree before and after a
//! bounded read. Never deliver the bytes or the observed digest.
use super::*;
use russh_sftp::client::{Config, SftpSession, fs::Metadata};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt};
use zeroize::Zeroizing;

#[derive(PartialEq, Eq, Debug)]
pub(super) struct Stamp {
    bytes: u64,
    group: u32,
    mode: u32,
    modified: u32,
}

fn ownership(meta: &Metadata) -> Result<u32> {
    let mode = meta.permissions.ok_or(Permissions)?;
    if meta.uid != Some(0) || mode & 0o6022 != 0 {
        return Err(Permissions);
    }
    Ok(mode)
}

pub(super) fn stamp(meta: &Metadata) -> Result<Stamp> {
    if !meta.is_regular() || meta.is_symlink() {
        return Err(Permissions);
    }
    Ok(Stamp {
        mode: ownership(meta)?,
        bytes: meta.size.ok_or(Failed)?,
        group: meta.gid.ok_or(Failed)?,
        modified: meta.mtime.ok_or(Failed)?,
    })
}

async fn inspect(session: &SftpSession, path: &str) -> Result<Stamp> {
    for expected in ["/", path] {
        let canonical = session
            .canonicalize(expected)
            .await
            .map_err(|_| Permissions)?;
        if canonical.as_bytes() != expected.as_bytes() {
            return Err(Permissions);
        }
    }
    let root = session
        .symlink_metadata("/")
        .await
        .map_err(|_| Permissions)?;
    if !root.is_dir() || root.is_symlink() {
        return Err(Permissions);
    }
    ownership(&root)?;
    let attrs = session
        .symlink_metadata(path)
        .await
        .map_err(|_| Permissions)?;
    stamp(&attrs)
}

pub(super) async fn verify(
    reader: &mut (impl AsyncRead + Unpin),
    limit: u64,
    expected: &str,
) -> Result<bool> {
    if !(1..=8 * 1024 * 1024).contains(&limit) || expected.len() != 64 || !pin::hex_digest(expected)
    {
        return Err(Revoked);
    }
    let mut hash = Sha256::new();
    let mut seen = 0;
    let mut buffer = Zeroizing::new(vec![0u8; 32768]);
    let mut bounded = reader.take(limit + 1);
    loop {
        let n = bounded.read(&mut buffer).await.map_err(|_| Unconfirmed)?;
        if n == 0 {
            break;
        }
        seen += n as u64;
        if seen > limit {
            return Err(Failed);
        }
        hash.update(&buffer[..n]);
    }
    if seen != limit {
        return Err(Failed);
    }
    Ok(hex::encode(hash.finalize()) == expected)
}

pub(super) async fn open(mut channel: SessionChannel) -> Result<SftpSession> {
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|_| Unconfirmed)?;
    accepted(&mut channel).await?;
    let config = Config {
        max_concurrent_reads: 1,
        max_packet_len: 64 * 1024,
        request_timeout_secs: 6,
        ..Default::default()
    };
    SftpSession::new_with_config(channel.into_stream(), config)
        .await
        .map_err(|_| Unconfirmed)
}

pub(super) async fn compare(
    channel: SessionChannel,
    pin: &Pin,
    review: &Arc<Review>,
) -> Result<Projection> {
    if pin.public_release.is_some()
        || pin.public_text.is_some()
        || !pin.valid(super::super::Engine::Sftp)
    {
        return Err(Revoked);
    }
    let expected = pin.file_sha256.as_deref().ok_or(Revoked)?;
    let bytes = pin.bytes.ok_or(Revoked)?;
    let path = format!("/{}", pin.file_name.as_ref().ok_or(Revoked)?);
    let sftp = open(channel).await?;
    current(review).await?;
    let before = inspect(&sftp, &path).await?;
    current(review).await?;
    let mut file = sftp.open(path.as_str()).await.map_err(|_| Permissions)?;
    if stamp(&file.metadata().await.map_err(|_| Failed)?)? != before {
        return Err(Revoked);
    }
    current(review).await?;
    let matches = before.bytes == bytes && verify(&mut file, bytes, expected).await?;
    current(review).await?;
    if stamp(&file.metadata().await.map_err(|_| Failed)?)? != before
        || inspect(&sftp, &path).await? != before
    {
        return Err(Revoked);
    }
    file.close().await.map_err(|_| Unconfirmed)?;
    sftp.close().await.map_err(|_| Unconfirmed)?;
    comparison::complete(review, Scope::SftpVerify, matches).await
}
