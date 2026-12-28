//! GET-only local HTML resource delivery for WebView schemes and loopback.
//! Both paths use the same live owner check and recheck the exact session
//! after asynchronous work, before returning any bytes or error details.
use super::{
    capability::{self, SCHEME},
    context::{self, PreviewContext},
    document,
    resource::PreparedResource,
    rewrite,
    sessions::LiveSession,
};
use crate::viewer::loopback;
use std::sync::{Arc, OnceLock};
use tauri::http::{Method, Request, Response, StatusCode};

#[cfg(test)]
mod tests;

type Lookup<S> = fn(&str) -> Option<Arc<S>>;
type Reply = Response<Vec<u8>>;

pub(crate) trait ResourceSession: LiveSession + Send + Sync + 'static {
    fn read(&self, relative: &str) -> Result<PreparedResource, String>;

    // Only the transitional browser adapter can supply a network transport.
    // A Core-only provider must not resolve this reserved namespace as a file.
    fn legacy_fetch(
        &self,
        _encoded: &str,
    ) -> impl Future<Output = Result<PreparedResource, String>> + Send {
        async { Err("permission: Network is disabled for this HTML preview".into()) }
    }
}

pub(crate) fn register_protocol<R: tauri::Runtime, S: ResourceSession>(
    builder: tauri::Builder<R>,
    lookup: Lookup<S>,
    shutdown: fn(),
) -> tauri::Builder<R> {
    ensure_registered(lookup, shutdown);
    builder.register_asynchronous_uri_scheme_protocol(SCHEME, move |context, request, responder| {
        let owner = context.webview_label().to_string();
        tauri::async_runtime::spawn(async move {
            responder.respond(dispatch(request, Some(owner), lookup).await);
        });
    })
}

pub(crate) fn ensure_registered<S: ResourceSession>(lookup: Lookup<S>, shutdown: fn()) {
    static REGISTERED: OnceLock<()> = OnceLock::new();
    REGISTERED.get_or_init(|| {
        crate::viewer::register_shutdown_hook(super::owner::shutdown);
        crate::viewer::register_shutdown_hook(shutdown);
        let handler: loopback::PreviewFallback =
            Arc::new(move |request, _origin| Box::pin(dispatch(request, None, lookup)));
        loopback::register_preview_handler(handler);
    });
}

// During cutover the old owner still serves existing tabs. Decide the
// authority once, before validating the URL and caller. Never retry a failed
// owner check or denied resource through the other implementation.
async fn dispatch<S: ResourceSession>(
    request: Request<Vec<u8>>,
    owner: Option<String>,
    legacy: Lookup<S>,
) -> Reply {
    let offline = request
        .uri()
        .path()
        .strip_prefix('/')
        .and_then(|path| path.split_once('/'))
        .is_some_and(|(token, _)| token.len() == 32 && super::owner::lookup(token).is_some());
    if offline {
        serve_async(request, owner, super::owner::lookup).await
    } else {
        serve_async(request, owner, legacy).await
    }
}

fn resolve<S: ResourceSession>(
    request: &Request<Vec<u8>>,
    owner: Option<&str>,
    lookup: impl FnOnce(&str) -> Option<Arc<S>>,
) -> Result<(Arc<S>, String), String> {
    capability::resolve_request(request, owner, lookup, |session, owner| {
        session.owner_window() == owner
    })
}

pub(crate) async fn serve_async<S: ResourceSession>(
    request: Request<Vec<u8>>,
    owner: Option<String>,
    lookup: impl Fn(&str) -> Option<Arc<S>> + Send,
) -> Reply {
    if request.method() != Method::GET {
        return error_response(StatusCode::METHOD_NOT_ALLOWED, "permission: GET only");
    }
    let (session, relative) = match resolve(&request, owner.as_deref(), &lookup) {
        Ok(resolved) => resolved,
        Err(error) => return protocol_error(&error),
    };
    let result = if let Some(encoded) = relative.strip_prefix("_net/") {
        session
            .legacy_fetch(encoded)
            .await
            .map(|resource| success_response(resource.bytes, &resource.mime, &resource.context))
    } else {
        let reader = session.clone();
        tokio::task::spawn_blocking(move || render(reader.read(&relative)?))
            .await
            .unwrap_or_else(|_| Err("permission: Resource worker failed".into()))
    };
    if !resolve(&request, owner.as_deref(), lookup)
        .is_ok_and(|(current, _)| Arc::ptr_eq(&current, &session))
    {
        // Never reveal bytes or upstream details after close, move or refresh.
        let reason = match &result {
            Err(reason) if reason == "permission: HTML session was closed" => {
                "permission: HTML session was closed"
            }
            _ => "permission: Preview authorization expired",
        };
        return error_response(StatusCode::FORBIDDEN, reason);
    }
    result.unwrap_or_else(|error| protocol_error(&error))
}

#[cfg(test)]
pub(crate) fn serve<S: ResourceSession>(
    request: &Request<Vec<u8>>,
    owner: &str,
    lookup: Lookup<S>,
) -> Reply {
    if request.method() != Method::GET {
        return error_response(StatusCode::METHOD_NOT_ALLOWED, "permission: GET only");
    }
    let result = resolve(request, Some(owner), lookup).and_then(|(session, relative)| {
        let response = render(session.read(&relative)?)?;
        if !lookup(session.token()).is_some_and(|current| Arc::ptr_eq(&current, &session)) {
            return Err("permission: Expired preview token".into());
        }
        Ok(response)
    });
    result.unwrap_or_else(|error| protocol_error(&error))
}

fn render(resource: PreparedResource) -> Result<Reply, String> {
    let PreparedResource {
        bytes,
        mime,
        context: ctx,
    } = resource;
    let html = mime == "text/html";
    let body = if html {
        document::document(&bytes, &ctx)?
    } else if mime == "text/css" {
        let text = std::str::from_utf8(&bytes).map_err(|_| "binary: CSS must be UTF-8")?;
        rewrite::css(text, None, &ctx)?.into_bytes()
    } else {
        bytes
    };
    Ok(success_response(
        body,
        if html {
            "text/html; charset=utf-8"
        } else {
            &mime
        },
        &ctx,
    ))
}

fn success_response(body: Vec<u8>, mime: &str, ctx: &PreviewContext) -> Response<Vec<u8>> {
    let policy = context::csp(ctx);
    Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", mime)
        .header("Content-Security-Policy", policy)
        .header("X-Content-Type-Options", "nosniff")
        .header("Cache-Control", "no-store")
        .header("Referrer-Policy", "no-referrer")
        .header(
            "Permissions-Policy",
            "camera=(), microphone=(), geolocation=(), clipboard-read=(), clipboard-write=(), display-capture=()",
        )
        // Sandboxed fetch/module origins are opaque. Only this random token's
        // URLs are readable, with no credentials and no native IPC permission.
        .header("Access-Control-Allow-Origin", "null")
        .body(body)
        .unwrap()
}

fn protocol_error(error: &str) -> Response<Vec<u8>> {
    let status = if error.starts_with("not_found:") {
        StatusCode::NOT_FOUND
    } else if error.starts_with("too_large:") {
        StatusCode::PAYLOAD_TOO_LARGE
    } else {
        StatusCode::FORBIDDEN
    };
    error_response(status, error)
}

fn error_response(status: StatusCode, message: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header("Content-Type", "text/plain; charset=utf-8")
        .header("Content-Security-Policy", "default-src 'none'; sandbox")
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .header("Access-Control-Allow-Origin", "null")
        .body(message.as_bytes().to_vec())
        .unwrap()
}
