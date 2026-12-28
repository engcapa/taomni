//! Best-effort URL mediation, not a security boundary: the child CSP only
//! permits this token root. Unrecognized/escaped CSS/JS syntax fails closed.
use super::context::PreviewContext;
use crate::viewer::network::validate_url;
use base64::Engine;
use regex::{Captures, Regex};
use std::sync::OnceLock;
use taomni_egress_forwarder::is_reserved_address;

/// Shared resource URL validation: credentialless HTTP(S), no application
/// internal/reserved endpoints and never this process's loopback listener.
pub(crate) fn validate_resource_url(value: &str) -> Result<url::Url, String> {
    let url = validate_url(value)?;
    if is_reserved_address(&url) {
        return Err("permission: Reserved application address is not allowed".into());
    }
    Ok(url)
}

pub(crate) fn resource_url(value: &str, ctx: &PreviewContext) -> Result<String, String> {
    let url = validate_resource_url(value)?;
    Ok(format!(
        "{}_net/{}",
        ctx.url_root(),
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(url.as_str())
    ))
}

pub(crate) fn reference(
    value: &str,
    base: Option<&url::Url>,
    ctx: &PreviewContext,
) -> Result<String, String> {
    if base.is_none()
        && let Some((set, from)) = &ctx.associated
    {
        set.observe(from, value);
    }
    if value.starts_with(ctx.url_root())
        || value.starts_with("data:")
        || value.starts_with("blob:")
        || value.starts_with('#')
    {
        return Ok(value.into());
    }
    let url = match base {
        Some(base) => base.join(value),
        None if value.starts_with("//") => url::Url::parse(&format!("https:{value}")),
        None => url::Url::parse(value),
    };
    let Ok(url) = url else {
        return Ok(value.into());
    };
    if !matches!(url.scheme(), "http" | "https") {
        return Ok(value.into());
    }
    if !ctx.allow_network {
        return Ok(value.into());
    }
    // Reject credential-bearing or application-reserved targets before they
    // ever become a `_net/` capability URL.
    resource_url(url.as_str(), ctx)
}

