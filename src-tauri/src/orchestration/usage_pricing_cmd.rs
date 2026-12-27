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
        verify_refresh_authority(service, requested_vault_epoch)?;
        Ok(route)
    })?;

    if let Some(ref url) = route.endpoint {
        verify_refresh_authority(service, requested_vault_epoch)?;
        let fetched = super::usage_ledger::refresh_pricing_via_route(
            route.effective_proxy.as_deref(),
            route.direct,
            url,
        );
        let (seq, ver, count) =
            service.commit_for_request(&req.command, requested_vault_epoch, |store| {
                verify_refresh_authority(service, requested_vault_epoch)?;
                super::admission::authorize(store, principal, req)?;
                verify_current_route(store, &route)?;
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

    let result = service.commit_for_request(&req.command, requested_vault_epoch, |store| {
        verify_refresh_authority(service, requested_vault_epoch)?;
        super::admission::authorize(store, principal, req)?;
        verify_current_route(store, &route)?;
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
    fn pricing_refresh_route_receipts_are_monotonic_and_bound_to_live_configuration() {
        let mut store = OrchestrationStore::open_in_memory("pricing-route-fence").unwrap();
        let human = AuthenticatedPrincipal::desktop_human("main", 100);
        let first = resolve_and_persist_pricing_route(
            &mut store,
            &human,
            &json!({"proxyMode":"direct","endpointUrl":"http://127.0.0.1:1234/first"}),
            &Ok(None),
            100,
        )
        .unwrap();
        assert!(verify_current_route(&store, &first).is_ok());
        let second =
            resolve_and_persist_pricing_route(&mut store, &human, &json!({}), &Ok(None), 100)
                .unwrap();
        assert_eq!(second.route_revision, first.route_revision);
        assert!(second.refresh_generation > first.refresh_generation);
        assert!(verify_current_route(&store, &first).is_err());
        assert!(verify_current_route(&store, &second).is_ok());
        let changed = resolve_and_persist_pricing_route(
            &mut store,
            &human,
            &json!({"endpointUrl":"http://127.0.0.1:1234/second"}),
            &Ok(None),
            100,
        )
        .unwrap();
        assert!(changed.route_revision > second.route_revision);
        assert!(verify_current_route(&store, &second).is_err());
        let cleared = resolve_and_persist_pricing_route(
            &mut store,
            &human,
            &json!({"endpointUrl":null}),
            &Ok(None),
            100,
        )
        .unwrap();
        assert!(verify_current_route(&store, &changed).is_err());
        assert!(verify_current_route(&store, &cleared).is_ok());
    }

    #[test]
    fn pricing_refresh_authority_does_not_survive_vault_generation_change() {
        let service = OrchestrationService::open_in_memory("pricing-epoch").unwrap();
        let epoch = service.vault_epoch();
        assert!(verify_refresh_authority(&service, epoch).is_ok());
        service.on_vault_locked(1_000).unwrap();
        assert!(verify_refresh_authority(&service, epoch).is_err());
        service.on_vault_unlocked();
        assert!(verify_refresh_authority(&service, epoch).is_err());
        assert!(verify_refresh_authority(&service, service.vault_epoch()).is_ok());
    }

    #[test]
    fn pricing_refresh_late_response_cannot_publish_after_route_or_authority_change() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, mpsc};
        use std::time::Duration;

        for revoke in [false, true] {
            let service = Arc::new(OrchestrationService::open_in_memory("pricing-race").unwrap());
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let (request_seen, seen) = mpsc::channel();
            let (release, released) = mpsc::channel();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut header = Vec::new();
                while !header.ends_with(b"\r\n\r\n") && header.len() < 16_384 {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    header.push(byte[0]);
                }
                assert!(header.ends_with(b"\r\n\r\n"));
                request_seen.send(()).unwrap();
                released.recv_timeout(Duration::from_secs(3)).unwrap();
                let mut rates = super::super::pricing_table::default_pricing_rates();
                for rate in &mut rates {
                    rate.pricing_version = "late-fixture".into();
                }
                let body = serde_json::to_vec(&rates).unwrap();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .unwrap();
                stream.write_all(&body).unwrap();
            });
            let request = |id: &str, params: Value| OrchestrationRequest {
                protocol: super::super::contract::ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: id.into(),
                command: "usage.pricing_refresh".into(),
                params,
            };
            let old_request = request(
                "old",
                json!({"proxyMode":"direct","endpointUrl":format!("http://{address}/prices")}),
            );
            let old_service = service.clone();
            let old = std::thread::spawn(move || {
                old_service.execute(
                    &AuthenticatedPrincipal::desktop_human("main", super::super::store::now_ms()),
                    old_request,
                )
            });
            seen.recv_timeout(Duration::from_secs(3)).unwrap();
            if revoke {
                service
                    .on_vault_locked(super::super::store::now_ms())
                    .unwrap();
                service.on_vault_unlocked();
            } else {
                let clear = service.execute(
                    &AuthenticatedPrincipal::desktop_human("main", super::super::store::now_ms()),
                    request("clear", json!({"proxyMode":"direct","endpointUrl":null})),
                );
                assert!(clear.ok, "{clear:?}");
            }
            release.send(()).unwrap();
            let result = old.join().unwrap();
            server.join().unwrap();
            assert!(!result.ok);
            let error = result.error.unwrap();
            assert_eq!(
                error.code,
                if revoke {
                    ErrorCode::VaultLocked
                } else {
                    ErrorCode::Conflict
                }
            );
            service.with_store(|s| {
                let late: bool = s.conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM usage_pricing_table WHERE pricing_version='late-fixture')",
                    [],|r|r.get(0),
                ).unwrap();
                assert!(!late);
                Ok(())
            }).unwrap();
        }
    }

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
