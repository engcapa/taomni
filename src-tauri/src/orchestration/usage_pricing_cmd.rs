//! `usage.pricing_refresh` command handler with persisted route reuse & strict proxy error propagation (R3-15).

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest, PrincipalRole,
};
use super::dispatch_cmd::DispatchHostContext;
use super::service::OrchestrationService;
use super::store::OrchestrationStore;
use crate::proxy::route_revision::{CurrentSettingsProxyRoute, SettingsProxySnapshot};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub(super) struct ResolvedPricingRoute {
    pub proxy_mode: String,
    pub custom_proxy: Option<String>,
    pub endpoint: Option<String>,
    pub direct: bool,
    pub effective_proxy: Option<String>,
    route_revision: u64,
    refresh_generation: u64,
}

fn stale_refresh() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Conflict,
        true,
        "orch.error.pricingRefreshSuperseded",
    )
}

fn route_counter(route: &Value, key: &str) -> Result<u64, OrchestrationError> {
    match route.get(key) {
        None => Ok(0),
        Some(value) => value.as_u64().ok_or_else(stale_refresh),
    }
}

fn read_pricing_route(store: &OrchestrationStore) -> Result<Value, OrchestrationError> {
    let raw: Option<String> = store
        .conn
        .query_row(
            "SELECT value_json FROM settings WHERE key = 'usage_pricing_route'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| super::scheduler::store_err("read pricing route", e))?;
    match raw {
        Some(raw) => serde_json::from_str(&raw).map_err(|_| stale_refresh()),
        None => Ok(Value::Null),
    }
}

fn verify_current_route(
    store: &OrchestrationStore,
    route: &ResolvedPricingRoute,
) -> Result<(), OrchestrationError> {
    let current = read_pricing_route(store)?;
    if route_counter(&current, "routeRevision")? != route.route_revision
        || route_counter(&current, "refreshGeneration")? != route.refresh_generation
        || current.get("proxyMode").and_then(Value::as_str) != Some(route.proxy_mode.as_str())
        || current.get("proxyUrl").and_then(Value::as_str) != route.custom_proxy.as_deref()
        || current.get("endpointUrl").and_then(Value::as_str) != route.endpoint.as_deref()
    {
        return Err(stale_refresh());
    }
    Ok(())
}

fn verify_refresh_authority(
    service: &OrchestrationService,
    epoch: u64,
) -> Result<(), OrchestrationError> {
    if service.is_frozen() {
        return Err(OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.runtimeShuttingDown",
        ));
    }
    if service.is_vault_locked() || service.vault_epoch() != epoch {
        return Err(OrchestrationError::new(
            ErrorCode::VaultLocked,
            false,
            "orch.error.vaultEpochChanged",
        ));
    }
    Ok(())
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

    let saved_route = read_pricing_route(store)?;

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

    // Every accepted refresh supersedes any outstanding request, including
    // same-route retries. Configuration revisions change independently.
    let changed = saved_route.get("proxyMode").and_then(Value::as_str) != Some(proxy_mode)
        || saved_route.get("proxyUrl").and_then(Value::as_str) != custom_proxy.as_deref()
        || saved_route.get("endpointUrl").and_then(Value::as_str) != endpoint.as_deref();
    let route_revision = route_counter(&saved_route, "routeRevision")?
        .checked_add(u64::from(changed))
        .ok_or_else(stale_refresh)?;
    let refresh_generation = route_counter(&saved_route, "refreshGeneration")?
        .checked_add(1)
        .ok_or_else(stale_refresh)?;
    // Persist validated route so subsequent empty-arg retries preserve custom proxy & endpoint!
    store.conn.execute(
        "INSERT INTO settings(key, value_json, updated_at) VALUES('usage_pricing_route', ?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
        rusqlite::params![
            json!({
                "proxyMode": proxy_mode,
                "proxyUrl": custom_proxy,
                "endpointUrl": endpoint,
                "routeRevision": route_revision,
                "refreshGeneration": refresh_generation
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
        route_revision,
        refresh_generation,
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
    requested_vault_epoch: u64,
) -> Result<(u64, Value, Option<&'static str>), OrchestrationError> {
    // All production transports (desktop, headless and CLI) reach this Core
    // service. Never trust an earlier, unversioned desktop proxy resolution.
    let (resolved, binding) = match service.live_reads.as_ref() {
        Some(host) => match SettingsProxySnapshot::capture(
            host.settings_proxy_path.clone(),
            host.proxy_db.clone(),
            host.vault.clone(),
        ) {
            Ok(snapshot) => (Ok(snapshot.resolved_url()), Some(snapshot)),
            Err(reason) => (Err(reason), None),
        },
        None => (resolved_settings_proxy.clone(), None),
    };
    execute_pricing_refresh_bound(
        service,
        principal,
        req,
        &resolved,
        binding.as_ref(),
        now,
        requested_vault_epoch,
    )
}

fn lock_settings_route<'a>(
    route: &ResolvedPricingRoute,
    binding: Option<&'a SettingsProxySnapshot>,
) -> Result<Option<CurrentSettingsProxyRoute<'a>>, OrchestrationError> {
    if route.proxy_mode != "settings" {
        return Ok(None);
    }
    match binding {
        Some(binding) => binding
            .lock_current()
            .map(Some)
            .map_err(|_| stale_refresh()),
        // Internal no-network built-in refreshes need no proxy. Never send a
        // Settings-mode HTTP request without a verified live route binding.
        None if route.endpoint.is_none() => Ok(None),
        None => Err(OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            true,
            "orch.error.settingsProxyResolveFailed",
        )
        .with_details(
            json!({ "reason": "Settings proxy revision unavailable", "directFallbackUsed": false }),
        )),
    }
}

fn execute_pricing_refresh_bound(
    service: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    resolved_settings_proxy: &Result<Option<String>, String>,
    binding: Option<&SettingsProxySnapshot>,
    now: i64,
    requested_vault_epoch: u64,
) -> Result<(u64, Value, Option<&'static str>), OrchestrationError> {
    // Acquire the global proxy gate only after acquiring the writer; leave
    // it alive until commit returns (the atomic transaction commits after
    // its callback). Configuration saves never wait for a network request.
    let mut admission_guard = None;
    let route = service.commit_for_request(&req.command, requested_vault_epoch, |store| {
        verify_refresh_authority(service, requested_vault_epoch)?;
        super::admission::authorize(store, principal, req)?;
        let route = resolve_and_persist_pricing_route(
            store,
            principal,
            &req.params,
            resolved_settings_proxy,
            now,
        )?;
        admission_guard = lock_settings_route(&route, binding)?;
        verify_refresh_authority(service, requested_vault_epoch)?;
        Ok(route)
    })?;
    drop(admission_guard);

    if let Some(ref url) = route.endpoint {
        verify_refresh_authority(service, requested_vault_epoch)?;
        let fetched = super::usage_ledger::refresh_pricing_via_route(
            route.effective_proxy.as_deref(),
            route.direct,
            url,
        );
        let mut publication_guard = None;
        let (seq, ver, count) =
            service.commit_for_request(&req.command, requested_vault_epoch, |store| {
                verify_refresh_authority(service, requested_vault_epoch)?;
                super::admission::authorize(store, principal, req)?;
                verify_current_route(store, &route)?;
                publication_guard = lock_settings_route(&route, binding)?;
                let fetched = fetched?;
                let ver = fetched
                    .first()
                    .map(|r| r.pricing_version.clone())
                    .ok_or_else(|| {
                        OrchestrationError::new(
                            ErrorCode::InvalidInput,
                            false,
                            "orch.error.invalidPricing",
                        )
                    })?;
                let count = fetched.len();
                store.save_pricing_table(&ver, &fetched, super::store::now_ms())?;
                verify_refresh_authority(service, requested_vault_epoch)?;
                Ok((store.watermark_seq().unwrap_or(0), ver, count))
            })?;
        drop(publication_guard);
        verify_refresh_authority(service, requested_vault_epoch)?;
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

    let mut publication_guard = None;
    let result = service.commit_for_request(&req.command, requested_vault_epoch, |store| {
        verify_refresh_authority(service, requested_vault_epoch)?;
        super::admission::authorize(store, principal, req)?;
        verify_current_route(store, &route)?;
        publication_guard = lock_settings_route(&route, binding)?;
        let (ver, count, preserved) = finish_builtin_or_preserve(store, super::store::now_ms())?;
        verify_refresh_authority(service, requested_vault_epoch)?;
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
    })?;
    drop(publication_guard);
    verify_refresh_authority(service, requested_vault_epoch)?;
    Ok(result)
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
    if route.endpoint.is_some() {
        // Only the service entry may perform network I/O outside the writer
        // and publish with the live authorization and Settings route fences.
        return Err(OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.pricingRefreshSuperseded",
        ));
    }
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
        "pricing".to_string(),
    ))
}

#[cfg(test)]
#[path = "usage_pricing_cmd_tests.rs"]
mod tests;
