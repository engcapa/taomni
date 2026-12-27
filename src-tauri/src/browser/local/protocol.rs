//! Capability URL protocol for local HTML previews plus the macOS loopback
//! preview route. Tokens are opaque, memory-resident capabilities bound to a
//! live tab session; they are never caller-provided filesystem URLs.
use super::grant::{FileIdentity, is_link_like};
use super::runtime::{LocalSession, SessionRoot};
use super::{document, rewrite};
use crate::viewer::loopback;
use crate::viewer::paths::{io_error, safe_relative};
use crate::viewer::{HARD_BYTES, HARD_TEXT_BYTES};
use std::fs;
use std::sync::Arc;
use tauri::http::{Method, Request, Response, StatusCode};

pub(crate) const SCHEME: &str = "taomni-preview";

/// Public preview origin. Windows/Android map the custom scheme to
/// `taomni-preview.localhost`; Linux uses the custom scheme directly; macOS
/// uses the shared loopback listener with a random port and token because
/// WKWebView refuses opaque sandbox iframes from custom schemes.
pub(crate) fn origin() -> &'static str {
    if cfg!(target_os = "macos") {
        loopback::origin()
    } else if cfg!(any(windows, target_os = "android")) {
        "http://taomni-preview.localhost"
    } else {
        "taomni-preview://localhost"
    }
}

pub fn register_protocol<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    super::ensure_registered();
    builder.register_asynchronous_uri_scheme_protocol(SCHEME, |context, request, responder| {
        let owner = context.webview_label().to_string();
        // Async networking is cancellable; local disk reads use blocking workers.
        tauri::async_runtime::spawn(async move {
            responder.respond(serve_async(request, Some(owner)).await);
        });
    })
}

pub(crate) fn register_loopback_preview() -> bool {
    let handler: crate::viewer::loopback::PreviewFallback =
        Arc::new(|request, _origin| Box::pin(serve_async(request, None)));
    loopback::register_preview_handler(handler)
}

