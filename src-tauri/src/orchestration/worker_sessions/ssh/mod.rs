//! One non-interactive worker connection. No SSH agents, interactive
//! fallbacks, unrestricted forwards or user-supplied commands. Equality
//! results and public release metadata have separate one-time grants.
use super::{Failure, Projection, Review, Scope, catalog, unavailable};
use Failure::*;
use russh::{
    Channel, ChannelMsg, client,
    keys::{PublicKeyOrCertificate, ssh_key::HashAlg},
};
use std::{
    net::Shutdown,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

#[cfg(target_os = "linux")]
mod challenge;
pub(super) mod comparison;
mod pin;
#[cfg(target_os = "linux")]
pub(super) mod public_text;
#[cfg(target_os = "linux")]
mod release;
#[cfg(target_os = "linux")]
pub(super) use release::Release;
#[cfg(all(test, target_os = "linux"))]
pub(super) use release::sample;
#[cfg(target_os = "linux")]
mod ready;
mod revision;
mod sftp;
pub(super) mod tree;
mod trust;
pub(super) use pin::Pin;
pub(super) use trust::Trust;
#[cfg(test)]
pub(super) mod tests;

type Result<T> = std::result::Result<T, Failure>;
type SessionChannel = Channel<client::Msg>;
const CONFIG: &str = "TAOMNI_ORCH_SSH_CATALOG";

#[cfg(test)]
thread_local! {
    pub(super) static CATALOG:std::cell::RefCell<Option<String>>=const{std::cell::RefCell::new(None)};
}

pub(super) fn configured() -> super::Result<Vec<catalog::Target>> {
    #[cfg(test)]
    if let Some(raw) = CATALOG.with(|s| s.borrow().clone()) {
        return catalog::parse(&raw);
    }
    catalog::parse(&std::env::var(CONFIG).map_err(|_| unavailable())?)
}

struct Host {
    expected: String,
    checked: Arc<AtomicBool>,
    review: Arc<Review>,
}

impl client::Handler for Host {
    type Error = russh::Error;

    fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> impl std::future::Future<Output = std::result::Result<bool, Self::Error>> + Send {
        // A certificate is a different trust model. Do not silently replace
        // this direct host key check by testing a certificate's public key.
        let matched = matches!(key,PublicKeyOrCertificate::PublicKey{key,..} if key.fingerprint(HashAlg::Sha256).to_string()==self.expected);
        self.checked.store(matched, Ordering::Release);
        let review = self.review.clone();
        async move {
            if !matched {
                let _ = tokio::task::spawn_blocking(move || {
                    if let Some(trust) = review.resource.trust() {
                        trust.mismatch(&review);
                    }
                })
                .await;
            }
            Ok(matched)
        }
    }
}

// russh and SFTP each run background tasks. Dropping the exchange must
// stop network I/O even if the library still owns a cloned handle.
struct Socket(std::net::TcpStream);
impl Drop for Socket {
    fn drop(&mut self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

async fn accepted(channel: &mut SessionChannel) -> Result<()> {
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Success) => return Ok(()),
            Some(ChannelMsg::WindowAdjusted { .. }) => continue,
            Some(ChannelMsg::Failure) => return Err(Permissions),
            _ => return Err(Unconfirmed),
        }
    }
}

// The live dispatch, original approval, durable operation and its matching
// audit must still refer to the same in-flight read at each network boundary.
pub(super) fn reading_id(review: &Review) -> super::Result<String> {
    let scope = review.access.scope;
    if !(scope.remote_comparison() || scope == Scope::SshTree) {
        return Err(super::denied());
    }
    let owner = review.owner.upgrade().ok_or_else(super::denied)?;
    let op = owner
        .worker_sessions
        .find(&review.access.dispatch)?
        .ok_or_else(super::denied)?;
    if !std::ptr::eq(review, op.approval.as_ref()) || op.stop.is_cancelled() {
        return Err(super::denied());
    }
    review.check()?;
    let store = owner.store_guard()?;
    if op.data.lock().map_err(|_| super::denied())?.is_some() {
        return Err(super::denied());
    }
    op.verify_bound_receipt(&store, false)?;
    Ok(op.id.clone())
}

fn check_exchange(review: &Review) -> Result<()> {
    if review.access.scope == Scope::TunnelHealth {
        review.current_tunnel().map_err(|_| Revoked)
    } else {
        reading_id(review).map(|_| ()).map_err(|_| Revoked)
    }
}

