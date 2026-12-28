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
use serde_json::Value;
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

fn current(challenge: &Challenge, permit: Option<&Permit>) -> Result<()> {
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

async fn revoked(challenge: &Arc<Challenge>, permit: Option<&Arc<Permit>>) {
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
    if manifest.responses() {
        if projection.beta.is_some() || !projection.stream {
            return Err(denied());
        }
        let auth = zeroize::Zeroizing::new(format!("Bearer {secret}"));
        let mut key = HeaderValue::from_str(&auth).map_err(|_| denied())?;
        key.set_sensitive(true);
        builder = builder
            .header("authorization", key)
            .header("accept", "text/event-stream");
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
        record_limit(&mut receipt, &mut response, manifest.responses()).await?;
        return Err(denied());
    }
    if !response.status().is_success() {
        if matches!(
            response.status().as_u16(),
            400 | 401 | 403 | 404 | 413 | 422
        ) {
            receipt.finalize("failed")?;
        }
        return Err(denied());
    }
    let stream = challenge.request.stream;
    let mime = if stream {
        "text/event-stream"
    } else {
        "application/json"
    };
    if response.status() != StatusCode::OK
        || response.headers().contains_key("content-encoding")
        || !response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.split(';').next() == Some(mime))
        || response.content_length().is_some_and(|n| n > MAX_RESPONSE)
    {
        return Err(denied());
    }
    // Keep the complete, bounded response private until its terminal event
    // and authorization are verified. A partially read HTTP 200 is not a receipt.
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| denied())? {
        if body.len().saturating_add(chunk.len()) > MAX_RESPONSE as usize {
            return Err(denied());
        }
        body.extend_from_slice(&chunk);
    }
    if manifest.responses() {
        body = super::responses::verify(&body, &manifest.model, &permit.key)?;
    } else {
        verify_response(&body, stream, &manifest.model, &permit.key)?;
    }
    current(challenge, Some(&permit))?;
    receipt.finalize("confirmed")?;
    current(challenge, Some(&permit))?;
    let mut reply = Response::new(Body::from(body));
    reply
        .headers_mut()
        .insert("content-type", HeaderValue::from_static(mime));
    reply
        .headers_mut()
        .insert("cache-control", HeaderValue::from_static("no-store"));
    Ok(reply)
}

pub(super) fn verify_response(bytes: &[u8], stream: bool, model: &str, secret: &str) -> Result<()> {
    let text = std::str::from_utf8(bytes).map_err(|_| denied())?;
    if text.is_empty() || text.contains(secret) {
        return Err(denied());
    }
    let valid_message = |msg: &Value| {
        msg["type"] == "message"
            && msg["role"] == "assistant"
            && msg["model"] == model
            && msg["id"].as_str().is_some_and(|s| !s.is_empty())
    };
    if !stream {
        let value: Value = serde_json::from_str(text).map_err(|_| denied())?;
        if !valid_message(&value) || !value["content"].is_array() || value["stop_reason"].is_null()
        {
            return Err(denied());
        }
        return Ok(());
    }
    let mut started = false;
    let mut stopped = false;
    let mut completed = false;
    for line in text.lines() {
        if line.is_empty() || line.starts_with(':') || line.starts_with("event:") {
            continue;
        }
        let json = line.strip_prefix("data:").ok_or_else(denied)?.trim_start();
        let value: Value = serde_json::from_str(json).map_err(|_| denied())?;
        if stopped {
            return Err(denied());
        }
        match value["type"].as_str() {
            Some("message_start") if !started && valid_message(&value["message"]) => started = true,
            Some("message_delta") if started => {
                completed |= value["delta"]["stop_reason"].is_string()
            }
            Some("message_stop") if started && completed => stopped = true,
            Some("ping") => {}
            Some("content_block_start" | "content_block_delta" | "content_block_stop")
                if started => {}
            _ => return Err(denied()),
        }
    }
    if !stopped {
        return Err(denied());
    }
    Ok(())
}
