use super::*;

use crate::proxy::AppProxyConfig;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Weak, mpsc};
use std::time::Duration;

fn delayed_pricing_proxy(
    version: &'static str,
) -> (
    u16,
    mpsc::Receiver<()>,
    mpsc::Sender<()>,
    std::thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (seen_tx, seen_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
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
        // Absolute request-target proves the request really used the proxy.
        assert!(header.starts_with(b"GET http://127.0.0.1:"));
        assert!(header.ends_with(b"\r\n\r\n"));
        seen_tx.send(()).unwrap();
        release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let mut rates = super::super::pricing_table::default_pricing_rates();
        for rate in &mut rates {
            rate.pricing_version = version.into();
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
    (port, seen_rx, release_tx, server)
}

fn manual_proxy(port: u16) -> AppProxyConfig {
    AppProxyConfig {
        enabled: true,
        host: "127.0.0.1".into(),
        port,
        ..Default::default()
    }
}

fn service_with_settings(
    path: std::path::PathBuf,
    proxy_db: Option<std::path::PathBuf>,
) -> Arc<OrchestrationService> {
    service_with_settings_vault(path, proxy_db, Weak::new())
}

fn service_with_settings_vault(
    path: std::path::PathBuf,
    proxy_db: Option<std::path::PathBuf>,
    vault: Weak<crate::vault::Vault>,
) -> Arc<OrchestrationService> {
    let mut service = OrchestrationService::open_in_memory("settings-race").unwrap();
    service.live_reads = Some(super::super::live_reads::LiveReads {
        db: Weak::new(),
        storage: Weak::new(),
        sftp: Weak::new(),
        lsp: Weak::new(),
        dap: Weak::new(),
        vault,
        proxy_db,
        settings_proxy_path: path,
    });
    Arc::new(service)
}

fn start_pricing_refresh(
    service: Arc<OrchestrationService>,
    id: &'static str,
    params: Value,
) -> std::thread::JoinHandle<super::super::contract::OrchestrationResponse> {
    std::thread::spawn(move || {
        let now = super::super::store::now_ms();
        let principal = AuthenticatedPrincipal::desktop_human("main", now);
        service.execute(
            &principal,
            OrchestrationRequest {
                protocol: super::super::contract::ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: id.into(),
                command: "usage.pricing_refresh".into(),
                params,
            },
        )
    })
}

fn settings_params() -> Value {
    json!({"proxyMode":"settings","endpointUrl":"http://127.0.0.1:9/prices"})
}

#[test]
fn r47_settings_proxy_save_clear_switch_and_aba_reject_late_price_without_new_refresh() {
    for change in ["edit", "clear", "session", "aba"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("proxy.json");
        let db_path = dir.path().join("sessions.sqlite");
        let db = rusqlite::Connection::open(&db_path).unwrap();
        crate::session::db::init_db(&db).unwrap();
        db.execute(
            "INSERT INTO sessions(id,name,session_type,host,port,created_at,updated_at) VALUES ('other-proxy','Other Proxy','Proxy','127.0.0.1',1,1,1)",
            [],
        ).unwrap();
        let service = service_with_settings(path.clone(), Some(db_path.clone()));
        let (port, seen, release, server) = delayed_pricing_proxy("obsolete-settings");
        let old_config = manual_proxy(port);
        old_config.save(&path).unwrap();
        let old = start_pricing_refresh(service.clone(), "settings-old", settings_params());
        seen.recv_timeout(Duration::from_secs(3)).unwrap();
        let mut changed = old_config.clone();
        match change {
            "edit" | "aba" => changed.port = if port == 1 { 2 } else { 1 },
            "clear" => changed = AppProxyConfig::default(),
            "session" => {
                changed.mode = "session".into();
                changed.session_id = "other-proxy".into();
            }
            _ => unreachable!(),
        }
        changed.save(&path).unwrap();
        if change == "session" {
            let route =
                SettingsProxySnapshot::capture(path.clone(), Some(db_path), Weak::new()).unwrap();
            assert_eq!(route.resolved_url().as_deref(), Some("http://127.0.0.1:1"));
        }
        if change == "aba" {
            old_config.save(&path).unwrap();
        }
        // No new pricing command was issued. The Settings save alone fences
        // the old HTTP reply, including a return to the exact old config.
        release.send(()).unwrap();
        assert_eq!(
            old.join().unwrap().error.unwrap().code,
            ErrorCode::Conflict,
            "{change}"
        );
        server.join().unwrap();
        service.with_store(|store| {
            let published: bool = store.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM usage_pricing_table WHERE pricing_version='obsolete-settings')",
                [], |row| row.get(0)).unwrap();
            assert!(!published, "{change}");
            Ok(())
        }).unwrap();
    }
}