async fn current(review: &Arc<Review>) -> Result<()> {
    let review = review.clone();
    tokio::task::spawn_blocking(move || check_exchange(&review))
        .await
        .map_err(|_| Revoked)?
}

async fn exchange(review: &Arc<Review>) -> Result<Projection> {
    let remote = review.remote()?;
    let target = &remote.source.target;
    let pin = target
        .ssh
        .as_ref()
        .filter(|p| p.valid(target.engine))
        .ok_or(Revoked)?;
    current(review).await?;
    let std_stream = remote
        .route
        .connect(target)
        .await
        .map_err(|_| Route)?
        .into_std()
        .map_err(|_| Route)?;
    let _socket = Socket(std_stream.try_clone().map_err(|_| Route)?);
    let stream = tokio::net::TcpStream::from_std(std_stream).map_err(|_| Route)?;
    let checked = Arc::new(AtomicBool::new(false));
    let host = Host {
        expected: pin.host_key_sha256.clone(),
        review: review.clone(),
        checked: checked.clone(),
    };
    let config = Arc::new(client::Config {
        inactivity_timeout: Some(Duration::from_secs(
            if review.access.scope == Scope::TunnelHealth {
                31
            } else if pin.authenticator.is_some() {
                45
            } else {
                8
            },
        )),
        channel_buffer_size: 8,
        window_size: 256 * 1024,
        ..Default::default()
    });
    let mut session = client::connect_stream(config, stream, host)
        .await
        .map_err(|_| Permissions)?;
    if !checked.load(Ordering::Acquire) {
        return Err(Permissions);
    }
    let active = review.clone();
    let mut secret = tokio::task::spawn_blocking(move || {
        check_exchange(&active)?;
        active.remote()?.source.credential().map_err(|_| Revoked)
    })
    .await
    .map_err(|_| Revoked)??;
    current(review).await?;
    if !checked.load(Ordering::Acquire) {
        return Err(Revoked);
    }
    let auth = session
        .authenticate_password(target.principal.clone(), std::mem::take(&mut *secret))
        .await
        .map_err(|_| Permissions)?;
    if pin.authenticator.is_some() {
        #[cfg(target_os = "linux")]
        challenge::complete(&mut session, review, &checked, auth).await?;
        #[cfg(not(target_os = "linux"))]
        return Err(Permissions);
    } else if !auth.success() {
        return Err(Permissions);
    }
    current(review).await?;
    if !checked.load(Ordering::Acquire) {
        return Err(Revoked);
    }
    if review.access.scope == Scope::TunnelHealth {
        #[cfg(target_os = "linux")]
        return ready::listen(review, &session, &checked).await;
        #[cfg(not(target_os = "linux"))]
        return Err(Revoked);
    }
    let channel = session
        .channel_open_session()
        .await
        .map_err(|_| Permissions)?;
    current(review).await?;
    if !checked.load(Ordering::Acquire) {
        return Err(Revoked);
    }
    let output = match review.access.scope {
        Scope::SshRevision => revision::compare(channel, pin, review).await?,
        Scope::SshTree => tree::compare(channel, pin, review).await?,
        Scope::SftpVerify => sftp::compare(channel, pin, review).await?,
        #[cfg(target_os = "linux")]
        Scope::SftpRelease => release::read(channel, pin, review).await?,
        #[cfg(target_os = "linux")]
        Scope::SftpPublicText => public_text::read(channel, pin, review).await?,
        _ => return Err(Revoked),
    };
    if !checked.load(Ordering::Acquire) {
        return Err(Revoked);
    }
    current(review).await?;
    Ok(output)
}

pub(super) async fn read(review: Arc<Review>, stop: CancellationToken) -> Result<Projection> {
    if stop.is_cancelled() {
        return Err(Cancelled);
    }
    if review.access.scope == Scope::TunnelHealth {
        #[cfg(target_os = "linux")]
        return ready::run(review, stop).await;
        #[cfg(not(target_os = "linux"))]
        return Err(Revoked);
    }
    let seconds = if review.remote()?.source.target.authenticator_id().is_some() {
        60
    } else {
        30
    };
    tokio::select! {
        biased;
        _=stop.cancelled()=>Err(Unconfirmed),
        outcome=tokio::time::timeout(Duration::from_secs(seconds),exchange(&review))=>outcome.map_err(|_|Unconfirmed)?,
    }
}
