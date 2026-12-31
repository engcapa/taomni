use super::*;

#[tokio::test]
async fn r1366_public_copy_has_a_closed_owner_envelope_and_never_accepts_worker_or_profile_requests()
 {
    let f = library();
    let raw = f.raw_copy(inspect());
    assert!(serde_json::from_value::<Request>(raw.clone()).is_err());
    assert!(
        serde_json::from_value::<crate::orchestration::worker_sessions::Request>(raw.clone())
            .is_err()
    );
    assert!(serde_json::from_value::<super::super::super::copy::Request>(raw.clone()).is_ok());
    for key in [
        "profile",
        "request",
        "worker",
        "sessionId",
        "operationId",
        "vaultEpoch",
        "port",
        "address",
    ] {
        let mut bad = raw.clone();
        bad[key] = json!("not accepted");
        assert!(
            f.send_copy(bad, f.service.vault_epoch(), 9, 9, true)
                .is_err()
        );
    }
    for key in [
        "username",
        "host",
        "optionsJson",
        "groupPath",
        "descriptor",
        "passwordRef",
        "name",
        "path",
        "authMethod",
    ] {
        let mut bad = inspect();
        bad["selected"][key] = json!("sensitive");
        assert!(f.copy(bad).is_err());
    }
    for key in ["type", "selected", "label"] {
        let mut bad = inspect();
        bad.as_object_mut().unwrap().remove(key);
        assert!(f.copy(bad).is_err());
    }
    for kind in [
        "list",
        "share",
        "open",
        "session.duplicate",
        "session.create",
        "session.get",
        "connect",
    ] {
        assert!(f.copy(json!({"type":kind})).is_err());
    }
    f.no_write();
}

#[tokio::test]
async fn r1366_source_identity_creation_time_exact_port_name_and_target_must_match() {
    let f = library();
    for (key, value) in [
        ("sessionId", json!("not-a-uuid")),
        ("sessionId", json!(ID.to_uppercase())),
        ("sessionId", json!(Uuid::new_v4().to_string())),
        ("label", json!("atlas")),
        ("label", json!("Dev Atlas")),
        ("createdAt", json!(CREATED + 1)),
        ("createdAt", json!(now_ms())),
        ("createdAt", json!(-1)),
        ("port", json!(80)),
        ("port", json!(5174)),
        ("port", json!(65536)),
        ("port", json!("5173")),
    ] {
        let mut bad = inspect();
        bad["selected"][key] = value;
        assert!(f.copy(bad).is_err());
    }
    for name in [
        "",
        "A/B",
        "ＡＢＣ",
        "Atlas",
        "atlas",
        "Session ",
        "2nd",
        "Āgent",
        "vault:1",
        "1\nName",
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
        "AIza123456789",
        "ghp_1234567890",
        "sk-testtesttest",
    ] {
        let mut bad = inspect();
        bad["label"] = json!(name);
        assert!(f.copy(bad).is_err(), "{name:?}");
    }
    f.no_write();
}

