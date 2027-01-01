//! Core local-preview capability URL admission.
//! The caller provides live session lookup and exact WebView ownership. This
//! module never obtains a file or network authority from a caller-supplied URL.
use crate::viewer::{loopback, paths::safe_relative};
use std::sync::Arc;
use tauri::http::Request;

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

pub(crate) fn resolve_request<S>(
    request: &Request<Vec<u8>>,
    owner: Option<&str>,
    lookup: impl FnOnce(&str) -> Option<Arc<S>>,
    owns: impl FnOnce(&S, &str) -> bool,
) -> Result<(Arc<S>, String), String> {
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
    let session = lookup(token).ok_or("permission: Expired preview token")?;
    // A loopback HTTP connection has no trustworthy WebView identity: when no
    // owner is supplied the bearer token itself is the capability there. Any
    // caller that does know the owner (scheme context or direct service) must
    // match the exact owning WebView.
    match owner {
        Some(owner) => {
            if !owns(&session, owner) {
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

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic capability table: the production adapter supplies its existing
    // live session registry, not a filesystem path derived from the request.
    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    fn resolve(
        origin: &str,
        token: &str,
        encoded: &str,
        owner: Option<&str>,
        live: bool,
    ) -> Result<(Arc<String>, String), String> {
        let request = Request::builder()
            .uri(format!("{origin}/{token}/{encoded}"))
            .body(Vec::new())
            .unwrap();
        resolve_request(
            &request,
            owner,
            |id| (live && id == TOKEN).then(|| Arc::new("main".to_string())),
            |session, label| session.as_str() == label,
        )
    }

    #[test]
    fn access_requires_live_token_and_exact_owner() {
        let authority = "http://taomni-preview.localhost";
        let (owner, relative) =
            resolve(authority, TOKEN, "folder/a%20b.css", Some("main"), true).unwrap();
        assert_eq!(owner.as_str(), "main");
        assert_eq!(relative, "folder/a b.css");
        for label in [Some("other"), None] {
            assert_eq!(
                resolve(authority, TOKEN, "a.css", label, true).unwrap_err(),
                "permission: Preview belongs to another webview"
            );
        }
        assert_eq!(
            resolve(authority, TOKEN, "a.css", Some("main"), false).unwrap_err(),
            "permission: Expired preview token"
        );
    }

    #[test]
    fn malformed_or_wrong_origin_and_path_never_reach_live_resource() {
        assert_eq!(
            resolve("http://example.test", TOKEN, "a.css", Some("main"), true).unwrap_err(),
            "permission: Invalid preview origin"
        );
        assert_eq!(
            resolve(
                "http://taomni-preview.localhost",
                "invalid",
                "a.css",
                Some("main"),
                true
            )
            .unwrap_err(),
            "permission: Invalid preview token"
        );
        // Existing resource decoding semantics remain identical after extraction.
        assert_eq!(
            decode_relative("assets/100%25.css").unwrap(),
            "assets/100%.css"
        );
        assert!(decode_relative("assets//empty.css").is_err());
        assert!(decode_relative("assets/%2e%2e/file.css").is_err());
        assert!(decode_relative("assets/%252f/file.css").is_err());
        assert!(decode_relative("assets/a%0.css").is_err());
    }
}
