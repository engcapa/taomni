//! Exercise the real shared resolver without starting a browser, reading
//! machine settings or connecting to any provider.
use super::*;
use rusqlite::Connection;

fn session(options: &str) -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE sessions(id TEXT, name TEXT, session_type TEXT, group_path TEXT,
          host TEXT, port INTEGER, username TEXT, auth_method TEXT, options_json TEXT,
          created_at INTEGER, updated_at INTEGER, last_connected_at INTEGER, sort_order INTEGER);",
    )
    .unwrap();
    db.execute(
        "INSERT INTO sessions VALUES('fixture-id','Sample','Proxy',NULL,'proxy.example',3128,
            'fixture-user','\"Password\"',?,0,0,NULL,0)",
        [options],
    )
    .unwrap();
    db
}

#[test]
fn missing_and_disabled_are_direct_but_corrupt_or_incomplete_never_are() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("proxy.json");
    let resolve = || resolve_strict_with_db(&AppProxyConfig::load_strict(&path)?, None, None);
    assert_eq!(resolve().unwrap(), None);
    std::fs::write(
        &path,
        r#"{"enabled":false,"mode":"session","session_id":"gone"}"#,
    )
    .unwrap();
    assert_eq!(resolve().unwrap(), None);
    for data in [
        b"invalid".as_slice(),
        br#"{"enabled":"false"}"#,
        br#"{"enabled":true,"mode":"unknown","host":"proxy.example"}"#,
        br#"{"enabled":true,"mode":"manual","host":""}"#,
        br#"{"enabled":true,"mode":"session","session_id":""}"#,
        br#"{"enabled":true,"mode":"session","session_id":"missing"}"#,
        br#"{"enabled":true,"mode":"manual","host":"proxy.example","kind":"unknown"}"#,
        br#"{"enabled":true,"mode":"manual","host":"proxy.example","password_ref":"vault:missing"}"#,
    ] {
        std::fs::write(&path, data).unwrap();
        assert!(resolve().is_err());
    }
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert!(resolve().is_err());
}

#[test]
fn invalid_or_mixed_endpoint_fields_never_become_more_permissive_at_resolution() {
    for host in [
        "http://proxy.example",
        "user@proxy.example",
        "proxy.example/path",
        "proxy.example:41",
        "proxy.example?query",
        "proxy.example#fragment",
        "proxy.example\ninvalid",
    ] {
        let config = AppProxyConfig {
            enabled: true,
            host: host.into(),
            ..Default::default()
        };
        let reason = resolve_strict_with_db(&config, None, None).unwrap_err();
        assert!(!reason.contains(host));
    }
}

#[test]
fn malformed_session_options_and_missing_credentials_cannot_become_anonymous_http() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::open(&dir.path().join("vault.db")).unwrap();
    for malformed in [
        "not JSON",
        "null",
        r#"{"proxyKind":1}"#,
        r#"{"passwordRef":false}"#,
        r#"{"proxyKind":"bad"}"#,
        r#"{"passwordRef":"raw-secret"}"#,
        r#"{"proxyKind":"socks5","passwordRef":"vault:missing"}"#,
    ] {
        let db = session(malformed);
        let reason = resolve_session_proxy_with_db(&db, &vault, "fixture-id").unwrap_err();
        for private in ["raw-secret", "vault:missing", "fixture-id", "fixture-user"] {
            assert!(!reason.contains(private));
        }
    }
    let db = session("{}");
    let proxy = resolve_session_proxy_with_db(&db, &vault, "fixture-id")
        .unwrap()
        .unwrap();
    assert_eq!(proxy.kind, "http");
    assert!(proxy.password.is_empty());
    assert!(resolve_session_proxy_with_db(&db, &vault, " ").is_err());
    db.execute("UPDATE sessions SET session_type = 'SSH'", [])
        .unwrap();
    assert!(resolve_session_proxy_with_db(&db, &vault, "fixture-id").is_err());
}

#[test]
fn both_saved_session_and_settings_consumers_fail_closed_on_lock_then_recover() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Vault::open(&dir.path().join("vault.db")).unwrap();
    vault.init("fixture-master-key").unwrap();
    let entry = vault.put("proxy_password", "Test", "fixture-only").unwrap();
    let options = serde_json::json!({"proxyKind":"socks5", "passwordRef":entry.reference});
    let db = session(&options.to_string());
    let selected = AppProxyConfig {
        enabled: true,
        mode: "session".into(),
        session_id: "fixture-id".into(),
        host: "unrelated-manual.example".into(),
        ..Default::default()
    };
    let from_session = || resolve_session_proxy_with_db(&db, &vault, "fixture-id");
    let from_config = || resolve_strict_with_db(&selected, Some(&db), Some(&vault));
    for pass in 0..2 {
        let actual = from_config().unwrap().unwrap();
        assert_eq!(actual.host, "proxy.example");
        assert_eq!(actual.kind, "socks5");
        assert_eq!(actual.password, "fixture-only");
        assert_eq!(from_session().unwrap().unwrap(), actual);
        if pass == 0 {
            vault.lock().unwrap();
            assert!(from_session().is_err());
            assert!(from_config().is_err());
            vault.unlock("fixture-master-key").unwrap();
        }
    }
    vault.delete(&entry.id).unwrap();
    assert!(from_config().is_err());
    assert!(from_session().is_err());
}
