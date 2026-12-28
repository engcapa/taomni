//! Route raw MySQL traffic through the desktop-selected transport. SQLx
//! verifies the original endpoint, including for explicit direct routing.
//! The short-lived Unix socket accepts only this Core process.
use super::{Failure::*, Result, Review};
use sqlx_core::connection::{ConnectOptions, Connection};
use sqlx_mysql::{MySqlConnectOptions, MySqlConnection, MySqlSslMode};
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

fn options(review: &Review, path: &Path) -> Result<MySqlConnectOptions> {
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
    let _guard = review.gate.lock().map_err(|_| Revoked)?;
    let password = review.remote()?.source.credential().map_err(|_| Revoked)?;
    Ok(opts.password(&password))
}

impl Channel {
    pub(super) async fn open(review: &Review) -> Result<Self> {
        review.check().map_err(|_| Revoked)?;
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
        let mut remote = review
            .remote()?
            .route
            .connect(&review.remote()?.source.target)
            .await
            .map_err(|_| Route)?;
        review.check().map_err(|_| Revoked)?;
        let opts = options(review, &path)?;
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
            tokio::io::copy_bidirectional(&mut local, &mut remote)
                .await
                .is_ok()
        }));
        review.check().map_err(|_| Revoked)?;
        let conn = opts.connect().await.map_err(|_| Failed)?;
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
