//! Product-specific request, response and TLS pins. Lease and cancellation
//! checks are shared across one-shot reader services.
use super::super::{
    reader_http::{self, Service},
    verified_http::Endpoint,
};
use super::{Failure, Projection, Review, Scope, approved, protocol};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
type Result<T> = std::result::Result<T, Failure>;

fn service(review: &Review) -> Result<Service<'_>> {
    let pin = approved(&review.remote()?.source.target)?;
    Ok(Service {
        scope: Scope::OracleColumns,
        endpoint: Endpoint {
            ca_env: "TAOMNI_ORCH_ORACLE_CA_PEM",
            root: &pin.root_sha256,
            leaf: &pin.certificate_sha256,
        },
        request: protocol::request,
        headers: protocol::headers,
        finish: |t, r, id, length, body| {
            protocol::result(t, r, id, length, body).map(Projection::OracleColumns)
        },
    })
}
pub(in crate::orchestration::worker_sessions) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> Result<Projection> {
    reader_http::run(
        service(&review)?,
        &review,
        &stop,
        #[cfg(test)]
        None,
    )
    .await
}

#[cfg(test)]
pub(in crate::orchestration::worker_sessions) async fn cancel_probe(
    review: &Review,
    stop: &CancellationToken,
    notify: tokio::sync::oneshot::Sender<()>,
) -> Result<()> {
    reader_http::run(service(review)?, review, stop, Some(notify))
        .await
        .map(|_| ())
}
