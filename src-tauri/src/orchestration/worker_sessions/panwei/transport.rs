//! One exclusive vendor-protocol connection, no pool, retries or fallback.
//! A separate TLS connection can send only the original backend cancel token.
use super::{
    Failure, Field, Observation, Projection, Review, Scope, Target, approved, catalog, tls::Trust,
};
use Failure::{Cancelled, Failed, Permissions, Revoked, Unconfirmed};
use std::{sync::Arc, time::Duration};
use tokio::{
    task::JoinHandle,
    time::{Instant, timeout},
};
use tokio_opengauss::{
    CancelToken, Client, Config, IsolationLevel, Row, Transaction,
    config::{ChannelBinding, SslMode},
    error::SqlState,
    types::ToSql,
};
use tokio_util::sync::CancellationToken;
type Result<T> = std::result::Result<T, Failure>;

const OPTIONS: &str =
    "-c default_transaction_read_only=on -c statement_timeout=3000 -c search_path=pg_catalog";
fn settings(t: &Target, password: &str) -> Config {
    let mut config = Config::new();
    config
        .user(&t.principal)
        .dbname(&t.database)
        .password(password)
        .application_name("taomni-worker-pw-columns")
        .options(OPTIONS)
        .ssl_mode(SslMode::Require)
        // Native openGauss SHA authentication is not SASL-PLUS. Always
        // enforce CA + hostname + leaf, including after protocol startup.
        .channel_binding(ChannelBinding::Prefer);
    config
}

pub(super) fn current(review: &Review) -> Result<()> {
    if review.access.scope != Scope::PanweiColumns {
        return Err(Revoked);
    }
    review.check().map_err(|_| Revoked)?;
    let owner = review.owner.upgrade().ok_or(Revoked)?;
    let active = owner
        .worker_sessions
        .find(&review.access.dispatch)
        .map_err(|_| Revoked)?
        .ok_or(Revoked)?;
    if !std::ptr::eq(review, active.approval.as_ref())
        || active.stop.is_cancelled()
        || super::super::now_ms() >= active.expires
    {
        return Err(Revoked);
    }
    let store = owner.store_guard().map_err(|_| Revoked)?;
    active
        .verify_bound_receipt(&store, false)
        .map_err(|_| Revoked)
}

struct Driver(JoinHandle<bool>);
impl Drop for Driver {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn connect(review: &Arc<Review>) -> Result<(Client, Trust, Driver)> {
    current(review)?;
    let remote = review.remote()?;
    let t = &remote.source.target;
    let tls = Trust::load(t)?;
    let socket = remote.route.connect(t).await.map_err(|_| Failure::Route)?;
    current(review)?;
    let config = {
        let _guard = review.gate.lock().map_err(|_| Revoked)?;
        let secret = remote.source.credential().map_err(|_| Revoked)?;
        settings(t, &secret)
    };
    current(review)?;
    let (client, mut connection) = config
        .connect_raw(socket, tls.login(review))
        .await
        .map_err(|_| Failed)?;
    drop(config);
    let driver = Driver(tokio::spawn(async move {
        loop {
            match std::future::poll_fn(|cx| connection.poll_message(cx)).await {
                Some(Ok(_)) => continue,
                Some(Err(_)) => return false,
                None => return true,
            }
        }
    }));
    Ok((client, tls, driver))
}

pub(super) struct Session<'a> {
    review: &'a Review,
    trust: &'a Trust,
    stop: &'a CancellationToken,
}

fn cancelled(sent: bool, code: Option<&SqlState>, elapsed: Duration) -> Failure {
    // SQLSTATE 57014 is also used for statement_timeout. Do not attribute
    // a late response at the server timeout boundary to the user's request.
    if sent && code == Some(&SqlState::QUERY_CANCELED) && elapsed < Duration::from_millis(2750) {
        Cancelled
    } else {
        Unconfirmed
    }
}

impl Session<'_> {
    async fn cancel(&self, token: &CancelToken) -> Result<()> {
        let remote = self.review.remote()?;
        let socket = remote
            .route
            .connect(&remote.source.target)
            .await
            .map_err(|_| Unconfirmed)?;
        token
            .cancel_query_raw(socket, self.trust.cancellation())
            .await
            .map_err(|_| Unconfirmed)
    }

    pub(super) async fn query(
        &self,
        tx: &Transaction<'_>,
        sql: &'static str,
        params: &[&(dyn ToSql + Sync)],
    ) -> Result<Vec<Row>> {
        current(self.review)?;
        if self.stop.is_cancelled() {
            return Err(Revoked);
        }
        let started = Instant::now();
        let cancel = tx.cancel_token();
        let statement = tx.query(sql, params);
        tokio::pin!(statement);
        tokio::select! {
            biased;
            _=self.stop.cancelled()=>{},
            result=&mut statement=>return result.map_err(|_|Failed),
            _=tokio::time::sleep(Duration::from_secs(4))=>{},
        }
        let sent = matches!(
            timeout(Duration::from_secs(2), self.cancel(&cancel)).await,
            Ok(Ok(()))
        );
        match timeout(Duration::from_secs(2), statement).await {
            Ok(Err(error)) => Err(cancelled(sent, error.code(), started.elapsed())),
            Ok(Ok(_)) => Err(Revoked),
            _ => Err(Unconfirmed),
        }
    }

    async fn inspect(&self, client: &mut Client, #[cfg(test)] delay: bool) -> Result<Vec<Field>> {
        current(self.review)?;
        let t = &self.review.remote()?.source.target;
        let tx = timeout(
            Duration::from_secs(3),
            client
                .build_transaction()
                .read_only(true)
                .isolation_level(IsolationLevel::ReadCommitted)
                .start(),
        )
        .await
        .map_err(|_| Unconfirmed)?
        .map_err(|_| Failed)?;
        let result = async {
            let fields = catalog::snapshot(self, &tx, t).await?;
            // Compiled only into the vendor's disposable hosted test.
            #[cfg(test)]
            if delay {
                let wait = self.query(&tx, "SELECT 1 FROM pg_catalog.pg_sleep(8)", &[]);
                let trigger = async {
                    tokio::time::sleep(Duration::from_millis(450)).await;
                    self.stop.cancel();
                };
                let (observed, ()) = tokio::join!(wait, trigger);
                observed?;
                return Err(Unconfirmed);
            }
            Ok(fields)
        }
        .await;
        if !matches!(
            timeout(Duration::from_secs(2), tx.rollback()).await,
            Ok(Ok(()))
        ) {
            return Err(Unconfirmed);
        }
        result
    }
}

