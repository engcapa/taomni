//! Exact HTTP/1 projection and a hard stop on cancellation. No header, URL,
//! status text or error body from the worker or network is forwarded verbatim.
use super::{
    Bound, Result,
    access::Receipt,
    contract::{self, MAX_INPUT, MAX_RESPONSE, Manifest, Projection},
    denied, now_ms,
    review::{self, Challenge, Permit, Registration},
};
use axum::{
    body::{Body, to_bytes},
    http::{HeaderValue, Response, StatusCode},
};
use hyper::{Request, body::Incoming};
use std::{convert::Infallible, sync::Arc, time::Duration};

fn error(status: StatusCode) -> Response<Body> {
    let mut response = Response::new(Body::from(
        r#"{"type":"error","error":{"type":"permission_error","message":"Model request was not released."}}"#,
    ));
    response
        .headers_mut()
        .insert("content-type", HeaderValue::from_static("application/json"));
    *response.status_mut() = status;
    response
}

pub(super) async fn handle(
    state: Arc<Bound>,
    req: Request<Incoming>,
) -> std::result::Result<Response<Body>, Infallible> {
    let result = match receive(state, req).await {
        Ok(reply) => reply,
        Err(_) => error(StatusCode::FORBIDDEN),
    };
    Ok(result)
}

