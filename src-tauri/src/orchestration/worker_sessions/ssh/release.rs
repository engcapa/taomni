//! One operator-published release.txt in a dedicated read-only SFTP root.
//! SFTP v3 has no stable inode/ACL attestation. The projection identifies
//! only the exact bytes in this verified snapshot, never a future remote file.
use super::{
    super::{Engine, Failure, Projection, Review, Scope, catalog::Target},
    Pin, SessionChannel, current, sftp,
};
use crate::orchestration::worker_sessions as sessions;
use Failure::{Failed, Permissions, Revoked, Unconfirmed};
use russh_sftp::client::{SftpSession, fs::Metadata};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt};
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, Failure>;
const PATH: &str = "/release.txt";

#[derive(PartialEq, Eq, Debug)]
pub(super) struct Stamp {
    root_size: u64,
    pub(super) file_size: u64,
    root_time: u32,
    pub(super) file_time: u32,
}

pub(super) fn file(meta: &Metadata, pin: &Pin) -> Result<(u64, u32)> {
    let expected = pin
        .public_release
        .as_ref()
        .or(pin.public_text.as_ref())
        .ok_or(Revoked)?;
    if !meta.is_regular()
        || meta.is_symlink()
        || meta.permissions != Some(0o100444)
        || meta.uid != Some(0)
        || meta.gid != Some(0)
    {
        return Err(Permissions);
    }
    let size = meta.size.ok_or(Failed)?;
    let modified = meta.mtime.ok_or(Revoked)?;
    if modified != expected.file_modified_seconds {
        return Err(Revoked);
    }
    if Some(size) != pin.bytes {
        return Err(Failed);
    }
    Ok((size, modified))
}

pub(super) fn stamp(root: &Metadata, entry: &Metadata, pin: &Pin) -> Result<Stamp> {
    if !pin.valid(Engine::Sftp) {
        return Err(Revoked);
    }
    let expected = pin
        .public_release
        .as_ref()
        .or(pin.public_text.as_ref())
        .ok_or(Revoked)?;
    if !root.is_dir()
        || root.is_symlink()
        || root.uid != Some(0)
        || root.gid != Some(0)
        || root.permissions != Some(0o40555)
    {
        return Err(Permissions);
    }
    let root_time = root.mtime.ok_or(Revoked)?;
    if root_time != expected.root_modified_seconds {
        return Err(Revoked);
    }
    let (file_size, file_time) = file(entry, pin)?;
    Ok(Stamp {
        root_size: root.size.ok_or(Failed)?,
        file_size,
        root_time,
        file_time,
    })
}

pub(super) async fn inspect(session: &SftpSession, pin: &Pin) -> Result<Stamp> {
    let expected = match (&pin.public_release, &pin.public_text) {
        (Some(_), None) => PATH,
        (None, Some(_)) => super::public_text::PATH,
        _ => return Err(Revoked),
    };
    for path in ["/", expected] {
        let resolved = session.canonicalize(path).await.map_err(|_| Permissions)?;
        if resolved.as_bytes() != path.as_bytes() {
            return Err(Permissions);
        }
    }
    let root = session
        .symlink_metadata("/")
        .await
        .map_err(|_| Permissions)?;
    let entry = session
        .symlink_metadata(expected)
        .await
        .map_err(|_| Permissions)?;
    stamp(&root, &entry, pin)
}

// Only bounded numbers and literal choices survive the projection. Avoid
// retaining any raw content, including unknown or mistyped fields.
struct Values {
    version: [u16; 3],
    channel: &'static str,
    status: &'static str,
}

fn component(text: &str) -> Result<u16> {
    if !(1..=4).contains(&text.len())
        || !text.bytes().all(|b| b.is_ascii_digit())
        || text.len() > 1 && text.starts_with('0')
    {
        return Err(Failed);
    }
    text.parse().map_err(|_| Failed)
}

fn parse(raw: &[u8]) -> Result<Values> {
    let text = std::str::from_utf8(raw).map_err(|_| Failed)?;
    let mut lines = text.split('\n');
    let version = lines
        .next()
        .and_then(|v| v.strip_prefix("version="))
        .ok_or(Failed)?;
    let mut parts = version.split('.');
    let version = [
        component(parts.next().ok_or(Failed)?)?,
        component(parts.next().ok_or(Failed)?)?,
        component(parts.next().ok_or(Failed)?)?,
    ];
    if parts.next().is_some() {
        return Err(Failed);
    }
    let channel = match lines.next() {
        Some("channel=stable") => "stable",
        Some("channel=beta") => "beta",
        Some("channel=preview") => "preview",
        _ => return Err(Failed),
    };
    let status = match lines.next() {
        Some("status=ready") => "ready",
        Some("status=paused") => "paused",
        Some("status=retired") => "retired",
        _ => return Err(Failed),
    };
    if lines.next() != Some("") || lines.next().is_some() {
        return Err(Failed);
    }
    Ok(Values {
        version,
        channel,
        status,
    })
}

