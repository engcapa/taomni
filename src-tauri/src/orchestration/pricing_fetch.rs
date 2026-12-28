//! Proxy-aware bounded pricing fetch. Unverified data remains a display estimate.
use super::contract::{ErrorCode, OrchestrationError};
use super::pricing_table::{MAX_PRICING_BYTES, parse_response};
use super::usage::ModelPriceRate;
use serde_json::json;
use std::io::Read;

/// Validate the endpoint before saving a route or initiating network I/O.
pub(super) fn validated_endpoint(endpoint_url: &str) -> Result<reqwest::Url, OrchestrationError> {
    let endpoint = reqwest::Url::parse(endpoint_url).map_err(|_| {
        OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidPricing")
    })?;
    let loopback = endpoint.host_str().is_some_and(|host| {
        host.trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
    });
    if endpoint.host_str().is_none()
        || !endpoint.username().is_empty()
        || endpoint.password().is_some()
        || endpoint.fragment().is_some()
        || !(endpoint.scheme() == "https" || (endpoint.scheme() == "http" && loopback))
    {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.invalidPricing",
        ));
    }
    Ok(endpoint)
}

/// Proxy-aware pricing refresh contract (§10.3 / TASK-14a):
/// When an explicit proxy URL is configured, failures NEVER silently fall back to direct!
pub fn refresh_pricing_via_route(
    proxy_url: Option<&str>,
    direct_mode: bool,
    endpoint_url: &str,
) -> Result<Vec<ModelPriceRate>, OrchestrationError> {
    let body = fetch_pricing_body(proxy_url, direct_mode, endpoint_url)?;
    parse_response(&body)
}

pub(super) fn fetch_pricing_body(
    proxy_url: Option<&str>,
    direct_mode: bool,
    endpoint_url: &str,
) -> Result<Vec<u8>, OrchestrationError> {
    let endpoint = validated_endpoint(endpoint_url)?;
    let mut builder = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none());
    if !direct_mode && let Some(proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        let p = reqwest::Proxy::all(proxy).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.invalidProxy",
            )
        })?;
        builder = builder.proxy(p);
    }
    let client = builder.build().map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            true,
            "orch.error.proxyClientBuild",
        )
    })?;
    let resp = client.get(endpoint).send().map_err(|e| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            true,
            "orch.error.pricingProxyFailed",
        )
        // reqwest's Display may include the URL (and private query tokens).
        .with_details(json!({
            "reason": if e.is_timeout() { "timeout" } else if e.is_connect() { "connection" } else { "request" },
            "directFallbackUsed": false
        }))
    })?;
    if !resp.status().is_success() {
        return Err(OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            true,
            "orch.error.pricingHttpFailed",
        )
        .with_details(json!({ "status": resp.status().as_u16() })));
    }
    if resp
        .content_length()
        .is_some_and(|len| len > MAX_PRICING_BYTES as u64)
    {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.invalidPricing",
        ));
    }
    let mut body = Vec::new();
    resp.take(MAX_PRICING_BYTES as u64 + 1)
        .read_to_end(&mut body)
        .map_err(|_| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                true,
                "orch.error.pricingProxyFailed",
            )
            .with_details(json!({ "reason": "response", "directFallbackUsed": false }))
        })?;
    if body.len() > MAX_PRICING_BYTES {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.invalidPricing",
        ));
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pricing_endpoint_validation_rejects_invalid_scheme_credentials_and_fragment() {
        for url in [
            "not a URL",
            "http://example.invalid/prices",
            "file:///tmp/prices.json",
            "https://user:secret@example.invalid/prices",
            "https://example.invalid/prices#fragment",
        ] {
            assert_eq!(
                validated_endpoint(url).unwrap_err().code,
                ErrorCode::InvalidInput
            );
        }
        for url in [
            "https://example.invalid/prices",
            "http://127.0.0.1:1234/prices",
            "http://[::1]:1234/prices",
        ] {
            assert!(validated_endpoint(url).is_ok());
        }
    }
}
