//! Core admission for ordinary HTTP(S) links. URL validation alone grants no
//! navigation, external-open or plugin authority. The native command binds
//! a one-time decision to the exact verified WebView and source.
mod browser;
pub(crate) mod detached;
pub(crate) mod ipc;
pub(crate) mod page;
mod reviews;
use taomni_egress_forwarder::is_reserved_address;
use url::Url;
pub const MAX_URL_LENGTH: usize = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkError {
    Invalid(&'static str),
    Denied(&'static str),
}

pub(crate) fn validate_web_url(raw: &str) -> Result<Url, LinkError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(LinkError::Invalid("empty"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(LinkError::Invalid("control"));
    }
    if trimmed.len() > MAX_URL_LENGTH {
        return Err(LinkError::Invalid("too-long"));
    }
    let parsed = Url::parse(trimmed).map_err(|_| LinkError::Invalid("invalid"))?;
    validate_parsed_url(&parsed)?;
    Ok(parsed)
}

fn validate_parsed_url(parsed: &Url) -> Result<(), LinkError> {
    match parsed.scheme() {
        "http" | "https" => {}
        _ => return Err(LinkError::Invalid("unsupported-scheme")),
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(LinkError::Invalid("credentials"));
    }
    let Some(host) = parsed.host_str() else {
        return Err(LinkError::Invalid("missing-host"));
    };
    if host.is_empty() {
        return Err(LinkError::Invalid("missing-host"));
    }
    if is_reserved_address(parsed) {
        return Err(LinkError::Denied("reserved-address"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_links_accept_only_absolute_http_and_preserve_canonical_url() {
        assert_eq!(
            validate_web_url(" https://EXAMPLE.test:443/notes?q=fixture#item ")
                .unwrap()
                .as_str(),
            "https://example.test/notes?q=fixture#item"
        );
        assert!(validate_web_url("http://localhost:4321/").is_ok());
        assert_eq!(validate_web_url(""), Err(LinkError::Invalid("empty")));
        assert_eq!(
            validate_web_url("https://exa\nmple.test/"),
            Err(LinkError::Invalid("control"))
        );
        assert_eq!(
            validate_web_url(&format!(
                "https://example.test/{}",
                "a".repeat(MAX_URL_LENGTH)
            )),
            Err(LinkError::Invalid("too-long"))
        );
        assert_eq!(
            validate_web_url("not a url"),
            Err(LinkError::Invalid("invalid"))
        );
        assert_eq!(
            validate_web_url("mailto:fixture@example.test"),
            Err(LinkError::Invalid("unsupported-scheme"))
        );
        assert_eq!(
            validate_web_url("https://fixture:secret@example.test/"),
            Err(LinkError::Invalid("credentials"))
        );
    }

    #[test]
    fn existing_reserved_address_policy_is_retained() {
        for raw in [
            "https://tauri.localhost/",
            "http://localhost:1980/",
            "http://0.0.0.0/",
        ] {
            assert_eq!(
                validate_web_url(raw),
                Err(LinkError::Denied("reserved-address")),
                "{raw}"
            );
        }
    }
}
