//! No redirects, cookies, negotiated command or caller-supplied path. The
//! connection runs inside the cancellable operation and is never pooled.
use super::{PATH, Pin, Projection, Review, Target};
use crate::orchestration::worker_sessions::Failure::{self, *};
use axum::body::{Body, to_bytes};
use hyper::{
    HeaderMap, Method, Request, StatusCode, Version,
    client::conn::http1,
    header::{self, HeaderValue},
};
use hyper_util::rt::TokioIo;
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zeroize::Zeroizing;

const MEDIA: &str = "application/vnd.taomni.hbase-flag.v1";
type Result<T> = std::result::Result<T, Failure>;

fn tls(pin: &Pin) -> Result<tokio_native_tls::TlsConnector> {
    let mut builder = native_tls::TlsConnector::builder();
    builder.min_protocol_version(Some(native_tls::Protocol::Tlsv12));
    if let Some(expected) = &pin.root_sha256 {
        let pem = std::env::var("TAOMNI_ORCH_HBASE_CA_PEM").map_err(|_| Failed)?;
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
    builder
        .build()
        .map(tokio_native_tls::TlsConnector::from)
        .map_err(|_| Failed)
}

fn request(t: &Target, pin: &Pin, nonce: &str, token: &str) -> Result<Request<Body>> {
    if !pin.valid(t)
        || !super::hex_pin(nonce, 32)
        || !(43..=128).contains(&token.len())
        || !token
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Err(Revoked);
    }
    let raw = Zeroizing::new(format!("Bearer {token}"));
    let mut auth = HeaderValue::from_str(&raw).map_err(|_| Revoked)?;
    auth.set_sensitive(true);
    Request::builder()
        .method(Method::GET)
        .uri(PATH)
        .header(header::HOST, format!("{}:{}", t.host, t.port))
        .header(header::CONNECTION, "close")
        .header(header::ACCEPT, MEDIA)
        .header(header::ACCEPT_ENCODING, "identity")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::AUTHORIZATION, auth)
        .header("x-taomni-nonce", nonce)
        .header("x-taomni-scope", pin.digest(t))
        .body(Body::empty())
        .map_err(|_| Failed)
}

fn unique(headers: &HeaderMap, name: &str, expected: &str) -> bool {
    let mut values = headers.get_all(name).iter();
    values.next().is_some_and(|v| v == expected) && values.next().is_none()
}

fn response_headers(status: StatusCode, version: Version, headers: &HeaderMap) -> Result<()> {
    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
        return Err(Permissions);
    }
    if status != StatusCode::OK
        || version != Version::HTTP_11
        || !unique(headers, "content-length", "100")
        || !unique(headers, "content-type", MEDIA)
        || !unique(headers, "cache-control", "no-store")
        || [
            "location",
            "content-encoding",
            "content-range",
            "transfer-encoding",
            "trailer",
            "set-cookie",
            "upgrade",
        ]
        .iter()
        .any(|key| headers.contains_key(*key))
    {
        return Err(Failed);
    }
    Ok(())
}

async fn inspect(review: &Review) -> Result<Projection> {
    review.check().map_err(|_| Revoked)?;
    let remote = review.remote()?;
    let t = &remote.source.target;
    let pin = t.hbase.as_ref().filter(|p| p.valid(t)).ok_or(Revoked)?;
    let connector = tls(pin)?;
    let socket = remote.route.connect(t).await.map_err(|_| Route)?;
    let stream = connector
        .connect(&t.host, socket)
        .await
        .map_err(|_| Failed)?;
    let certificate = stream
        .get_ref()
        .peer_certificate()
        .map_err(|_| Failed)?
        .ok_or(Failed)?;
    let actual = hex::encode(Sha256::digest(certificate.to_der().map_err(|_| Failed)?));
    if actual != pin.certificate_sha256 {
        return Err(Permissions);
    }
    review.check().map_err(|_| Revoked)?;
    let (mut sender, connection) = http1::Builder::new()
        .max_headers(24)
        .max_buf_size(16384)
        .handshake::<_, Body>(TokioIo::new(stream))
        .await
        .map_err(|_| Failed)?;
    let nonce = Uuid::new_v4().simple().to_string();
    let request = {
        let _guard = review.gate.lock().map_err(|_| Revoked)?;
        let token = remote.source.credential().map_err(|_| Revoked)?;
        request(t, pin, &nonce, &token)?
    };
    review.check().map_err(|_| Revoked)?;
    let exchange = async {
        let response = sender.send_request(request).await.map_err(|_| Failed)?;
        response_headers(response.status(), response.version(), response.headers())?;
        let bytes = to_bytes(Body::new(response.into_body()), 100)
            .await
            .map_err(|_| Failed)?;
        review.check().map_err(|_| Revoked)?;
        super::parse(&bytes, &nonce, t, &review.token).map_err(|_| Failed)
    };
    tokio::pin!(exchange);
    tokio::select! {
        biased;
        result=&mut exchange=>result,
        finished=connection=>{finished.map_err(|_|Failed)?;exchange.await}
    }
}

pub(in crate::orchestration::worker_sessions) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> Result<Projection> {
    if stop.is_cancelled() {
        return Err(Revoked);
    }
    tokio::select! {
        biased;
        _=stop.cancelled()=>Err(Unconfirmed),
        result=tokio::time::timeout(Duration::from_secs(15),inspect(&review))=>result.map_err(|_|Unconfirmed)?,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r541_get_uses_only_the_fixed_path_authority_and_sensitive_token() {
        let t = super::super::tests::target();
        let pin = t.hbase.as_ref().unwrap();
        let nonce = "c".repeat(32);
        let token = "z".repeat(43);
        let get = request(&t, pin, &nonce, &token).unwrap();
        assert_eq!(get.method(), Method::GET);
        assert_eq!(get.uri().path(), PATH);
        assert_eq!(get.uri().query(), None);
        assert!(get.headers()[header::AUTHORIZATION].is_sensitive());
        assert_eq!(get.headers()["x-taomni-nonce"], nonce);
        assert_eq!(get.headers()["x-taomni-scope"], pin.digest(&t));
        assert_eq!(get.headers()[header::ACCEPT], MEDIA);
        for secret in [
            "".to_owned(),
            "x".repeat(42),
            "x".repeat(129),
            format!("{token}\r\n"),
        ] {
            assert!(request(&t, pin, &nonce, &secret).is_err());
        }
    }

    #[test]
    fn r541_response_rejects_redirects_chunking_encoding_and_ambiguous_lengths() {
        let mut headers = HeaderMap::new();
        for (field, value) in [
            ("content-length", "100"),
            ("content-type", MEDIA),
            ("cache-control", "no-store"),
        ] {
            headers.insert(field, HeaderValue::from_static(value));
        }
        let check = |code, h: &HeaderMap| response_headers(code, Version::HTTP_11, h);
        assert!(check(StatusCode::OK, &headers).is_ok());
        assert_eq!(check(StatusCode::FORBIDDEN, &headers), Err(Permissions));
        assert!(check(StatusCode::TEMPORARY_REDIRECT, &headers).is_err());
        for field in [
            "location",
            "content-range",
            "transfer-encoding",
            "content-encoding",
            "set-cookie",
            "upgrade",
            "trailer",
            "content-length",
            "cache-control",
            "content-type",
        ] {
            let mut bad = headers.clone();
            bad.append(field, HeaderValue::from_static("100"));
            assert!(check(StatusCode::OK, &bad).is_err());
        }
        headers.insert("content-length", HeaderValue::from_static("101"));
        assert!(check(StatusCode::OK, &headers).is_err());
    }
}