#[test]
fn r47_settings_proxy_dependency_session_and_vault_aba_reject_late_price() {
    for change in ["session", "credential"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("proxy.json");
        let db_path = dir.path().join("sessions.sqlite");
        let db = rusqlite::Connection::open(&db_path).unwrap();
        crate::session::db::init_db(&db).unwrap();
        let (port, seen, release, server) = delayed_pricing_proxy("old-dependent-route");
        let mut config = manual_proxy(port);
        let mut vault = None;
        let mut entry = None;
        if change == "session" {
            db.execute("INSERT INTO sessions(id,name,session_type,host,port,created_at,updated_at) VALUES ('linked','Linked Proxy','Proxy','127.0.0.1',?1,1,1)",[port]).unwrap();
            config.mode = "session".into();
            config.session_id = "linked".into();
        } else {
            let owner =
                Arc::new(crate::vault::Vault::open(&dir.path().join("vault.sqlite")).unwrap());
            owner.init("fixture-only-master-password").unwrap();
            let stored = owner.put("proxy", "local fixture", "a").unwrap();
            config.username = "fixture".into();
            config.password_ref = stored.reference;
            entry = Some(stored.id);
            vault = Some(owner);
        }
        config.save(&path).unwrap();
        let service = service_with_settings_vault(
            path.clone(),
            Some(db_path),
            vault.as_ref().map(Arc::downgrade).unwrap_or_default(),
        );
        let old = start_pricing_refresh(service.clone(), "settings-dependent", settings_params());
        seen.recv_timeout(Duration::from_secs(3)).unwrap();
        if change == "session" {
            let original = crate::session::db::get_session(&db, "linked").unwrap();
            let mut edited = original.clone();
            edited.port = if port == 1 { 2 } else { 1 };
            crate::session::db::save_session(&db, &edited).unwrap();
            crate::session::db::save_session(&db, &original).unwrap();
        } else {
            let owner = vault.as_ref().unwrap();
            let id = entry.as_deref().unwrap();
            owner.update(id, "b").unwrap();
            owner.update(id, "a").unwrap();
        }
        release.send(()).unwrap();
        assert_eq!(
            old.join().unwrap().error.unwrap().code,
            ErrorCode::Conflict,
            "{change}"
        );
        server.join().unwrap();
        service.with_store(|store|{
            let exists:bool=store.conn.query_row("SELECT EXISTS(SELECT 1 FROM usage_pricing_table WHERE pricing_version='old-dependent-route')",[],|r|r.get(0)).unwrap();
            assert!(!exists,"{change}");Ok(())
        }).unwrap();
    }
}

#[test]
fn r47_settings_proxy_new_response_publishes_and_old_response_cannot_overwrite_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("proxy.json");
    let service = service_with_settings(path.clone(), None);
    let (old_port, old_seen, old_release, old_server) = delayed_pricing_proxy("old-price");
    manual_proxy(old_port).save(&path).unwrap();
    let old = start_pricing_refresh(service.clone(), "settings-old", settings_params());
    old_seen.recv_timeout(Duration::from_secs(3)).unwrap();

    let (new_port, new_seen, new_release, new_server) = delayed_pricing_proxy("new-price");
    manual_proxy(new_port).save(&path).unwrap();
    let new = start_pricing_refresh(service.clone(), "settings-new", settings_params());
    new_seen.recv_timeout(Duration::from_secs(3)).unwrap();
    new_release.send(()).unwrap();
    let receipt = new.join().unwrap().result.unwrap();
    assert_eq!(receipt["pricingVersion"], "new-price");
    new_server.join().unwrap();
    old_release.send(()).unwrap();
    assert_eq!(old.join().unwrap().error.unwrap().code, ErrorCode::Conflict);
    old_server.join().unwrap();
    service
        .with_store(|store| {
            assert_eq!(
                store.load_latest_pricing(super::super::store::now_ms()).0,
                "new-price"
            );
            let obsolete: bool = store.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM usage_pricing_table WHERE pricing_version='old-price')",
            [], |row| row.get(0)).unwrap();
            assert!(!obsolete);
            Ok(())
        })
        .unwrap();
}

#[test]
fn r47_custom_proxy_refresh_is_independent_of_settings_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("proxy.json");
    let service = service_with_settings(path.clone(), None);
    let (port, seen, release, server) = delayed_pricing_proxy("custom-price");
    AppProxyConfig::default().save(&path).unwrap();
    let refresh = start_pricing_refresh(
        service,
        "custom-refresh",
        json!({
            "proxyMode": "custom",
            "proxyUrl": format!("http://127.0.0.1:{port}"),
            "endpointUrl": "http://127.0.0.1:9/prices",
        }),
    );
    seen.recv_timeout(Duration::from_secs(3)).unwrap();
    manual_proxy(1).save(&path).unwrap();
    release.send(()).unwrap();
    let receipt = refresh.join().unwrap().result.unwrap();
    assert_eq!(receipt["pricingVersion"], "custom-price");
    assert_eq!(receipt["proxyMode"], "custom");
    server.join().unwrap();
}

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
        resolve_and_persist_pricing_route(&mut store, &human, &json!({}), &Ok(None), 100).unwrap();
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
    let invalid = json!({"proxyMode": "direct", "endpointUrl": "http://example.invalid/prices"});
    assert_eq!(
        resolve_and_persist_pricing_route(&mut store, &human, &invalid, &Ok(None), 101)
            .unwrap_err()
            .code,
        ErrorCode::InvalidInput
    );
    let retry =
        resolve_and_persist_pricing_route(&mut store, &human, &json!({}), &Ok(None), 102).unwrap();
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
        resolve_and_persist_pricing_route(&mut store, &human, &json!({}), &Ok(None), 104).unwrap();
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
