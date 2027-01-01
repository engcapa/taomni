use super::{
    MAX_SIZE, Pin, Provider, Target,
    inspection::{Inspection, Observation, reading_id},
    listing, paths,
};
use crate::orchestration::worker_sessions::{
    Failure::{self, *},
    Projection, Review,
};
use axum::body::Body;
use futures::StreamExt;
use hyper::{
    HeaderMap, Method, Request, StatusCode,
    client::conn::http1,
    header::{self, HeaderValue},
};
use hyper_util::rt::TokioIo;
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, Failure>;

fn tls(pin: &Pin) -> Result<tokio_native_tls::TlsConnector> {
    let mut builder = native_tls::TlsConnector::builder();
    builder.min_protocol_version(Some(native_tls::Protocol::Tlsv12));
    if let Some(expected) = &pin.root_sha256 {
        let pem = std::env::var("TAOMNI_ORCH_STORAGE_CA_PEM").map_err(|_| Failed)?;
        if pem.len() > 32 * 1024
            || !pem.starts_with("-----BEGIN CERTIFICATE-----")
            || !pem.trim_end().ends_with("-----END CERTIFICATE-----")
            || pem.matches("-----BEGIN").count() != 1
            || hex::encode(Sha256::digest(pem.as_bytes())) != *expected
        {
            return Err(Failed);
        }
        builder.disable_built_in_roots(true);
        builder.add_root_certificate(
            native_tls::Certificate::from_pem(pem.as_bytes()).map_err(|_| Failed)?,
        );
    }
    builder
        .build()
        .map(tokio_native_tls::TlsConnector::from)
        .map_err(|_| Failed)
}

impl Pin {
    fn signed_url(
        &self,
        t: &Target,
        secret: &str,
        page: Option<&listing::Query<'_>>,
    ) -> Result<url::Url> {
        let style = match self.provider {
            Provider::Aws => UrlStyle::VirtualHost,
            Provider::Minio => UrlStyle::Path,
            Provider::Azure => return Err(Revoked),
        };
        let bucket = Bucket::new(
            url::Url::parse(&self.origin_url(t)).map_err(|_| Failed)?,
            style,
            self.bucket.clone(),
            self.region.clone().ok_or(Revoked)?,
        )
        .map_err(|_| Failed)?;
        let credentials = Credentials::new(t.principal.clone(), secret);
        let ttl = Duration::from_secs(30);
        let expected = "x-amz-expected-bucket-owner";
        // Keep this single-request signature entirely inside the TLS transport.
        // It must never be returned as a link or included in any diagnostic.
        Ok(if let Some(query) = page {
            let mut action = bucket.list_objects_v2(Some(&credentials));
            action.with_prefix(self.prefix.as_str());
            action.with_max_keys(query.limit);
            if let Some(marker) = query.marker {
                action.with_continuation_token(marker);
            }
            if let Some(owner) = &self.expected_owner {
                action.headers_mut().insert(expected, owner.as_str());
            }
            action.sign(ttl)
        } else if self.verify.is_some() {
            let mut action =
                bucket.get_object(Some(&credentials), self.key.as_deref().ok_or(Revoked)?);
            if let Some(version) = &self.paths {
                action
                    .query_mut()
                    .insert("versionId", version.version_id.as_str());
                action
                    .headers_mut()
                    .insert("if-match", version.etag.as_str());
            }
            if let Some(owner) = &self.expected_owner {
                action.headers_mut().insert(expected, owner.as_str());
            }
            action.sign(ttl)
        } else {
            let mut action =
                bucket.head_object(Some(&credentials), self.key.as_deref().ok_or(Revoked)?);
            if let Some(owner) = &self.expected_owner {
                action.headers_mut().insert(expected, owner.as_str());
            }
            action.sign(ttl)
        })
    }

    #[cfg(test)]
    pub(super) fn request(&self, t: &Target, secret: &str) -> Result<Request<Body>> {
        self.request_page(t, secret, None)
    }

