use super::Feishu;
use crate::{Activity, Context, Error, Result};
use reqwest::{RequestBuilder, Response};
use serde_json::Value;
use std::time::Duration;

enum Reply {
    File(Response),
    Json(Value),
}

async fn bounded_body(mut response: Response, max: usize, ctx: &Context) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = ctx
        .run(response.chunk())
        .await?
        .map_err(|_| Error::Network)?
    {
        if bytes.len() + chunk.len() > max {
            return Err(Error::Limit);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

impl Feishu {
    pub(super) async fn json(
        &self,
        build: impl Fn() -> RequestBuilder,
        read: bool,
        ctx: &Context,
    ) -> Result<Value> {
        match self.send(build, read, false, ctx).await? {
            Reply::Json(data) => Ok(data),
            _ => Err(Error::Integrity),
        }
    }

    pub(super) async fn raw(
        &self,
        build: impl Fn() -> RequestBuilder,
        ctx: &Context,
    ) -> Result<Response> {
        match self.send(build, true, true, ctx).await? {
            Reply::File(response) => Ok(response),
            _ => Err(Error::Integrity),
        }
    }

    /// Retry safe reads, explicit throttling and a definitive token rejection.
    /// Never replay a write after a timeout or a malformed success response.
    async fn send(
        &self,
        build: impl Fn() -> RequestBuilder,
        read: bool,
        file: bool,
        ctx: &Context,
    ) -> Result<Reply> {
        ctx.check()?;
        let mut bearer = self.authorization.token(None, ctx).await?;
        let mut refreshed = false;
        let mut retries = 0;
        loop {
            let mut delay = Duration::from_secs(1 << retries);
            let started = tokio::time::Instant::now();
            let sent = ctx.run(build().bearer_auth(bearer.as_str()).send()).await?;
            ctx.activity(Activity::Request {
                retry: retries > 0 || refreshed,
                header_wait: started.elapsed(),
            });
            let error = match sent {
                Err(_) => {
                    if read {
                        Error::Network
                    } else {
                        Error::Unknown
                    }
                }
                Ok(response) => {
                    let status = response.status();
                    if file && (status.is_success() || status.as_u16() == 416) {
                        return Ok(Reply::File(response));
                    }
                    if let Some(seconds) = response
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.parse::<u64>().ok())
                    {
                        delay = Duration::from_secs(seconds);
                    }
                    let bytes = bounded_body(response, 4 * 1024 * 1024, ctx).await;
                    if matches!(bytes, Err(Error::Cancelled)) {
                        return Err(Error::Cancelled);
                    }
                    let mut value = bytes
                        .ok()
                        .and_then(|v| serde_json::from_slice::<Value>(&v).ok())
                        .unwrap_or_default();
                    let code = value["code"].as_i64();
                    if status.is_success() && code == Some(0) && value.get("error").is_none() {
                        return Ok(Reply::Json(value["data"].take()));
                    }
                    if status.as_u16() == 401
                        || matches!(code, Some(99991663 | 99991664 | 99991665 | 99991668))
                    {
                        if refreshed {
                            return Err(Error::Authorization);
                        }
                        bearer = self.authorization.token(Some(&bearer), ctx).await?;
                        refreshed = true;
                        continue;
                    }
                    if status.as_u16() == 403 || code == Some(99991672) {
                        return Err(Error::Permission);
                    }
                    if status.as_u16() == 429 || code == Some(99991400) {
                        Error::RateLimited
                    } else if status.as_u16() == 404 {
                        Error::Missing
                    } else if status.as_u16() == 507 {
                        Error::Quota
                    } else if status.is_server_error() || status.as_u16() == 408 || code.is_none() {
                        if read { Error::Network } else { Error::Unknown }
                    } else {
                        Error::Invalid
                    }
                }
            };
            if error == Error::RateLimited
                || (error == Error::Network && delay > ctx.retry_wait_limit)
            {
                // Carry a provider's delay through the outer scheduler even if
                // a sealed outbox wraps the error in SYNC_PENDING.
                ctx.activity(Activity::Throttled(delay));
            }
            if retries >= 2
                || delay > ctx.retry_wait_limit
                || !matches!(error, Error::Network | Error::RateLimited)
            {
                return Err(error);
            }
            retries += 1;
            ctx.report("retrying", 0, None);
            ctx.run(tokio::time::sleep(delay)).await?;
        }
    }
}