async fn consume(reader: &mut (impl AsyncRead + Unpin), pin: &Pin) -> Result<Values> {
    if pin.public_release.is_none() || !pin.valid(Engine::Sftp) {
        return Err(Revoked);
    }
    let len = pin.bytes.ok_or(Revoked)?;
    let raw_hash = pin.file_sha256.as_deref().ok_or(Revoked)?;
    // Keep one extra byte to distinguish exact EOF from an appended payload.
    // Fixed storage avoids moving partial data through growing allocations.
    let mut bytes = Zeroizing::new([0u8; 55]);
    let limit = len as usize;
    let mut used = 0;
    loop {
        let part = reader
            .read(&mut bytes[used..=limit])
            .await
            .map_err(|_| Unconfirmed)?;
        if part == 0 {
            break;
        }
        used += part;
        if used > limit {
            return Err(Failed);
        }
    }
    let content = &bytes[..used];
    if used != limit || hex::encode(Sha256::digest(content)) != raw_hash {
        return Err(Failed);
    }
    parse(content)
}

pub(in crate::orchestration::worker_sessions) struct Release {
    approval: String,
    target: String,
    dispatch: String,
    values: Values,
}

impl Release {
    fn bind(review: &Review, values: Values) -> Result<Projection> {
        if review.access.scope != Scope::SftpRelease
            || review.resource.scope() != Scope::SftpRelease
        {
            return Err(Revoked);
        }
        Ok(Projection::Release(Self {
            approval: review.token.clone(),
            dispatch: review.access.dispatch.clone(),
            target: review.resource.digest(),
            values,
        }))
    }

    pub(in crate::orchestration::worker_sessions) fn belongs_to(&self, review: &Review) -> bool {
        review.access.scope == Scope::SftpRelease
            && self.approval == review.token
            && self.dispatch == review.access.dispatch
            && self.target == review.resource.digest()
    }

    pub(in crate::orchestration::worker_sessions) fn response(
        &self,
        target: &Target,
        id: &str,
    ) -> sessions::Result<Value> {
        if self.target != target.digest()
            || target.scope() != Scope::SftpRelease
            || !target
                .ssh
                .as_ref()
                .is_some_and(|pin| pin.valid(Engine::Sftp))
        {
            return Err(sessions::denied());
        }
        let [major, minor, patch] = self.values.version;
        Ok(json!({"operationId":id,"action":target.scope().action(),
            "version":format!("{major}.{minor}.{patch}"),"channel":self.values.channel,"status":self.values.status}))
    }
}

pub(super) async fn read(
    channel: SessionChannel,
    pin: &Pin,
    review: &Arc<Review>,
) -> Result<Projection> {
    if review.access.scope != Scope::SftpRelease
        || !pin.valid(Engine::Sftp)
        || pin.public_release.is_none()
        || review.remote()?.source.target.ssh.as_ref() != Some(pin)
    {
        return Err(Revoked);
    }
    let session = sftp::open(channel).await?;
    let before = inspect(&session, pin).await?;
    current(review).await?;
    let mut handle = session.open(PATH).await.map_err(|_| Permissions)?;
    let expected = (before.file_size, before.file_time);
    if file(&handle.metadata().await.map_err(|_| Unconfirmed)?, pin)? != expected {
        return Err(Revoked);
    }
    let content = consume(&mut handle, pin).await?;
    current(review).await?;
    if file(&handle.metadata().await.map_err(|_| Unconfirmed)?, pin)? != expected
        || inspect(&session, pin).await? != before
    {
        return Err(Revoked);
    }
    handle.close().await.map_err(|_| Unconfirmed)?;
    session.close().await.map_err(|_| Unconfirmed)?;
    current(review).await?;
    Release::bind(review, content)
}

#[cfg(test)]
pub(in crate::orchestration::worker_sessions) async fn sample(
    review: &Review,
    mut text: &[u8],
) -> Result<Projection> {
    let pin = review.remote()?.source.target.ssh.as_ref().ok_or(Revoked)?;
    Release::bind(review, consume(&mut text, pin).await?)
}

#[cfg(test)]
#[path = "release_tests.rs"]
mod tests;
