//! `usage.pricing_refresh` command handler with persisted route reuse & strict proxy error propagation (R3-15).

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest, PrincipalRole,
};
use super::dispatch_cmd::DispatchHostContext;
use super::service::OrchestrationService;
use super::store::OrchestrationStore;
use rusqlite::OptionalExtension;
use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub(super) struct ResolvedPricingRoute {
    pub proxy_mode: String,
    pub custom_proxy: Option<String>,
    pub endpoint: Option<String>,
    pub direct: bool,
    pub effective_proxy: Option<String>,
}

/// Validate pricing route parameters, merge with persisted `usage_pricing_route` when omitted,
/// and persist the validated route in SQLite BEFORE remote network I/O (R3-15).
pub(super) fn resolve_and_persist_pricing_route(
    store: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    params: &Value,
    resolved_settings_proxy: &Result<Option<String>, String>,
    now: i64,
) -> Result<ResolvedPricingRoute, OrchestrationError> {
    if principal.role != PrincipalRole::Human {
        return Err(OrchestrationError::new(
            ErrorCode::HumanRequired,
            false,
            "orch.error.humanRequired",
        ));
    }

    let saved_route: Option<String> = store
        .conn
        .query_row(
            "SELECT value_json FROM settings WHERE key = 'usage_pricing_route'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .map_err(|e| super::scheduler::store_err("read pricing route", e))?;
    let saved_route: Value = match saved_route {
        Some(raw) => serde_json::from_str(&raw).map_err(|_| {
            OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.invalidPricing")
        })?,
        None => Value::Null,
    };

    let raw_mode = params
        .get("proxyMode")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let direct_flag = params.get("directMode").and_then(Value::as_bool);
    let saved_mode = saved_route
        .get("proxyMode")
        .and_then(Value::as_str)
        .filter(|s| matches!(*s, "settings" | "custom" | "direct"));

    let proxy_mode = match raw_mode {
        Some("direct") => "direct",
        Some("custom") => "custom",
        Some("settings") => "settings",
        Some(_) => {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidProxyMode",
            ));
        }
        None if direct_flag == Some(true) => "direct",
        None if direct_flag == Some(false) => saved_mode.unwrap_or("settings"),
        None => saved_mode.unwrap_or("settings"),
    };

    let custom_proxy: Option<String> = params
        .get("proxyUrl")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            if proxy_mode == "custom" {
                saved_route
                    .get("proxyUrl")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
            } else {
                None
            }
        });
    // Omission is a retry of the saved route; an explicit null or empty
    // string clears the endpoint so an invalid legacy route can be repaired.
    let endpoint: Option<String> = match params.get("endpointUrl") {
        None => saved_route
            .get("endpointUrl")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
        Some(Value::Null) => None,
        Some(Value::String(url)) => Some(url.trim())
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
        Some(_) => {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidPricing",
            ));
        }
    };
    if let Some(url) = &endpoint {
        super::pricing_fetch::validated_endpoint(url)?;
    }

    let direct = proxy_mode == "direct";
    let effective_proxy: Option<String> = match proxy_mode {
        "direct" => None,
        "custom" => {
            let p = custom_proxy.clone().ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.missingCustomProxyUrl",
                )
            })?;
            reqwest::Proxy::all(&p).map_err(|_| {
                OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidProxy")
            })?;
            Some(p)
        }
        _ => match resolved_settings_proxy {
            Ok(opt) => opt.clone(),
            Err(reason) => {
                return Err(OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    true,
                    "orch.error.settingsProxyResolveFailed",
                )
                .with_details(json!({
                    "reason": reason,
                    "directFallbackUsed": false
                })));
            }
        },
    };

    // Persist validated route so subsequent empty-arg retries preserve custom proxy & endpoint!
    store.conn.execute(
        "INSERT INTO settings(key, value_json, updated_at) VALUES('usage_pricing_route', ?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
        rusqlite::params![
            json!({
                "proxyMode": proxy_mode,
                "proxyUrl": custom_proxy,
                "endpointUrl": endpoint
            })
            .to_string(),
            now
        ],
    ).map_err(|e| super::scheduler::store_err("persist pricing route", e))?;

    Ok(ResolvedPricingRoute {
        proxy_mode: proxy_mode.to_string(),
        custom_proxy,
        endpoint,
        direct,
        effective_proxy,
    })
}

/// Service-level execution for `usage.pricing_refresh` (R3-15):
/// 1) Authorize + validate + commit the chosen route in SQLite BEFORE remote fetch so a failed
///    proxy/network call never rolls back the saved route.
/// 2) Run remote fetch OUTSIDE the SQLite writer lock.
/// 3) Commit updated pricing table (or preserve existing trusted table when no endpoint is set).
pub(super) fn execute_pricing_refresh_service(
    service: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    resolved_settings_proxy: &Result<Option<String>, String>,
    now: i64,
) -> Result<(u64, Value, Option<&'static str>), OrchestrationError> {
    let route = service.commit(|store| {
        super::admission::authorize(store, principal, req)?;
        resolve_and_persist_pricing_route(
            store,
            principal,
            &req.params,
            resolved_settings_proxy,
            now,
        )
    })?;

    if let Some(ref url) = route.endpoint {
        let fetched = super::usage_ledger::refresh_pricing_via_route(
            route.effective_proxy.as_deref(),
            route.direct,
            url,
        )?;
        let ver = fetched
            .first()
            .map(|r| r.pricing_version.clone())
            .unwrap_or_else(|| format!("remote-{now}"));
        let count = fetched.len();
        let seq = service.commit(|store| {
            store.save_pricing_table(&ver, &fetched, now)?;
            Ok(store.watermark_seq().unwrap_or(0))
        })?;
        return Ok((
            seq,
            json!({
                "pricingVersion": ver,
                "modelCount": count,
                "proxyMode": route.proxy_mode,
                "directMode": route.direct,
                "remoteFetched": true,
                "preservedTrustedTable": false
            }),
            None,
        ));
    }

    service.commit(|store| {
        let (ver, count, preserved) = finish_builtin_or_preserve(store, now)?;
        let seq = store.watermark_seq().unwrap_or(0);
        Ok((
            seq,
            json!({
                "pricingVersion": ver,
                "modelCount": count,
                "proxyMode": route.proxy_mode,
                "directMode": route.direct,
                "remoteFetched": false,
                "preservedTrustedTable": preserved
            }),
            None,
        ))
    })
}