#[tokio::test]
async fn r1366_only_exact_explicitly_tagged_and_protected_editor_bytes_are_eligible() {
    let f = library();
    for value in [
        "{}".into(),
        OPTIONS.replace("public-development", "production"),
        OPTIONS.replace("public-development", "public-development,other"),
        OPTIONS.replace("true", "false"),
        OPTIONS.replace("false", "true"),
        OPTIONS.replace(r#""shortcut":"""#, r#""shortcut":"Ctrl+S""#),
        OPTIONS.replace(r#""customIcon":"""#, r#""customIcon":"*""#),
        OPTIONS.replace(r#""description":"""#, r#""description":"vault:note""#),
        OPTIONS.replacen('{', r#"{"tags":"private","#, 1),
        OPTIONS.replacen('{', r#"{"passwordRef":"vault:key","#, 1),
        OPTIONS.replacen('{', r#"{"networkSettings":{},"#, 1),
        OPTIONS.replace("true}", r#"true,"autoConnect":true}"#),
        format!("{OPTIONS}\0"),
        format!(" {OPTIONS}"),
    ] {
        f.core
            .execute("UPDATE sessions SET options_json=?1", [&value])
            .unwrap();
        assert!(f.copy(inspect()).is_err(), "{value:?}");
    }
    f.no_write();
}

#[tokio::test]
async fn r1366_raw_credential_and_connection_fields_never_pass_fallback_decoders() {
    let f = library();
    for mutation in [
        "session_type='Unknown'",
        "session_type='SSH'",
        "session_type='browser'",
        "group_path='/'",
        "group_path=''",
        "username='root'",
        "username=''",
        "auth_method='None'",
        "auth_method='\"Agent\"'",
        "auth_method='\"Password\"'",
        "auth_method='{\"PrivateKey\":{\"key_path\":\"secret\"}}'",
        "port=5173",
        "port=443",
        "sort_order=1",
        "updated_at=updated_at+1",
        "last_connected_at=0",
        "last_connected_at=created_at",
        "name='Dev · Atlas'",
        "name='Dev Atlas '",
        "host='http://localhost:5173/'",
        "host='http://127.0.0.1:05173/'",
        "host='http://127.0.0.1:5173'",
        "host='https://127.0.0.1:5173/'",
        "host='http://127.0.0.1:5173/#private'",
        "host='http://127.0.0.1:5173/?token=foo'",
        "host='http://user:pass@127.0.0.1:5173/'",
        "host='http://127.0.0.1:5173@proxy/'",
        "host='http://127.0.0.1:5173/private'",
        "host=cast(host as blob)",
    ] {
        db::save_session(&f.core, &editor()).unwrap();
        f.core
            .execute_batch(&format!("UPDATE sessions SET {mutation}"))
            .unwrap();
        assert!(f.copy(inspect()).is_err(), "{mutation}");
    }
    f.no_write();
}

#[tokio::test]
async fn r1366_only_the_original_writer_generation_subscription_and_shell_may_continue() {
    let mut f = library();
    let main = f.service.subscribe("main").unwrap();
    let side = f.service.subscribe("aux").unwrap();
    assert!(main.capabilities.iter().any(|s| s == "session.copyPublic"));
    assert!(!side.capabilities.iter().any(|s| s == "session.copyPublic"));
    assert!(capture(&f.service, "aux").is_err());
    assert!(capture(&f.service, "MAIN").is_err());
    for (key, value) in [
        ("generation", "different"),
        ("subscriptionId", ""),
        ("subscriptionId", &side.subscription_id[..]),
    ] {
        let mut raw = f.raw_copy(inspect());
        raw[key] = json!(value);
        assert!(
            f.send_copy(raw, f.service.vault_epoch(), 9, 9, true)
                .is_err()
        );
    }
    let original = f.copy(inspect()).unwrap();
    let mut counterfeit = f.raw_copy(approve(&original));
    counterfeit["subscriptionId"] = json!(main.subscription_id);
    assert!(
        f.send_copy(counterfeit, f.service.vault_epoch(), 9, 9, true)
            .is_err()
    );
    let pending = f.copy(approve(&original)).unwrap();
    assert!(f.service.unsubscribe_window(&f.subscription, "main"));
    assert!(f.copy(save(&pending)).is_err());
    f.subscription = main.subscription_id;
    assert!(f.copy(save(&pending)).is_err());
    f.no_write();
}

#[tokio::test]
async fn r1366_main_url_plus_live_renderer_and_real_unlock_are_required_before_each_decision() {
    for url in ["tauri://localhost/", "tauri://localhost/index.html"] {
        assert!(harness::origin(url, false));
    }
    for url in [
        "tauri://other/",
        "tauri://localhost/view",
        "tauri://user@localhost/",
        "https://localhost/",
        "http://localhost:1980/",
        "http://127.0.0.1:1980/",
        "file:///index.html",
    ] {
        assert!(!harness::origin(url, false));
    }
    assert!(harness::origin("http://localhost:1980/", true));
    let f = library();
    let epoch = f.service.vault_epoch();
    for (generation, current, unlocked) in [(9, 10, true), (9, 9, false)] {
        assert!(
            f.send_copy(f.raw_copy(inspect()), epoch, generation, current, unlocked)
                .is_err()
        );
        let initial = f.copy(inspect()).unwrap();
        assert!(
            f.send_copy(
                f.raw_copy(approve(&initial)),
                epoch,
                generation,
                current,
                unlocked
            )
            .is_err()
        );
        let plan = f.proposal();
        assert!(
            f.send_copy(
                f.raw_copy(save(&plan)),
                epoch,
                generation,
                current,
                unlocked
            )
            .is_err()
        );
    }
    // A replacement main document is itself current. It cannot spend
    // the previous renderer's review even under an unchanged subscription.
    let plan = f.proposal();
    assert!(
        f.send_copy(f.raw_copy(save(&plan)), epoch, 10, 10, true)
            .is_err()
    );
    assert!(f.copy(save(&plan)).is_err());
    f.no_write();
}

#[tokio::test]
async fn r1366_vault_relock_and_restart_invalidate_previously_issued_copy_tickets() {
    let mut f = library();
    let previous = f.service.vault_epoch();
    let plan = f.proposal();
    f.service.on_vault_locked(now_ms()).unwrap();
    assert!(f.copy(save(&plan)).is_err());
    f.service.on_vault_unlocked();
    f.subscription = f.service.subscribe("main").unwrap().subscription_id;
    assert!(
        f.send_copy(f.raw_copy(save(&plan)), previous, 9, 9, true)
            .is_err()
    );
    assert!(f.copy(save(&plan)).is_err());
    let fresh = f.proposal();
    f.restart();
    assert!(f.copy(save(&fresh)).is_err());
    assert!(f.copy(read_back(&fresh)).is_err());
    f.no_write();
}