async fn receive(state: Arc<Bound>, req: Request<Incoming>) -> Result<Response<Body>> {
    let (parts, body) = req.into_parts();
    let bytes = tokio::time::timeout(
        Duration::from_secs(10),
        to_bytes(Body::new(body), MAX_INPUT),
    )
    .await
    .map_err(|_| denied())?
    .map_err(|_| denied())?;
    let request = contract::project(
        &state.manifest,
        &parts.method,
        &parts.uri,
        &parts.headers,
        &bytes,
    )?;
    drop(parts);
    drop(bytes);
    // The first provider packet can race the host's submit acknowledgement.
    // A launch is never sufficient. Wait briefly for the live DB transition.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let check = state.clone();
        if tokio::task::spawn_blocking(move || check.current())
            .await
            .map_err(|_| denied())?
            .is_ok()
        {
            break;
        }
        if state.stop.is_cancelled() || tokio::time::Instant::now() >= deadline {
            return Err(denied());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let (registration, answer) =
        tokio::task::spawn_blocking(move || review::request(state, request))
            .await
            .map_err(|_| denied())??;
    let challenge = registration.challenge.clone();
    let approved = tokio::select! {
        biased;
        _=revoked(&challenge,None)=>return Err(denied()),
        _=tokio::time::sleep(Duration::from_millis(review::TTL_MS as u64))=>return Err(denied()),
        decision=answer=>decision.map_err(|_|denied())?,
    };
    if now_ms() >= challenge.expires {
        return Err(denied());
    }
    let permit = Arc::new(approved);
    tokio::select! {
        biased;
        _=revoked(&challenge,Some(&permit))=>Err(denied()),
        result=forward(registration,permit.clone())=>result,
    }
}

pub(super) fn current(challenge: &Challenge, permit: Option<&Permit>) -> Result<()> {
    if challenge.abort.is_cancelled() || challenge.state.current()? != challenge.access {
        return Err(denied());
    }
    if let Some(approved) = permit {
        approved.route.check()?;
        let owner = challenge.state.owner()?;
        let store = owner.store_guard()?;
        if super::route::Choice::saved(&store)? != approved.route.choice {
            return Err(denied());
        }
    }
    Ok(())
}

pub(super) async fn revoked(challenge: &Arc<Challenge>, permit: Option<&Arc<Permit>>) {
    let watch = async {
        loop {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let ticket = challenge.clone();
            let approval = permit.cloned();
            let live =
                tokio::task::spawn_blocking(move || current(&ticket, approval.as_deref())).await;
            if !matches!(live, Ok(Ok(()))) {
                break;
            }
        }
    };
    tokio::select! {
        _=challenge.abort.cancelled()=>{},
        _=watch=>{},
    }
}

pub(super) fn upstream(
    client: &reqwest::Client,
    manifest: &Manifest,
    projection: &Projection,
    secret: &str,
) -> Result<reqwest::Request> {
    if !manifest.accepts_key(secret) {
        return Err(denied());
    }
    let mut builder = client
        .post(manifest.endpoint())
        .header("content-type", "application/json");
    if manifest.gemini() {
        if projection.stream != manifest.gemini_stream()
            || projection.beta.is_some()
            || projection.local_session.is_none()
        {
            return Err(denied());
        }
        let mut key = HeaderValue::from_str(secret).map_err(|_| denied())?;
        key.set_sensitive(true);
        builder = builder.header("x-goog-api-key", key).header(
            "accept",
            if projection.stream {
                "text/event-stream"
            } else {
                "application/json"
            },
        );
    } else if manifest.deepseek() || manifest.responses() {
        if manifest.deepseek() {
            super::deepseek::check(manifest, projection, secret)?;
        } else {
            super::responses::buffered::request_limit(manifest, projection)?;
        }
        let auth = zeroize::Zeroizing::new(format!("Bearer {secret}"));
        let mut key = HeaderValue::from_str(&auth).map_err(|_| denied())?;
        key.set_sensitive(true);
        builder = builder.header("authorization", key).header(
            "accept",
            if !projection.stream {
                "application/json"
            } else {
                "text/event-stream"
            },
        );
    } else {
        let mut key = HeaderValue::from_str(secret).map_err(|_| denied())?;
        key.set_sensitive(true);
        builder = builder
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01");
        if let Some(beta) = &projection.beta {
            builder = builder.header("anthropic-beta", beta);
        }
    }
    builder
        .body(projection.body.clone())
        .build()
        .map_err(|_| denied())
}

pub(super) async fn record_limit(
    receipt: &mut Receipt,
    response: &mut reqwest::Response,
    responses: bool,
) -> Result<()> {
    if response.status() != StatusCode::TOO_MANY_REQUESTS {
        return Err(denied());
    }
    let signal = super::limits::signal::Signal::read(response.headers(), responses, now_ms());
    let revision = receipt.limited(&signal)?;
    let reason = super::limits::signal::reason(response, responses).await;
    receipt.classify(&revision, reason)
}

pub(super) fn gemini_limit(
    receipt: &mut Receipt,
    headers: &axum::http::HeaderMap,
) -> Result<String> {
    let signal = super::limits::signal::Signal::read(headers, false, now_ms());
    receipt.limited(&signal)
}

pub(super) async fn google_limit(
    receipt: &mut Receipt,
    response: &mut reqwest::Response,
) -> Result<()> {
    if response.status() != StatusCode::TOO_MANY_REQUESTS {
        return Err(denied());
    }
    let revision = gemini_limit(receipt, response.headers())?;
    let details = super::limits::google::details(response).await;
    receipt.google_details(&revision, details)
}

async fn forward(registration: Registration, permit: Arc<Permit>) -> Result<Response<Body>> {
    let challenge = &registration.challenge;
    let manifest = &challenge.state.manifest;
    let request = upstream(
        &permit.route.client,
        manifest,
        &challenge.request,
        &permit.key,
    )?;
    let mut receipt = Receipt::issue(challenge, &permit)?;
    if let Err(e) = current(challenge, Some(&permit)) {
        receipt.finalize("failed")?;
        return Err(e);
    }
    let mut response = permit
        .route
        .client
        .execute(request)
        .await
        .map_err(|_| denied())?;
    if response.status() == StatusCode::TOO_MANY_REQUESTS {
        if manifest.gemini() {
            google_limit(&mut receipt, &mut response).await?;
        } else if manifest.deepseek() {
            // A throttle is an account-scoped hold. Never classify another
            // service's error envelope or retry automatically.
            let signal = super::limits::signal::Signal::read(response.headers(), false, now_ms());
            receipt.limited(&signal)?;
        } else {
            record_limit(&mut receipt, &mut response, manifest.responses()).await?;
        }
        return Err(denied());
    }
    if !response.status().is_success() {
        if receipt.unavailable(&response)? {
            return Err(denied());
        }
        if matches!(
            response.status().as_u16(),
            400 | 401 | 403 | 404 | 413 | 422
        ) {
            receipt.finalize("failed")?;
        }
        return Err(denied());
    }
    let max_body = if manifest.deepseek() && !manifest.deepseek_stream() {
        super::deepseek::MAX_BYTES
    } else if manifest.buffered() {
        super::responses::buffered::MAX_BYTES as u64
    } else {
        MAX_RESPONSE
    };
    let stream = challenge.request.stream;
    let mime = if stream {
        "text/event-stream"
    } else {
        "application/json"
    };
    if response.status() != StatusCode::OK
        || response.headers().get_all("content-type").iter().count() != 1
        || response.headers().contains_key("content-encoding")
        || !response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.split(';').next() == Some(mime))
        || response.content_length().is_some_and(|n| n > max_body)
    {
        return Err(denied());
    }
    // Only Core consumes a signed personal event stream. The paired CLI
    // cannot read the provisional text and still receives a JSON ack.
    if manifest.owner_stream() {
        let mut events = super::owner_events::EventStream::new(manifest, &permit.key)?;
        while let Some(chunk) = response.chunk().await.map_err(|_| denied())? {
            if challenge.abort.is_cancelled() {
                return Err(denied());
            }
            let checked = events.push(&chunk)?;
            challenge
                .stream_bytes
                .store(checked, std::sync::atomic::Ordering::Release);
        }
        let completed = events.finish()?;
        return complete_owner(challenge, &permit, receipt, completed);
    }
    if stream {
        let body =
            super::streamed::outgoing(registration, permit, receipt, response.bytes_stream())?;
        return Ok(output(body, mime));
    }
    let mut body = zeroize::Zeroizing::new(Vec::new());
    while let Some(chunk) = response.chunk().await.map_err(|_| denied())? {
        if body.len().saturating_add(chunk.len()) > max_body as usize {
            return Err(denied());
        }
        body.extend_from_slice(&chunk);
    }
    if manifest.buffered() {
        return complete_buffered(challenge, &permit, receipt, &body);
    }
    if manifest.responses() {
        return Err(denied());
    }
    if manifest.owner_turn() {
        let completed = if manifest.deepseek() {
            super::deepseek::response(&body, manifest, &permit.key)?
        } else {
            super::gemini::response(&body, manifest, &permit.key)?
        };
        return complete_owner(challenge, &permit, receipt, completed);
    }
    let checked = super::streamed::Messages::from_request(&challenge.request.body)?.single(
        &body,
        &manifest.model,
        &permit.key,
    )?;
    current(challenge, Some(&permit))?;
    receipt.attach(super::measurement::Reading::single(&body)?)?;
    receipt.finalize("confirmed")?;
    current(challenge, Some(&permit))?;
    Ok(output(Body::from(checked), mime))
}

