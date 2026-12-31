//! Standalone Redis, default DB only, explicit reviewed keys. Never
//! enumerate the database or return arbitrary values, errors or server info.
use super::{
    Failure, Projection, Review,
    catalog::{RedisProjection, Target},
};
use Failure::*;
use native_tls::Protocol;
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio_native_tls::TlsStream;
use tokio_util::sync::CancellationToken;

mod counters;
mod hash_flags;
#[path = "hash_receipt.rs"]
mod receipt;
pub(super) mod scores;
mod set_members;
pub(super) use counters::Counters;
#[cfg(all(test, target_os = "linux"))]
pub(super) use counters::sample;
pub(super) use hash_flags::authorization as hash_approval;
pub(super) use hash_flags::{HashFlags, HashSpec, dedicated, hash_scope, public_hash};
#[cfg(all(test, target_os = "linux"))]
pub(super) use hash_flags::{conflict, sample_hash};
use receipt::current;
pub(super) use set_members::authorization as set_approval;
pub(super) use set_members::{SetMembers, SetSpec, dedicated_set, public_set, set_scope};
#[cfg(all(test, target_os = "linux"))]
pub(super) use set_members::{sample_set, set_conflict};
mod permissions;
mod wire;
use wire::{Scalar, exchange};
type Result<T> = std::result::Result<T, Failure>;
type Connection = BufReader<TlsStream<tokio::net::TcpStream>>;

fn boolean(bytes: &[u8]) -> Result<bool> {
    match bytes {
        b"true" => Ok(true),
        b"false" => Ok(false),
        _ => Err(Failed),
    }
}

fn tls(t: &Target) -> Result<tokio_native_tls::TlsConnector> {
    let pin = t.redis.as_ref().ok_or(Failed)?;
    let mut builder = native_tls::TlsConnector::builder();
    builder.min_protocol_version(Some(Protocol::Tlsv12));
    if matches!(
        pin.projection,
        RedisProjection::HashFlags | RedisProjection::SetMembers | RedisProjection::PublicScores
    ) {
        if pin.root_sha256.is_none() {
            return Err(Failed);
        }
        builder.disable_built_in_roots(true);
    }
    if let Some(expected) = &pin.root_sha256 {
        let pem = std::env::var("TAOMNI_ORCH_REDIS_CA_PEM").map_err(|_| Failed)?;
        if pem.len() > 32 * 1024
            || !pem.starts_with("-----BEGIN CERTIFICATE-----")
            || !pem.trim_end().ends_with("-----END CERTIFICATE-----")
            || pem.matches("-----BEGIN").count() != 1
            || hex::encode(Sha256::digest(pem.as_bytes())) != *expected
        {
            return Err(Failed);
        }
        builder.add_root_certificate(
            native_tls::Certificate::from_pem(pem.as_bytes()).map_err(|_| Failed)?,
        );
    }
    Ok(tokio_native_tls::TlsConnector::from(
        builder.build().map_err(|_| Failed)?,
    ))
}

fn live(review: &Review) -> Result<()> {
    if review.access.scope.reviewed_redis() {
        current(review)
    } else {
        review.check().map_err(|_| Revoked)
    }
}

async fn connect(review: &Review) -> Result<Connection> {
    let target = &review.remote()?.source.target;
    let ssl = tls(target)?;
    live(review)?;
    let stream = review
        .remote()?
        .route
        .connect(target)
        .await
        .map_err(|_| Route)?;
    let mut socket = BufReader::new(
        ssl.connect(&target.host, stream)
            .await
            .map_err(|_| Failed)?,
    );
    let password = {
        let _gate = review.gate.lock().map_err(|_| Revoked)?;
        review.remote()?.source.credential().map_err(|_| Revoked)?
    };
    live(review)?;
    let response = exchange(
        &mut socket,
        &["AUTH", &target.principal, password.as_str()],
        0,
    )
    .await?;
    drop(password);
    if !matches!(response, Scalar::Ok) {
        return Err(Failed);
    }
    Ok(socket)
}

async fn inspect(review: &Review) -> Result<Projection> {
    let mut socket = connect(review).await?;
    let pin = review
        .remote()?
        .source
        .target
        .redis
        .as_ref()
        .ok_or(Failed)?;
    permissions::check(&mut socket, review).await?;
    let data = match pin.projection {
        RedisProjection::Keys => {
            let mut present = Vec::new();
            for (index, key) in pin.keys.iter().enumerate() {
                review.check().map_err(|_| Revoked)?;
                let Scalar::Exists(found) = exchange(&mut socket, &["EXISTS", key], 0).await?
                else {
                    return Err(Failed);
                };
                if found {
                    present.push(index)
                }
            }
            Projection::Keys(present)
        }
        RedisProjection::Counters => counters::read(&mut socket, review).await?,
        RedisProjection::HashFlags => hash_flags::read(&mut socket, review).await?,
        RedisProjection::SetMembers => set_members::read(&mut socket, review).await?,
        RedisProjection::PublicScores => scores::read(&mut socket, review).await?,
        RedisProjection::Boolean => {
            let [key] = pin.keys.as_slice() else {
                return Err(Failed);
            };
            let Scalar::Bulk(bytes) =
                exchange(&mut socket, &["GETRANGE", key, "0", "5"], 6).await?
            else {
                return Err(Failed);
            };
            Projection::Flag(boolean(&bytes)?)
        }
    };
    permissions::check(&mut socket, review).await?;
    socket.shutdown().await.map_err(|_| Unconfirmed)?;
    drop(socket);
    Ok(data)
}

pub(super) async fn read(review: Arc<Review>, stop: CancellationToken) -> Result<Projection> {
    if stop.is_cancelled() {
        return Err(Revoked);
    }
    // These scalar commands have no server-side cancellation receipt. Drop
    // the connection and preserve uncertainty if a request was in flight.
    tokio::select! {
        biased;
        _=stop.cancelled()=>Err(Unconfirmed),
        outcome=tokio::time::timeout(Duration::from_secs(20),inspect(&review))=>outcome.map_err(|_|Unconfirmed)?,
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) fn entry(flag: bool) -> serde_json::Value {
    tests::entry(flag)
}
