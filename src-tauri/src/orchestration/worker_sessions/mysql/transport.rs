//! Route raw MySQL traffic through the desktop-selected transport. SQLx
//! verifies the original endpoint, including for explicit direct routing.
//! The short-lived Unix socket accepts only this Core process.
use super::super::mysql_receipt::permit;
use super::{Failure::*, Phase, Result, Review, admission};
use sqlx_core::connection::{ConnectOptions, Connection};
use sqlx_mysql::{MySqlConnectOptions, MySqlConnection, MySqlSslMode};
use std::{
    future::{Future, poll_fn},
    pin::pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
};
use std::{os::unix::fs::PermissionsExt, path::Path, time::Duration};
use tokio::{net::UnixListener, task::JoinHandle, time::timeout};

struct Relay(JoinHandle<bool>);

impl Drop for Relay {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) struct Channel {
    pub conn: MySqlConnection,
    relay: Relay,
}

fn options(review: &Review, path: &Path, phase: Phase) -> Result<MySqlConnectOptions> {
    let t = &review.remote()?.source.target;
    let mut opts = MySqlConnectOptions::new()
        .username(&t.principal)
        .host(&t.host)
        .port(t.port)
        .database(&t.database)
        .ssl_mode(MySqlSslMode::VerifyIdentity)
        .socket(path)
        .statement_cache_capacity(0)
        .disable_statement_logging();
    if let Some(ca) = super::trusted_root(t)? {
        opts = opts.ssl_ca_from_pem(ca);
    }
    // Reading VaultInner inside a route/database publication guard would
    // invert the locking order. Verify before local acquisition, then
    // re-admit the same decision under all guards before using the value.
    admission::current(review, phase)?;
    let password = review.remote()?.source.credential().map_err(|_| Revoked)?;
    permit(review, phase, || opts.password(&password)).map_err(|_| Revoked)
}

impl Channel {
    pub(super) async fn open(review: &Review, phase: Phase) -> Result<Self> {
        admission::current(review, phase)?;
        let dir = tempfile::Builder::new()
            .prefix(".taomni-mysql-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .map_err(|_| Failed)?;
        crate::orchestration::provider_private::private_directory(dir.path())
            .map_err(|_| Failed)?;
        let path = dir.path().join("stream");
        let listener = UnixListener::bind(&path).map_err(|_| Failed)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .map_err(|_| Failed)?;
        let target = review.remote()?;
        let mut remote =
            admission::pending(review, phase, target.route.connect(&target.source.target))
                .await?
                .map_err(|_| Route)?;
        let opts = options(review, &path, phase)?;
        let owner = review.owner.upgrade().ok_or(Revoked)?;
        let active = owner
            .worker_sessions
            .find(&review.access.dispatch)
            .map_err(|_| Revoked)?
            .ok_or(Revoked)?;
        if !std::ptr::eq(review, active.approval.as_ref()) {
            return Err(Revoked);
        }
        // The relay may be scheduled later than the local SQLx handshake.
        // Guard remote writes too until the server has authenticated the
        // connection. Ordinary cleanup of an established channel is local
        // session lifecycle, not permission to log in again.
        let established = Arc::new(AtomicBool::new(false));
        let passthrough = established.clone();
        let relay = Relay(tokio::spawn(async move {
            let Ok((mut local, _)) = listener.accept().await else {
                return false;
            };
            drop(listener);
            if !local
                .peer_cred()
                .is_ok_and(|cred| cred.pid() == Some(std::process::id() as i32))
            {
                return false;
            }
            let mut copy = pin!(tokio::io::copy_bidirectional(&mut local, &mut remote));
            poll_fn(|cx| {
                if passthrough.load(Ordering::Acquire) {
                    return copy.as_mut().poll(cx).map(|r| r.is_ok());
                }
                match permit(&active.approval, phase, || copy.as_mut().poll(cx)) {
                    Ok(p) => p.map(|r| r.is_ok()),
                    Err(_) => Poll::Ready(false),
                }
            })
            .await
        }));
        let conn = admission::pending(review, phase, opts.connect())
            .await?
            .map_err(|_| Failed)?;
        permit(review, phase, || established.store(true, Ordering::Release))
            .map_err(|_| Revoked)?;
        drop(opts);
        drop(dir);
        Ok(Self { conn, relay })
    }

    pub(super) async fn close(self) -> Result<()> {
        let Self { conn, mut relay } = self;
        timeout(Duration::from_secs(2), async {
            conn.close().await.map_err(|_| Unconfirmed)?;
            if !matches!((&mut relay.0).await, Ok(true)) {
                return Err(Unconfirmed);
            }
            Ok(())
        })
        .await
        .map_err(|_| Unconfirmed)?
    }
}