pub(super) fn complete_buffered(
    challenge: &Challenge,
    permit: &Permit,
    mut receipt: Receipt,
    bytes: &[u8],
) -> Result<Response<Body>> {
    current(challenge, Some(permit))?;
    let (frames, usage) = super::responses::buffered::complete(
        &challenge.state.manifest,
        &challenge.request,
        bytes,
        &permit.key,
    )?;
    current(challenge, Some(permit))?;
    receipt.attach(usage)?;
    receipt.finalize("confirmed")?;
    current(challenge, Some(permit))?;
    Ok(output(Body::from(frames), "text/event-stream"))
}

pub(super) fn complete_owner(
    challenge: &Arc<Challenge>,
    permit: &Permit,
    mut receipt: Receipt,
    (answer, reading): (zeroize::Zeroizing<String>, super::measurement::Reading),
) -> Result<Response<Body>> {
    current(challenge, Some(permit))?;
    receipt.attach(reading)?;
    receipt.finalize("confirmed")?;
    current(challenge, Some(permit))?;
    super::review::save_gemini(challenge, answer)?;
    Ok(output(
        Body::from(r#"{"received":true}"#),
        "application/json",
    ))
}

fn output(body: Body, mime: &'static str) -> Response<Body> {
    let mut reply = Response::new(body);
    reply
        .headers_mut()
        .insert("content-type", HeaderValue::from_static(mime));
    reply
        .headers_mut()
        .insert("cache-control", HeaderValue::from_static("no-store"));
    reply
}

#[cfg(test)]
pub(super) fn verify_response(bytes: &[u8], stream: bool, model: &str, secret: &str) -> Result<()> {
    if stream {
        super::streamed::verify(bytes, model, secret, false)?;
    } else {
        super::streamed::Messages::from_request("{}")?.single(bytes, model, secret)?;
        super::measurement::Reading::single(bytes)?;
    }
    Ok(())
}
