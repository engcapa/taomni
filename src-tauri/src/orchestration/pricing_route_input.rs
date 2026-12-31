//! Only persist addresses intended to be reused from the local pricing
//! settings. An authenticated Settings proxy is resolved by the host and
//! must never be copied into this record.
use super::{ErrorCode, OrchestrationError, Value};
use crate::orchestration::pricing_fetch::validated_endpoint;

pub(super) struct Input {
    pub(super) proxy_mode: &'static str,
    pub(super) custom_proxy: Option<String>,
    pub(super) endpoint: Option<String>,
}

fn invalid() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidPricing")
}

fn invalid_proxy() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidProxy")
}

fn plain_address(raw: &str) -> bool {
    raw.len() <= 2048
        && !raw.contains(['\\', '?', '#'])
        && !raw.chars().any(|c| c.is_whitespace() || c.is_control())
        && raw.split_once("://").is_some_and(|(_, rest)| {
            let authority = rest.split('/').next().unwrap_or_default();
            !authority.is_empty() && !authority.contains('@')
        })
}

fn proxy_address(raw: &str) -> Result<String, OrchestrationError> {
    // Check the literal path before URL normalization can remove dot segments.
    if !plain_address(raw)
        || !raw
            .split_once("://")
            .is_some_and(|(_, rest)| !rest.strip_suffix('/').unwrap_or(rest).contains('/'))
    {
        return Err(invalid_proxy());
    }
    let url = reqwest::Url::parse(raw).map_err(|_| invalid_proxy())?;
    if !matches!(
        url.scheme(),
        "http" | "https" | "socks4" | "socks4a" | "socks5" | "socks5h"
    ) || !url.username().is_empty()
        || url.password().is_some()
        || url.host_str().is_none()
        || url.port() == Some(0)
    {
        return Err(invalid_proxy());
    }
    reqwest::Proxy::all(raw).map_err(|_| invalid_proxy())?;
    Ok(raw.to_owned())
}

fn mode(value: &Value) -> Result<&'static str, OrchestrationError> {
    match value.as_str().map(str::trim) {
        Some("settings") => Ok("settings"),
        Some("direct") => Ok("direct"),
        Some("custom") => Ok("custom"),
        _ => Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.invalidProxyMode",
        )),
    }
}

pub(super) fn resolve(params: &Value, saved: &Value) -> Result<Input, OrchestrationError> {
    let fields = params.as_object().ok_or_else(invalid)?;
    if fields.keys().any(|key| {
        !matches!(
            key.as_str(),
            "proxyMode" | "proxyUrl" | "directMode" | "endpointUrl"
        )
    }) {
        return Err(invalid());
    }
    let direct = fields
        .get("directMode")
        .map(|v| v.as_bool().ok_or_else(invalid_proxy))
        .transpose()?;
    let proxy_mode = match fields.get("proxyMode") {
        Some(value) => mode(value)?,
        None if direct == Some(true) => "direct",
        None if saved.is_null() => "settings",
        None => mode(saved.get("proxyMode").ok_or_else(invalid_proxy)?)?,
    };
    if direct.is_some_and(|flag| flag != (proxy_mode == "direct")) {
        return Err(invalid_proxy());
    }

    // A partial edit may reuse only the existing custom route. An explicit
    // blank field is never an instruction to revive a previous proxy.
    let custom_proxy = if proxy_mode == "custom" {
        let value = match fields.get("proxyUrl") {
            Some(v) => Some(v),
            None if saved.get("proxyMode").and_then(Value::as_str) == Some("custom") => {
                saved.get("proxyUrl")
            }
            None => None,
        };
        let raw = value
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.missingCustomProxyUrl",
                )
            })?;
        Some(proxy_address(raw)?)
    } else {
        let retry = !fields.contains_key("proxyMode") && direct != Some(true);
        if fields.get("proxyUrl").is_some_and(|v| !v.is_null())
            || (retry && saved.get("proxyUrl").is_some_and(|v| !v.is_null()))
        {
            return Err(invalid_proxy());
        }
        None
    };
    let endpoint = match fields
        .get("endpointUrl")
        .or_else(|| saved.get("endpointUrl"))
    {
        None | Some(Value::Null) => None,
        Some(Value::String(url)) if url.trim().is_empty() => None,
        Some(Value::String(url)) => {
            let raw = url.trim();
            if !plain_address(raw) || validated_endpoint(raw)?.port() == Some(0) {
                return Err(invalid());
            }
            Some(raw.to_owned())
        }
        _ => return Err(invalid()),
    };
    Ok(Input {
        proxy_mode,
        custom_proxy,
        endpoint,
    })
}

#[cfg(test)]
#[path = "pricing_route_input_tests.rs"]
mod tests;
