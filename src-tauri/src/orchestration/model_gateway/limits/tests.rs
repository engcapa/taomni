use super::*;
use crate::orchestration::billing_identity::Identity;
use axum::http::HeaderMap;

pub(super) fn login(provider: &str, account: &str, generation: i64) -> Login {
    Login {
        identity: Identity {
            provider: provider.into(),
            account: account.into(),
            issuer: "issuer".into(),
            key_id: "kid".into(),
            generation,
            instance: format!("client{generation}"),
            proof_id: format!("p{generation}"),
        },
        witness: format!("secret{generation}"),
        slot: Some(format!("broker-{generation}")),
        ceiling: None,
    }
}

#[test]
fn r162_retry_after_uses_only_bounded_unambiguous_provider_instructions() {
    let now = 1_730_000_000_000;
    let mut headers = HeaderMap::new();
    headers.insert("x-ratelimit-reset-requests", "1s".parse().unwrap());
    headers.insert("x-ratelimit-remaining-requests", "0".parse().unwrap());
    assert_eq!(Signal::read(&headers, true, now).after, None);
    headers.insert("retry-after", "24".parse().unwrap());
    assert_eq!(Signal::read(&headers, false, now).after, Some(now + 24000));
    headers.insert("retry-after-ms", "1400".parse().unwrap());
    assert_eq!(Signal::read(&headers, true, now).after, Some(now + 1400));
    assert_eq!(Signal::read(&headers, false, now).after, Some(now + 24000));
    headers.append("retry-after-ms", "2200".parse().unwrap());
    assert_eq!(Signal::read(&headers, true, now).after, None);
    headers.remove("retry-after-ms");
    for value in [
        "-1",
        "0",
        "1.5",
        "30, 31",
        "2678401",
        "9223372036854775807",
        "later",
    ] {
        headers.insert("retry-after", value.parse().unwrap());
        assert_eq!(Signal::read(&headers, true, now).after, None);
    }
    let time = "Tue, 15 Nov 1994 08:12:31 GMT";
    let at = chrono::DateTime::parse_from_rfc2822(time)
        .unwrap()
        .timestamp_millis();
    headers.insert("retry-after", time.parse().unwrap());
    assert_eq!(Signal::read(&headers, true, at - 504).after, Some(at));
    assert_eq!(Signal::read(&headers, false, at - 504).after, None);
    assert_eq!(Signal::read(&headers, true, at).after, None);
    assert_eq!(Signal::read(&headers, true, i64::MAX).after, None);
    for (body, endpoint, kind) in [
        (
            r#"{"error":{"type":"rate_limit_error","details":{"error_code":"enforced_spend_limit_reached"}}}"#,
            false,
            Kind::Quota,
        ),
        (
            r#"{"error":{"type":"rate_limit_error","details":{"error_code":"unrecognized"}}}"#,
            false,
            Kind::Unknown,
        ),
        (
            r#"{"error":{"type":"rate_limit_error","code":"slow_down"}}"#,
            true,
            Kind::Rate,
        ),
        (
            r#"{"error":{"type":"rate_limit_error"}}"#,
            false,
            Kind::Rate,
        ),
        (
            r#"{"error":{"type":"tokens","code":"rate_limit_exceeded"}}"#,
            true,
            Kind::Rate,
        ),
        (
            r#"{"error":{"code":"organization_spend_limit_exceeded","message":"private"}}"#,
            true,
            Kind::Quota,
        ),
        (
            r#"{"error":{"code":"insufficient_quota","type":"rate_limit_error"}}"#,
            true,
            Kind::Quota,
        ),
        (
            r#"{"error":{"code":"other","type":"rate_limit_error"}}"#,
            true,
            Kind::Unknown,
        ),
        (
            r#"{"error":{"code":"rate_limit_exceeded","code":"insufficient_quota"}}"#,
            true,
            Kind::Unknown,
        ),
        (r#"{"message":"rate_limit_exceeded"}"#, true, Kind::Unknown),
        (r#"{}"#, false, Kind::Unknown),
    ] {
        assert_eq!(signal::classify(body.as_bytes(), endpoint), kind);
    }
}

#[test]
fn r162_holds_follow_one_account_but_permissions_do_not_survive_rotation() {
    let service = OrchestrationService::open_in_memory("g").unwrap();
    let scope = Scope::new(&login("codex", "acct-a", 1)).unwrap();
    let other = Scope::new(&login("codex", "acct-b", 1)).unwrap();
    let rotated = Scope::new(&login("codex", "acct-a", 2)).unwrap();
    let separate = Scope::new(&login("claude-code", "acct-a", 1)).unwrap();
    service
        .commit(|s| {
            let initial = scope.review(s, &service, 50)?;
            let revision = scope.observe(
                s,
                "r",
                &Signal {
                    at: 100,
                    after: Some(200),
                },
            )?;
            assert!(scope.review(s, &service, 200).is_err());
            scope.classify(s, &revision, Kind::Rate, 104)?;
            assert!(scope.admit(s, "queued", 199).is_err());
            assert!(scope.decide(s, &service, true, 199).is_err());
            assert!(other.admit(s, "queued", 199).is_err());
            assert!(rotated.admit(s, "queued", 199).is_err());
            other.admit(s, "independent", 199)?;
            separate.admit(s, "independent", 199)?;
            assert!(scope.consume(s, &service, &initial, "late", 200).is_err());
            rotated.admit(s, "queued", 200)?;
            assert_eq!(scope.project(s, &service, 200)?, Value::Null);

            let revision = scope.observe(
                s,
                "q",
                &Signal {
                    at: 400,
                    after: Some(501),
                },
            )?;
            scope.classify(s, &revision, Kind::Quota, 401)?;
            assert!(scope.admit(s, "queued", 501).is_err());
            assert_eq!(scope.project(s, &service, 501)?["phase"], "review");
            scope.decide(s, &service, true, 501)?;
            assert!(scope.review(s, &service, 501)?.trial);
            assert_eq!(rotated.project(s, &service, 502)?["phase"], "review");
            assert!(rotated.admit(s, "queued", 502).is_err());
            assert!(scope.admit(s, "queued", 501 + TTL).is_err());
            assert!(scope.review(s, &service, 499).is_err());
            Ok(())
        })
        .unwrap();
}

#[test]
fn r162_stale_classification_and_unrelated_success_cannot_clear_unknown_or_pending_holds() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let scope = Scope::new(&login("claude-code", "acct-a", 1)).unwrap();
    owner
        .commit(|s| {
            let earlier = scope.observe(
                s,
                "earlier",
                &Signal {
                    at: 100,
                    after: None,
                },
            )?;
            let later = scope.observe(
                s,
                "later",
                &Signal {
                    at: 103,
                    after: Some(120),
                },
            )?;
            scope.classify(s, &earlier, Kind::Rate, 105)?;
            scope.classify(s, &later, Kind::Rate, 106)?;
            assert!(scope.review(s, &owner, 121).is_err());
            scope.finish(s, "not-the-trial", true, 122)?;
            scope.decide(s, &owner, true, 130)?;
            let old = scope.review(s, &owner, 131)?;
            scope.decide(s, &owner, false, 132)?;
            scope.decide(s, &owner, true, 133)?;
            assert!(scope.consume(s, &owner, &old, "replayed", 134).is_err());
            let stamp = scope.review(s, &owner, 135)?;
            scope.consume(s, &owner, &stamp, "probe", 136)?;
            assert!(scope.consume(s, &owner, &stamp, "extra", 137).is_err());
            let other = scope.observe(
                s,
                "additional",
                &Signal {
                    at: 138,
                    after: Some(177),
                },
            )?;
            scope.finish(s, "probe", true, 139)?;
            scope.classify(s, &other, Kind::Quota, 140)?;
            assert_eq!(scope.project(s, &owner, 188)?["cause"], "quota");
            assert!(scope.review(s, &owner, 500).is_err());
            Ok(())
        })
        .unwrap();
}

#[test]
fn r162_vault_transition_restart_and_backup_remove_checks_and_retain_restrictions() {
    let temp = tempfile::tempdir().unwrap();
    let owner = OrchestrationService::open_persistent(temp.path(), "g").unwrap();
    let scope = Scope::new(&login("codex", "acct-a", 1)).unwrap();
    owner
        .commit(|s| {
            scope.observe(
                s,
                "r",
                &Signal {
                    at: 100,
                    after: None,
                },
            )?;
            scope.decide(s, &owner, true, 120)
        })
        .unwrap();
    let backup = temp.path().join("copy.sqlite");
    owner
        .store_guard()
        .unwrap()
        .backup_to_path(&backup)
        .unwrap();
    let copy = rusqlite::Connection::open(backup).unwrap();
    let keys: Vec<String> = copy
        .prepare("SELECT key FROM settings WHERE key GLOB 'provider.*.v1.*'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert!(keys.contains(&scope.key()));
    assert!(!keys.contains(&scope.permit()));
    owner.on_vault_locked(121).unwrap();
    owner.on_vault_unlocked();
    owner
        .commit(|s| {
            assert!(scope.admit(s, "held", 122).is_err());
            scope.decide(s, &owner, true, 123)
        })
        .unwrap();
    drop(owner);
    let again = OrchestrationService::open_persistent(temp.path(), "g").unwrap();
    let s = again.store_guard().unwrap();
    assert!(scope.review(&s, &again, 124).is_err());
    assert!(read::<Permit>(&s, &scope.permit()).unwrap().is_none());
    assert_eq!(scope.project(&s, &again, 124).unwrap()["phase"], "review");
}