    pub(super) fn request_page(
        &self,
        t: &Target,
        secret: &str,
        page: Option<&listing::Query<'_>>,
    ) -> Result<Request<Body>> {
        if !self.valid(t)
            || page.is_some() != self.list.is_some()
            || page.is_some_and(|query| !query.valid(self))
            || secret.is_empty()
            || secret.len() > 4096
            || !secret.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err(Revoked);
        }
        let host = if t.port == 443 {
            t.host.clone()
        } else {
            format!("{}:{}", t.host, t.port)
        };
        let verb = if self.verify.is_some() || page.is_some() {
            Method::GET
        } else {
            Method::HEAD
        };
        let mut builder = Request::builder()
            .method(verb)
            .header(header::HOST, host)
            .header(header::CONNECTION, "close")
            .header(header::ACCEPT_ENCODING, "identity");
        if let Some(version) = &self.paths {
            builder = builder.header(header::IF_MATCH, version.etag.as_str());
        }
        let key = self.key.as_deref().unwrap_or_default();
        let path = format!("/{}/{}", self.bucket, key);
        if self.provider == Provider::Azure {
            let path = if let Some(query) = page {
                let mut args = url::form_urlencoded::Serializer::new(String::new());
                args.append_pair("restype", "container")
                    .append_pair("comp", "list")
                    .append_pair("prefix", &self.prefix)
                    .append_pair("maxresults", &query.limit.to_string());
                if let Some(marker) = query.marker {
                    args.append_pair("marker", marker);
                }
                format!("/{}?{}", self.bucket, args.finish())
            } else if let Some(version) = &self.paths {
                let mut args = url::form_urlencoded::Serializer::new(String::new());
                args.append_pair("versionid", &version.version_id);
                format!("{path}?{}", args.finish())
            } else {
                path
            };
            let secret = Zeroizing::new(format!("Bearer {secret}"));
            let mut header = HeaderValue::from_str(&secret).map_err(|_| Revoked)?;
            header.set_sensitive(true);
            let date = chrono::Utc::now()
                .format("%a, %d %b %Y %H:%M:%S GMT")
                .to_string();
            builder = builder
                .uri(path)
                .header(header::AUTHORIZATION, header)
                .header("x-ms-version", "2021-12-02")
                .header("x-ms-date", date);
        } else {
            let url = self.signed_url(t, secret, page)?;
            let approved = if self.provider == Provider::Aws {
                format!("/{key}")
            } else {
                path
            };
            if let Some(version) = &self.paths {
                paths::verify_query(&url, version, self.expected_owner.is_some())?;
            }
            if url.scheme() != "https"
                || url.host_str() != Some(t.host.as_str())
                || url.port_or_known_default() != Some(t.port)
                || url.path() != approved
                || !url.username().is_empty()
                || url.password().is_some()
                || url.fragment().is_some()
            {
                return Err(Revoked);
            }
            if let Some(owner) = &self.expected_owner {
                builder = builder.header("x-amz-expected-bucket-owner", owner.as_str());
            }
            builder = builder.uri(&url[url::Position::BeforePath..]);
        }
        builder.body(Body::empty()).map_err(|_| Failed)
    }
}

pub(super) fn one<'a>(headers: &'a HeaderMap, name: &str) -> Result<&'a str> {
    let mut all = headers.get_all(name).iter();
    let v = all.next().ok_or(Failed)?.to_str().map_err(|_| Failed)?;
    if v.is_empty() || all.next().is_some() {
        return Err(Failed);
    }
    Ok(v)
}

pub(super) fn check_headers(pin: &Pin, status: StatusCode, headers: &HeaderMap) -> Result<()> {
    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
        return Err(Permissions);
    }
    if status != StatusCode::OK
        || [
            "content-range",
            "trailer",
            "location",
            "x-amz-delete-marker",
            "x-ms-structured-content-length",
        ]
        .iter()
        .any(|name| headers.contains_key(*name))
        || (headers.contains_key("content-encoding")
            && one(headers, "content-encoding")? != "identity")
    {
        return Err(Failed);
    }
    if pin.provider == Provider::Azure {
        one(headers, "x-ms-request-id")?;
        if pin.list.is_none() && one(headers, "x-ms-blob-type")? != "BlockBlob" {
            return Err(Failed);
        }
    } else {
        one(headers, "x-amz-request-id")?;
    }
    Ok(())
}

pub(super) async fn consume(
    pin: &Pin,
    status: StatusCode,
    headers: &HeaderMap,
    body: Body,
) -> Result<Observation> {
    check_headers(pin, status, headers)?;
    if pin.paths.is_some()
        || pin.fields.is_some()
        || pin.list.is_some()
        || headers.contains_key("transfer-encoding")
    {
        return Err(Failed);
    }
    let raw = one(headers, "content-length")?;
    let size = raw.parse::<u64>().map_err(|_| Failed)?;
    if size > MAX_SIZE || raw != size.to_string() {
        return Err(Failed);
    }
    let Some(expected) = &pin.verify else {
        return Ok(Observation::Size(size));
    };
    // A different declared size proves inequality. Drop the connection
    // without reading any more of a potentially much larger object.
    if size != expected.bytes {
        return Ok(Observation::Matches(false));
    }
    let mut bytes = 0u64;
    let mut hash = Sha256::new();
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| Failed)?;
        bytes = bytes
            .checked_add(chunk.len() as u64)
            .filter(|b| *b <= size)
            .ok_or(Failed)?;
        hash.update(chunk);
    }
    if bytes != size {
        return Err(Failed);
    }
    Ok(Observation::Matches(
        hex::encode(hash.finalize()) == expected.sha256,
    ))
}