pub(crate) fn css(
    source: &str,
    base: Option<&url::Url>,
    ctx: &PreviewContext,
) -> Result<String, String> {
    static URLS: OnceLock<Regex> = OnceLock::new();
    static IMPORTS: OnceLock<Regex> = OnceLock::new();
    let urls = URLS.get_or_init(|| {
        Regex::new(r#"(?is)url\(\s*(?:"([^"\\]*)"|'([^'\\]*)'|([^)'"\\]*))\s*\)"#).unwrap()
    });
    let mut failure = None;
    let rewritten = urls.replace_all(source, |captures: &Captures<'_>| {
        let original = captures
            .get(1)
            .or_else(|| captures.get(2))
            .or_else(|| captures.get(3))
            .unwrap()
            .as_str()
            .trim();
        match reference(original, base, ctx) {
            Ok(value) => format!("url(\"{}\")", value.replace('"', "%22")),
            Err(error) => {
                failure = Some(error);
                "url(\"about:blank\")".into()
            }
        }
    });
    let imports = IMPORTS
        .get_or_init(|| Regex::new(r#"(?is)@import\s+(?:"([^"\\]*)"|'([^'\\]*)')"#).unwrap());
    let rewritten = imports
        .replace_all(&rewritten, |captures: &Captures<'_>| {
            let value = captures
                .get(1)
                .or_else(|| captures.get(2))
                .unwrap()
                .as_str();
            match reference(value, base, ctx) {
                Ok(value) => format!("@import \"{}\"", value.replace('"', "%22")),
                Err(error) => {
                    failure = Some(error);
                    "@import \"about:blank\"".into()
                }
            }
        })
        .into_owned();
    failure.map_or(Ok(rewritten), Err)
}

pub(crate) fn srcset(
    value: &str,
    base: Option<&url::Url>,
    ctx: &PreviewContext,
) -> Result<String, String> {
    // Data-URI commas are ambiguous without a complete HTML srcset parser;
    // preserve the data-only case, rather than inventing an outbound request.
    if value.trim_start().starts_with("data:") {
        return Ok(value.into());
    }
    value
        .split(',')
        .map(|candidate| {
            let mut parts = candidate.split_whitespace();
            let source = parts.next().unwrap_or("");
            let descriptor = parts.collect::<Vec<_>>().join(" ");
            reference(source, base, ctx).map(|url| {
                if descriptor.is_empty() {
                    url
                } else {
                    format!("{url} {descriptor}")
                }
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|parts| parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(allow_network: bool) -> PreviewContext {
        PreviewContext::new(
            "0123456789abcdef0123456789abcdef",
            "nonce",
            allow_network,
            true,
        )
    }

    #[test]
    fn references_are_only_rewritten_when_network_is_allowed() {
        let blocked = context(false);
        assert_eq!(
            reference("https://example.com/a.png", None, &blocked).unwrap(),
            "https://example.com/a.png"
        );
        let allowed = context(true);
        let rewritten = reference("https://example.com/a.png#frag", None, &allowed).unwrap();
        assert!(rewritten.starts_with(&allowed.url_root()));
        assert!(rewritten.contains("_net/"));
        assert!(!rewritten.contains("#frag"));
        for untouched in ["data:image/png;base64,AA", "blob:abc", "#anchor"] {
            assert_eq!(reference(untouched, None, &allowed).unwrap(), untouched);
        }
    }

    #[test]
    fn relative_references_use_the_remote_base_and_reject_reserved_targets() {
        let allowed = context(true);
        let base = url::Url::parse("https://example.com/docs/page.html").unwrap();
        let rewritten = reference("assets/app.css", Some(&base), &allowed).unwrap();
        assert!(rewritten.starts_with(&allowed.url_root()));
        assert!(validate_resource_url("https://example.com/assets/app.css").is_ok());
        assert!(validate_resource_url("http://user:pass@example.com/x").is_err());
        assert!(validate_resource_url("http://taomni-preview.localhost/x").is_err());
        assert!(validate_resource_url("http://tauri.localhost/x").is_err());
    }

    #[test]
    fn css_rewrites_urls_and_imports_recursively_and_fails_closed_on_credentials() {
        let allowed = context(true);
        let base = url::Url::parse("https://example.com/styles/main.css").unwrap();
        let rewritten = css(
            "@import 'nested/theme.css'; body{background:url(../images/bg.png)}",
            Some(&base),
            &allowed,
        )
        .unwrap();
        assert!(rewritten.contains("_net/"));
        for expected in [
            "https://example.com/styles/nested/theme.css",
            "https://example.com/images/bg.png",
        ] {
            let url = resource_url(expected, &allowed).unwrap();
            assert!(rewritten.contains(&url), "{expected}: {rewritten}");
        }
        assert!(!rewritten.contains("https://example.com/"));
        let error = css(
            "body{background:url('http://user:pass@example.com/secret.png')}",
            Some(&base),
            &allowed,
        )
        .unwrap_err();
        assert!(error.starts_with("permission:"), "{error}");
    }

    #[test]
    fn srcset_keeps_descriptors_and_data_uris() {
        let allowed = context(true);
        let base = url::Url::parse("https://example.com/page.html").unwrap();
        let rewritten = srcset(
            "https://example.com/a.png 1x, https://example.com/b.png 2x",
            Some(&base),
            &allowed,
        )
        .unwrap();
        assert!(rewritten.contains(" 1x"));
        assert!(rewritten.contains(" 2x"));
        assert_eq!(rewritten.matches("_net/").count(), 2);
        let data = "data:image/png;base64,AA 1x, data:image/png;base64,BB 2x";
        assert_eq!(srcset(data, None, &allowed).unwrap(), data);
    }
}
