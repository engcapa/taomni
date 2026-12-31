//! No socket, credential store or provider is involved. Check the same
//! route resolution used before the service releases its writer lock.
use super::super::{
    AuthenticatedPrincipal, OrchestrationStore, read_pricing_route,
    resolve_and_persist_pricing_route, verify_current_route,
};
use super::*;
use serde_json::json;

fn route() -> Value {
    json!({
        "proxyMode":"custom",
        "directMode":false,
        "proxyUrl":"http://127.0.0.1:3128",
        "endpointUrl":"https://prices.example.invalid/rates.json"
    })
}

#[test]
fn r1711_pricing_addresses_reject_userinfo_queries_and_ambiguous_proxy_paths() {
    for raw in [
        "http://name:example@proxy.example.invalid",
        "http://@proxy.example.invalid/",
        "http://proxy.example.invalid:0",
        "http://proxy.example.invalid/path",
        "http://proxy.example.invalid/a/..",
        "socks5h://proxy.example.invalid:1080?example",
        "socks5://proxy.example.invalid:1080#example",
        "http://proxy.example.invalid\\folder",
        "http://proxy.example.invalid\n",
        "ftp://proxy.example.invalid",
    ] {
        assert!(proxy_address(raw).is_err());
    }
    for raw in [
        "https://name:example@prices.example.invalid/list",
        "https://prices.example.invalid/list?",
        "https://prices.example.invalid/list?example",
        "https://prices.example.invalid/list#example",
        "https://prices.example.invalid:0/list",
        "https://prices.example.invalid/\tlist",
        "http://prices.example.invalid/list",
    ] {
        assert!(resolve(&json!({"endpointUrl":raw}), &Value::Null).is_err());
    }
    for raw in [
        "http://127.0.0.1:3128/",
        "https://proxy.example.invalid",
        "socks5h://127.0.0.1:1080",
        "socks5://[::1]:1080",
    ] {
        assert_eq!(proxy_address(raw).unwrap(), raw);
    }
}

#[test]
fn r1712_pricing_bad_edits_preserve_the_original_route_and_pending_receipt() {
    let mut store = OrchestrationStore::open_in_memory("price-address-admission").unwrap();
    let human = AuthenticatedPrincipal::desktop_human("main", 100);
    let first =
        resolve_and_persist_pricing_route(&mut store, &human, &route(), &Ok(None), 100).unwrap();
    let original = read_pricing_route(&store).unwrap();
    for input in [
        json!({"proxyMode":"custom","proxyUrl":""}),
        json!({"proxyMode":"custom","proxyUrl":true}),
        json!({"proxyMode":"custom","proxyUrl":"http://name:example@proxy.example.invalid"}),
        json!({"proxyMode":"direct","proxyUrl":"http://127.0.0.1:1234"}),
        json!({"proxyMode":"settings","directMode":true}),
        json!({"directMode":"yes"}),
        json!({"proxyMode":false}),
        json!({"endpointUrl":"https://prices.example.invalid/price?example"}),
        json!({"endpointUrl":42}),
        json!({"endpoint":"https://prices.example.invalid/ignored"}),
        json!([]),
    ] {
        let rejected =
            resolve_and_persist_pricing_route(&mut store, &human, &input, &Ok(None), 101)
                .unwrap_err();
        assert_eq!(rejected.code, ErrorCode::InvalidInput);
        assert_eq!(read_pricing_route(&store).unwrap(), original);
        verify_current_route(&store, &first).unwrap();
    }
}

#[test]
fn r1713_unsafe_legacy_price_addresses_require_an_explicit_replacement() {
    let mut store = OrchestrationStore::open_in_memory("price-address-repair").unwrap();
    let human = AuthenticatedPrincipal::desktop_human("main", 100);
    for (field, value) in [
        (
            "proxyUrl",
            json!("http://name:example@proxy.example.invalid"),
        ),
        (
            "endpointUrl",
            json!("https://prices.example.invalid/list?example"),
        ),
        ("proxyMode", json!("unknown")),
        ("endpointUrl", json!(true)),
    ] {
        let mut legacy = route();
        legacy[field] = value;
        legacy["routeRevision"] = json!(2);
        legacy["refreshGeneration"] = json!(8);
        store.conn.execute(
            "INSERT OR REPLACE INTO settings(key,value_json,updated_at) VALUES('usage_pricing_route',?1,100)",
            [legacy.to_string()],
        ).unwrap();
        assert!(
            resolve_and_persist_pricing_route(&mut store, &human, &json!({}), &Ok(None), 101)
                .is_err()
        );
        assert_eq!(read_pricing_route(&store).unwrap(), legacy);
        let repaired = resolve_and_persist_pricing_route(
            &mut store,
            &human,
            &json!({"proxyMode":"settings","endpointUrl":null}),
            &Ok(None),
            102,
        )
        .unwrap();
        assert_eq!(repaired.route_revision, 3);
        assert_eq!(repaired.refresh_generation, 9);
        assert!(!repaired.direct && repaired.endpoint.is_none() && repaired.custom_proxy.is_none());
        let stored = read_pricing_route(&store).unwrap();
        assert!(stored["proxyUrl"].is_null() && stored["endpointUrl"].is_null());
        verify_current_route(&store, &repaired).unwrap();
    }
}

#[test]
fn r1714_settings_proxy_stays_out_of_persisted_price_routes_on_retry_and_clear() {
    let mut store = OrchestrationStore::open_in_memory("price-address-retry").unwrap();
    let human = AuthenticatedPrincipal::desktop_human("main", 100);
    let resolved = Ok(Some("http://127.0.0.1:4567".to_owned()));
    let first = resolve_and_persist_pricing_route(
        &mut store,
        &human,
        &json!({"proxyMode":"settings","endpointUrl":"http://[::1]:1234/list"}),
        &resolved,
        100,
    )
    .unwrap();
    let retry =
        resolve_and_persist_pricing_route(&mut store, &human, &json!({}), &resolved, 101).unwrap();
    assert_eq!(retry.effective_proxy, resolved.unwrap());
    assert_eq!(retry.endpoint, first.endpoint);
    assert_eq!(retry.route_revision, first.route_revision);
    assert!(verify_current_route(&store, &first).is_err());
    let saved = read_pricing_route(&store).unwrap();
    assert!(saved["proxyUrl"].is_null());
    assert!(
        resolve_and_persist_pricing_route(
            &mut store,
            &human,
            &json!({}),
            &Err("absent".to_owned()),
            102
        )
        .is_err()
    );
    verify_current_route(&store, &retry).unwrap();
    let clear = resolve_and_persist_pricing_route(
        &mut store,
        &human,
        &json!({"endpointUrl":null}),
        &Ok(None),
        103,
    )
    .unwrap();
    assert!(!clear.direct && clear.endpoint.is_none() && clear.custom_proxy.is_none());
    assert!(verify_current_route(&store, &retry).is_err());
}