pub(crate) async fn serve_async(
    request: Request<Vec<u8>>,
    owner: Option<String>,
) -> Response<Vec<u8>> {
    if request.method() != Method::GET {
        return error_response(StatusCode::METHOD_NOT_ALLOWED, "permission: GET only");
    }
    let resolved = resolve_request(&request, owner.as_deref());
    let previous = resolved.as_ref().ok().map(|(s, _)| s.clone());
    let result = match resolved {
        Ok((session, relative)) if relative.starts_with("_net/") => {
            if let Some(network) = &session.network {
                let ctx = session.context();
                network
                    .fetch(&relative[5..], &ctx)
                    .await
                    .map(|(bytes, mime)| success_response(bytes, &mime, &ctx))
            } else {
                Err("permission: Network is disabled for this HTML preview".into())
            }
        }
        Ok((session, relative)) => {
            tokio::task::spawn_blocking(move || serve_resource(&session, &relative))
                .await
                .unwrap_or_else(|_| Err("permission: Resource worker failed".into()))
        }
        Err(error) => Err(error),
    };
    // Recheck after disk/network completion. A revoked or moved token may
    // not deliver even success bytes that were already in flight.
    if let Some(original) = previous
        && !resolve_request(&request, owner.as_deref())
            .is_ok_and(|(current, _)| Arc::ptr_eq(&current, &original))
    {
        // Preserve the non-sensitive cancellation outcome for a closed
        // in-flight request. No successful bytes or upstream error details
        // may escape after the grant has been revoked or moved.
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

/// Blocking resource service used by tests and synchronous callers.
#[cfg(test)]
pub(crate) fn serve(request: &Request<Vec<u8>>, owner: &str) -> Response<Vec<u8>> {
    if request.method() != Method::GET {
        return error_response(StatusCode::METHOD_NOT_ALLOWED, "permission: GET only");
    }
    match resolve_request(request, Some(owner))
        .and_then(|(session, relative)| serve_resource(&session, &relative))
    {
        Ok(response) => response,
        Err(error) => protocol_error(&error),
    }
}

fn resolve_request(
    request: &Request<Vec<u8>>,
    owner: Option<&str>,
) -> Result<(Arc<LocalSession>, String), String> {
    let uri = request.uri();
    let authority = uri.authority().map(|value| value.as_str()).unwrap_or("");
    let scheme = uri.scheme_str().unwrap_or("");
    let loopback_origin = loopback::is_origin_authority(scheme, authority);
    if !((scheme == SCHEME && authority == "localhost")
        || (matches!(scheme, "http" | "https") && authority == "taomni-preview.localhost")
        || loopback_origin)
    {
        return Err("permission: Invalid preview origin".into());
    }
    let path = uri
        .path()
        .strip_prefix('/')
        .ok_or("permission: Invalid preview path")?;
    let (token, encoded_relative) = path
        .split_once('/')
        .ok_or("permission: Missing preview token")?;
    if token.len() != 32 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("permission: Invalid preview token".into());
    }
    let session = super::session::lookup_token(token).ok_or("permission: Expired preview token")?;
    // A loopback HTTP connection has no trustworthy WebView identity: when no
    // owner is supplied the bearer token itself is the capability there. Any
    // caller that does know the owner (scheme context or direct service) must
    // match the exact owning WebView.
    match owner {
        Some(owner) => {
            if owner != session.owner_window {
                return Err("permission: Preview belongs to another webview".into());
            }
        }
        None => {
            if !loopback_origin {
                return Err("permission: Preview belongs to another webview".into());
            }
        }
    }
    let relative = decode_relative(encoded_relative)?;
    Ok((session, relative))
}

fn serve_resource(session: &LocalSession, relative: &str) -> Result<Response<Vec<u8>>, String> {
    if relative.starts_with("_net/") {
        return Err("permission: Network resources require asynchronous transport".into());
    }
    let mut ctx = session.context();
    let entry = relative == session.relative_entry();
    let mut file = match session.root.as_ref() {
        SessionRoot::Project { dir, .. } => dir.open(relative)?,
        SessionRoot::Directory(root) => {
            // The pinned root directory is traversed segment-by-segment with
            // no-follow opens, so a renamed root or swapped leaf symlink is
            // still resolved against the pinned inode, never a new path.
            if !entry && !session.associated.allows(relative) {
                return Err("permission: This file is not a declared preview asset".into());
            }
            ctx.associated = Some((session.associated.clone(), relative.to_owned()));
            root.open(relative)?
        }
        SessionRoot::SingleFile { path, name } => {
            if relative != name {
                return Err("permission: Only the previewed file itself is available".into());
            }
            let leaf = fs::symlink_metadata(path)
                .map_err(|error| io_error("stat preview entry", error))?;
            if is_link_like(&leaf) {
                return Err("permission: Symlinked preview entry is not allowed".into());
            }
            if !leaf.is_file() {
                return Err("permission: Preview resource is not a regular file".into());
            }
            let canonical = path
                .canonicalize()
                .map_err(|error| io_error("resolve entry", error))?;
            if &canonical != path {
                return Err("permission: Temporary preview copy changed".into());
            }
            if !crate::viewer::is_owned_temp(path) {
                return Err("permission: Temporary preview copy is no longer owned".into());
            }
            super::grant::open_entry(path)
                .map_err(|_| "permission: Cannot open registered file".to_string())?
        }
    };
    let metadata = file
        .metadata()
        .map_err(|error| io_error("stat resource", error))?;
    if entry {
        let identity = FileIdentity::from_open(&file)
            .map_err(|_| "permission: Cannot verify document identity".to_string())?;
        if identity != session.entry_identity {
            return Err("permission: HTML source changed; reload the preview".into());
        }
    }
    let path = session.resource_path(relative);
    let mime = crate::viewer::mime(&path, &[]);
    let html = mime == "text/html";
    let limit = if html { HARD_TEXT_BYTES } else { HARD_BYTES };
    if metadata.len() > limit {
        return Err("too_large: Preview resource exceeds size limit".into());
    }
    let bytes = crate::viewer::bounded_read(&mut file, limit)?;
    if bytes.len() as u64 > limit {
        return Err("too_large: Preview resource grew beyond size limit".into());
    }
    let body = if html {
        document::document(&bytes, &ctx)?
    } else if mime == "text/css" {
        let text = std::str::from_utf8(&bytes).map_err(|_| "binary: CSS must be UTF-8")?;
        rewrite::css(text, None, &ctx)?.into_bytes()
    } else {
        bytes
    };
    if super::session::lookup_token(&session.token).is_none() {
        return Err("permission: Expired preview token".into());
    }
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

fn success_response(body: Vec<u8>, mime: &str, ctx: &super::PreviewContext) -> Response<Vec<u8>> {
    let policy = document::csp(ctx);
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

/// Decode exactly one layer for filesystem lookup; literal `%` is valid while
/// encoded separators/dot segments at further layers remain forbidden.
fn decode_relative(path: &str) -> Result<String, String> {
    let mut parts = Vec::new();
    for part in path.split('/') {
        if part.is_empty() {
            return Err("permission: Empty resource path segment".into());
        }
        let bytes = part.as_bytes();
        for index in 0..bytes.len() {
            if bytes[index] == b'%'
                && (index + 2 >= bytes.len()
                    || !bytes[index + 1].is_ascii_hexdigit()
                    || !bytes[index + 2].is_ascii_hexdigit())
            {
                return Err("permission: Malformed resource escape".into());
            }
        }
        let decoded =
            urlencoding::decode(part).map_err(|_| "permission: Invalid resource encoding")?;
        if decoded == "." || decoded == ".." || decoded.contains(['/', '\\', ':', '\0']) {
            return Err("permission: Resource traversal is forbidden".into());
        }
        // Decode exactly once for filesystem lookup. A literal '%' is valid;
        // encoded separators/dot segments at further layers remain forbidden.
        let mut nested = decoded.to_string();
        for _ in 0..8 {
            let next = urlencoding::decode(&nested)
                .map_err(|_| "permission: Invalid nested escape")?
                .into_owned();
            if next == nested {
                break;
            }
            if next == "." || next == ".." || next.contains(['/', '\\', ':', '\0']) {
                return Err("permission: Layered resource traversal is forbidden".into());
            }
            nested = next;
        }
        safe_relative(&decoded)?;
        parts.push(decoded.into_owned());
    }
    Ok(parts.join("/"))
}