pub(super) async fn consume_listing(
    target: &Target,
    query: &listing::Query<'_>,
    status: StatusCode,
    headers: &HeaderMap,
    body: Body,
) -> Result<listing::Batch> {
    use hyper::body::Body as _;
    let pin = target
        .object
        .as_ref()
        .filter(|p| query.valid(p))
        .ok_or(Revoked)?;
    check_headers(pin, status, headers)?;
    let kind = one(headers, "content-type")?.to_ascii_lowercase();
    let mut media = kind.split(';').map(str::trim);
    if !matches!(media.next(), Some("application/xml" | "text/xml"))
        || !matches!(media.next(), None | Some("charset=utf-8"))
        || media.next().is_some()
        || headers.contains_key("x-ms-blob-type")
    {
        return Err(Failed);
    }
    let expected = if headers.contains_key("transfer-encoding") {
        if headers.contains_key("content-length") || one(headers, "transfer-encoding")? != "chunked"
        {
            return Err(Failed);
        }
        None
    } else {
        let raw = one(headers, "content-length")?;
        let n = raw.parse::<usize>().map_err(|_| Failed)?;
        if !(1..=listing::MAX_XML).contains(&n) || n.to_string() != raw {
            return Err(Failed);
        }
        Some(n)
    };
    let mut raw = Zeroizing::new(Vec::new());
    tokio::pin!(body);
    while let Some(frame) = std::future::poll_fn(|cx| body.as_mut().poll_frame(cx)).await {
        let data = frame.map_err(|_| Failed)?.into_data().map_err(|_| Failed)?;
        if data.len() > expected.unwrap_or(listing::MAX_XML) - raw.len() {
            return Err(Failed);
        }
        raw.extend_from_slice(&data);
    }
    if expected.is_some_and(|size| size != raw.len()) {
        return Err(Failed);
    }
    listing::parse(&raw, target, query)
}

enum Reply {
    Complete(Projection),
    Page(listing::Batch),
}

async fn exchange_once(review: &Review, pages: &mut listing::Pages) -> Result<Reply> {
    let remote = review.remote()?;
    let target = &remote.source.target;
    let pin = target
        .object
        .as_ref()
        .filter(|p| p.valid(target))
        .ok_or(Revoked)?;
    let operation = reading_id(review)?;
    let ssl = tls(pin)?;
    let stream = remote.route.connect(target).await.map_err(|_| Route)?;
    let stream = ssl
        .connect(&target.host, stream)
        .await
        .map_err(|_| Failed)?;
    let (mut sender, connection) = http1::Builder::new()
        .max_headers(64)
        .max_buf_size(32 * 1024)
        .handshake::<_, Body>(TokioIo::new(stream))
        .await
        .map_err(|_| Failed)?;
    reading_id(review)?;
    let request = {
        let _lock = review.gate.lock().map_err(|_| Revoked)?;
        let secret = remote.source.credential().map_err(|_| Revoked)?;
        if pin.list.is_some() {
            pages.bind(&secret)?;
        }
        let query = pin.list.as_ref().map(|_| pages.query(pin)).transpose()?;
        pin.request_page(target, &secret, query.as_ref())?
    };
    reading_id(review)?;
    // Drive the HTTP/1 connection in the caller. Cancellation drops every
    // future and the sole socket. No detached sender, redirect or retry.
    let exchange = async {
        let response = sender.send_request(request).await.map_err(|_| Failed)?;
        reading_id(review)?;
        let (parts, body) = response.into_parts();
        if pin.list.is_some() {
            let query = pages.query(pin)?;
            consume_listing(
                target,
                &query,
                parts.status,
                &parts.headers,
                Body::new(body),
            )
            .await
            .map(Reply::Page)
        } else if pin.paths.is_some() {
            let values = paths::consume(
                target,
                &review.token,
                &operation,
                parts.status,
                &parts.headers,
                Body::new(body),
            )
            .await?;
            Ok(Reply::Complete(values))
        } else if pin.fields.is_some() {
            super::fields::consume(
                target,
                &review.token,
                parts.status,
                &parts.headers,
                Body::new(body),
            )
            .await
            .map(Reply::Complete)
        } else {
            let value = consume(pin, parts.status, &parts.headers, Body::new(body)).await?;
            Ok(Reply::Complete(Inspection::finish(
                review, operation, value,
            )))
        }
    };
    tokio::pin!(exchange);
    tokio::select! {
        biased;
        result=&mut exchange=>result,
        done=connection=>{done.map_err(|_|Failed)?;exchange.await}
    }
}

async fn inspect(review: &Review) -> Result<Projection> {
    let mut pages = listing::Pages::default();
    loop {
        let batch = match exchange_once(review, &mut pages).await? {
            Reply::Complete(projection) => {
                reading_id(review)?;
                return Ok(projection);
            }
            Reply::Page(batch) => batch,
        };
        reading_id(review)?;
        let remote = review.remote()?;
        let t = &remote.source.target;
        let pin = t.object.as_ref().ok_or(Revoked)?;
        let more = {
            let _lock = review.gate.lock().map_err(|_| Revoked)?;
            let secret = remote.source.credential().map_err(|_| Revoked)?;
            pages.append(pin, batch, &t.principal, &secret)?
        };
        let operation = reading_id(review)?;
        if !more {
            return Ok(Inspection::finish(
                review,
                operation,
                Observation::Listing(pages.finish()),
            ));
        }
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
        result=tokio::time::timeout(Duration::from_secs(30),inspect(&review))=>result.map_err(|_|Unconfirmed)?,
    }
}