fn finish_builtin_or_preserve(
    store: &mut OrchestrationStore,
    now: i64,
) -> Result<(String, usize, bool), OrchestrationError> {
    let has_stored: bool = store
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM usage_pricing_table)",
            [],
            |r| r.get(0),
        )
        .map_err(|e| super::scheduler::store_err("read persisted pricing table", e))?;
    if has_stored {
        let (ver, stale, rates) = store.load_latest_pricing(now);
        let preserved_trusted = !stale && super::pricing_table::is_reference(&ver, &rates);
        Ok((ver, rates.len(), preserved_trusted))
    } else {
        let rates = super::usage_ledger::default_pricing_rates();
        let ver = super::usage_ledger::DEFAULT_PRICING_VERSION.to_string();
        store.save_pricing_table(&ver, &rates, now)?;
        Ok((ver, rates.len(), false))
    }
}

/// Fallback store-level handler if invoked directly through `dispatch_command`.
pub(super) fn handle_usage_pricing_refresh(
    store: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    now: i64,
    host: &DispatchHostContext,
) -> Result<(u64, Value, Option<&'static str>, String), OrchestrationError> {
    let route = resolve_and_persist_pricing_route(
        store,
        principal,
        &req.params,
        &host.resolved_settings_proxy,
        now,
    )?;
    let (ver, count, remote_fetched, preserved) = if let Some(ref url) = route.endpoint {
        let fetched = super::usage_ledger::refresh_pricing_via_route(
            route.effective_proxy.as_deref(),
            route.direct,
            url,
        )?;
        let v = fetched
            .first()
            .map(|r| r.pricing_version.clone())
            .unwrap_or_else(|| format!("remote-{now}"));
        store.save_pricing_table(&v, &fetched, now)?;
        (v, fetched.len(), true, false)
    } else {
        let (v, c, p) = finish_builtin_or_preserve(store, now)?;
        (v, c, false, p)
    };
    let seq = store.watermark_seq().unwrap_or(0);
    Ok((
        seq,
        json!({
            "pricingVersion": ver,
            "modelCount": count,
            "proxyMode": route.proxy_mode,
            "directMode": route.direct,
            "remoteFetched": remote_fetched,
            "preservedTrustedTable": preserved
        }),
        None,
        "pricing".to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_pricing_route_preserves_last_valid_route_and_db_failure_is_not_ignored() {
        let mut store = OrchestrationStore::open_in_memory("pricing-route").unwrap();
        let human = AuthenticatedPrincipal::desktop_human("main", 100);
        let valid = json!({
            "proxyMode": "custom",
            "proxyUrl": "http://127.0.0.1:1234",
            "endpointUrl": "http://127.0.0.1:1235/pricing.json"
        });
        resolve_and_persist_pricing_route(&mut store, &human, &valid, &Ok(None), 100).unwrap();
        let invalid =
            json!({"proxyMode": "direct", "endpointUrl": "http://example.invalid/prices"});
        assert_eq!(
            resolve_and_persist_pricing_route(&mut store, &human, &invalid, &Ok(None), 101)
                .unwrap_err()
                .code,
            ErrorCode::InvalidInput
        );
        let retry =
            resolve_and_persist_pricing_route(&mut store, &human, &json!({}), &Ok(None), 102)
                .unwrap();
        assert_eq!(retry.proxy_mode, "custom");
        assert_eq!(retry.endpoint.as_deref(), valid["endpointUrl"].as_str());
        assert_eq!(retry.effective_proxy.as_deref(), valid["proxyUrl"].as_str());
        // Recover an explicit clear without turning an omitted retry into direct mode.
        let cleared = resolve_and_persist_pricing_route(
            &mut store,
            &human,
            &json!({"endpointUrl": null}),
            &Ok(None),
            103,
        )
        .unwrap();
        assert!(cleared.endpoint.is_none());
        let empty_retry =
            resolve_and_persist_pricing_route(&mut store, &human, &json!({}), &Ok(None), 104)
                .unwrap();
        assert_eq!(empty_retry.proxy_mode, "custom");
        assert!(empty_retry.endpoint.is_none());
        store
            .conn
            .execute_batch(
                "CREATE TRIGGER reject_pricing_route_update BEFORE UPDATE ON settings
             WHEN OLD.key='usage_pricing_route' BEGIN SELECT RAISE(ABORT, 'fixture'); END;",
            )
            .unwrap();
        assert!(
            resolve_and_persist_pricing_route(
                &mut store,
                &human,
                &json!({"proxyMode": "direct"}),
                &Ok(None),
                105
            )
            .is_err()
        );
    }
}