fn reconcile(
    ticket: &str,
    target: &Target,
    first: Vec<Field>,
    second: Vec<Field>,
) -> Result<Projection> {
    if first != second {
        return Err(Permissions);
    }
    Observation::checked(ticket, target, first).map(Projection::PanweiColumns)
}

async fn run(
    review: Arc<Review>,
    stop: CancellationToken,
    #[cfg(test)] delay: bool,
) -> Result<Projection> {
    let (mut client, trust, mut driver) = tokio::select! {
        biased;
        _=stop.cancelled()=>return Err(Revoked),
        result=timeout(Duration::from_secs(8),connect(&review))=>result.map_err(|_|Unconfirmed)??,
    };
    let session = Session {
        review: &review,
        trust: &trust,
        stop: &stop,
    };
    let result = async {
        let first = session
            .inspect(
                &mut client,
                #[cfg(test)]
                delay,
            )
            .await?;
        let second = session
            .inspect(
                &mut client,
                #[cfg(test)]
                false,
            )
            .await?;
        current(&review)?;
        reconcile(
            &review.token,
            &review.remote()?.source.target,
            first,
            second,
        )
    }
    .await;
    drop(client);
    if !matches!(
        timeout(Duration::from_secs(2), &mut driver.0).await,
        Ok(Ok(true))
    ) {
        return Err(Unconfirmed);
    }
    if result.is_ok() {
        if stop.is_cancelled() {
            return Err(Revoked);
        }
        current(&review)?;
    }
    result
}

pub(in super::super) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> Result<Projection> {
    approved(&review.remote()?.source.target)?;
    run(
        review,
        stop,
        #[cfg(test)]
        false,
    )
    .await
}

#[cfg(test)]
pub(in super::super) async fn cancel_probe(
    review: Arc<Review>,
    stop: CancellationToken,
) -> Result<Projection> {
    run(review, stop, true).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r1076_vendor_session_forces_tls_read_only_and_no_driver_host_candidates() {
        let target: Target = serde_json::from_value(super::super::example()).unwrap();
        let config = settings(&target, "fixture");
        assert_eq!(config.get_ssl_mode(), SslMode::Require);
        assert!(config.get_hosts().is_empty() && config.get_ports().is_empty());
        assert_eq!(config.get_options(), Some(OPTIONS));
        assert_eq!(config.get_dbname(), Some("geometry"));
        assert_eq!(config.get_user(), Some("pw_reader"));
    }

    #[test]
    fn r1076_cancel_requires_original_terminal_error_before_statement_timeout() {
        let early = Duration::from_secs(1);
        assert_eq!(
            cancelled(true, Some(&SqlState::QUERY_CANCELED), early),
            Cancelled
        );
        assert_eq!(
            cancelled(false, Some(&SqlState::QUERY_CANCELED), early),
            Unconfirmed
        );
        assert_eq!(
            cancelled(
                true,
                Some(&SqlState::QUERY_CANCELED),
                Duration::from_millis(2750)
            ),
            Unconfirmed
        );
        assert_eq!(
            cancelled(true, Some(&SqlState::INSUFFICIENT_PRIVILEGE), early),
            Unconfirmed
        );
        assert_eq!(cancelled(true, None, early), Unconfirmed);
    }

    #[test]
    fn r1076_discard_both_views_on_moved_retyped_or_changed_nullable_column() {
        let t: Target = serde_json::from_value(super::super::example()).unwrap();
        let fields = vec![
            Field {
                name: "name".into(),
                number: 1,
                type_oid: 25,
                nullable: true,
            },
            Field {
                name: "shape_id".into(),
                number: 2,
                type_oid: 23,
                nullable: false,
            },
        ];
        assert!(reconcile("ticket", &t, fields.clone(), fields.clone()).is_ok());
        for kind in 0..6 {
            let mut changed = fields.clone();
            match kind {
                0 => changed.reverse(),
                1 => changed[0].type_oid = 1043,
                2 => changed[1].nullable = true,
                3 => changed[1].number = 4,
                4 => changed[0].name = "rename".to_owned(),
                _ => changed.clear(),
            }
            assert!(matches!(
                reconcile("ticket", &t, fields.clone(), changed),
                Err(Permissions)
            ));
        }
    }
}
