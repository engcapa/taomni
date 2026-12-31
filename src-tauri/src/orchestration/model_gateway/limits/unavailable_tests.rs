use super::*;
use crate::orchestration::model_gateway::limits::tests::login;

fn subject(provider: &str) -> Scope {
    Scope::new(&login(provider, "one", 1)).unwrap()
}

fn issue(scope: &Scope, code: u16, now: i64, seconds: &str) -> Outage {
    let mut headers = HeaderMap::new();
    headers.insert("retry-after", seconds.parse().unwrap());
    scope.outage(code, &headers, now).unwrap()
}

#[test]
fn r1241_only_service_unavailable_and_claude_overload_match_their_own_transport() {
    for provider in ["google-gemini", "claude-code", "codex"] {
        let scope = subject(provider);
        for status in 100..=599 {
            assert_eq!(
                scope.outage(status, &HeaderMap::new(), 100).is_some(),
                status == 503 || (provider == "claude-code" && status == 529)
            );
        }
    }
    assert!(!recognized("other", 503));
}

#[test]
fn r1241_unavailable_bounds_seconds_and_dates_and_keeps_the_later_explicit_wait() {
    let code = subject("codex");
    let claude = subject("claude-code");
    let mut headers = HeaderMap::new();
    let date = "Sun, 06 Nov 1994 08:49:37 GMT";
    let now = chrono::DateTime::parse_from_rfc2822(date)
        .unwrap()
        .timestamp_millis()
        - 1000;
    for raw in [
        "invalid",
        "-1",
        "0",
        "2678401",
        "1,2",
        "9223372036854775807",
        "1.2",
    ] {
        assert!(issue(&code, 503, now, raw).after.is_none());
    }
    assert!(issue(&code, 503, i64::MAX, "1").after.is_none());
    headers.insert("retry-after", date.parse().unwrap());
    headers.insert("retry-after-ms", "2500".parse().unwrap());
    assert_eq!(
        code.outage(503, &headers, now).unwrap().after,
        Some(now + 2500)
    );
    assert_eq!(
        claude.outage(529, &headers, now).unwrap().after,
        Some(now + 1000)
    );
    headers.insert("retry-after", "30".parse().unwrap());
    assert_eq!(
        code.outage(503, &headers, now).unwrap().after,
        Some(now + 30_000)
    );
    headers.append("retry-after-ms", "300".parse().unwrap());
    assert_eq!(
        code.outage(503, &headers, now).unwrap().after,
        Some(now + 30_000)
    );
    headers.append("retry-after", "7".parse().unwrap());
    assert!(code.outage(503, &headers, now).unwrap().after.is_none());
}

#[test]
fn r1241_outage_keeps_quota_and_wait_across_rotation_then_needs_one_fresh_grant() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let scope = subject("codex");
    let next = Scope::new(&login("codex", "one", 2)).unwrap();
    let other = Scope::new(&login("codex", "two", 1)).unwrap();
    owner
        .commit(|s| {
            let initial = scope.review(s, &owner, 100)?;
            let revision = scope.observe(
                s,
                "original",
                &Signal {
                    at: 120,
                    after: Some(20_000),
                },
            )?;
            scope.classify(s, &revision, Kind::Quota, 121)?;
            scope.unavailable(s, issue(&scope, 503, 200, "1"))?;
            let hold = scope.project(s, &owner, 1200)?;
            assert_eq!(hold["outage"], json!({"status":503, "seenAtMs":200}));
            assert_eq!(hold["cause"], "quota");
            assert_eq!(hold["retryAtMs"], 20_000);
            assert_eq!(hold["phase"], "waiting");
            assert!(scope.consume(s, &owner, &initial, "late", 1200).is_err());
            assert!(next.admit(s, "task", 1200).is_err());
            assert!(waiting(s, "task", 19_999)?);
            assert!(scope.decide(s, &owner, true, 19_999).is_err());
            assert!(scope.admit(s, "task", 20_000).is_err());
            other.admit(s, "new", 1200)?;
            subject("claude-code").admit(s, "other-api", 1200)?;
            assert_eq!(next.project(s, &owner, 20_000)?["phase"], "review");
            next.decide(s, &owner, true, 20_000)?;
            assert!(scope.review(s, &owner, 20_001).is_err());
            let permit = next.review(s, &owner, 20_001)?;
            next.consume(s, &owner, &permit, "new-operation", 20_001)?;
            assert!(next.consume(s, &owner, &permit, "copy", 20_001).is_err());
            next.finish(s, "new-operation", true, 20_002)?;
            assert_eq!(scope.project(s, &owner, 20_003)?, Value::Null);
            Ok(())
        })
        .unwrap();
}

#[test]
fn r1241_retry_and_late_trial_success_cannot_clear_a_newer_restriction() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let scope = subject("claude-code");
    owner
        .commit(|s| {
            scope.unavailable(s, issue(&scope, 529, 100, "1"))?;
            scope.decide(s, &owner, true, 1_100)?;
            let old = scope.review(s, &owner, 1_101)?;
            scope.consume(s, &owner, &old, "checking", 1_101)?;
            scope.unavailable(s, issue(&scope, 503, 1_102, "1"))?;
            scope.finish(s, "checking", true, 1_103)?;
            let hold = scope.project(s, &owner, 1_103)?;
            assert_eq!(hold["phase"], "waiting");
            assert_eq!(hold["outage"]["status"], 503);
            scope.unavailable(s, issue(&scope, 529, 1000, "5"))?;
            let updated = scope.project(s, &owner, 2102)?;
            assert_eq!(updated["retryAtMs"], 6000);
            assert_eq!(updated["outage"], hold["outage"]);
            assert_eq!(updated["observedAtMs"], 1102);
            let revision = scope.observe(
                s,
                "later",
                &Signal {
                    at: 6200,
                    after: Some(6500),
                },
            )?;
            scope.classify(s, &revision, Kind::Rate, 6201)?;
            let pending = scope.project(s, &owner, 6500)?;
            assert_eq!(pending["outage"], updated["outage"]);
            assert_eq!(pending["cause"], "rate");
            assert_eq!(pending["phase"], "review");
            assert!(scope.admit(s, "another", 999_999).is_err());
            Ok(())
        })
        .unwrap();
}

#[test]
fn r1241_expired_retry_time_on_a_manual_hold_cannot_poison_the_following_response() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let scope = subject("claude-code");
    owner
        .commit(|s| {
            scope.unavailable(s, issue(&scope, 529, 200, "1"))?;
            scope.observe(
                s,
                "r",
                &Signal {
                    at: 1300,
                    after: None,
                },
            )?;
            let follow = scope.project(s, &owner, 1301)?;
            assert!(follow["retryAtMs"].is_null());
            assert_eq!(follow["outage"]["status"], 529);
            assert_eq!(follow["phase"], "review");
            scope.decide(s, &owner, true, 1302)?;
            scope.unavailable(s, issue(&scope, 503, 1400, "invalid"))?;
            assert!(scope.review(s, &owner, 1400).is_err());
            assert_eq!(scope.project(s, &owner, 1401)?["phase"], "review");
            Ok(())
        })
        .unwrap();
}

#[test]
fn r1241_google_read_fence_survives_an_outage_without_turning_it_into_a_new_quota_read() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let scope = subject("google-gemini");
    owner
        .commit(|s| {
            let revision = scope.observe(
                s,
                "g",
                &Signal {
                    at: 10,
                    after: None,
                },
            )?;
            scope.unavailable(s, issue(&scope, 503, 20, "invalid"))?;
            let pending = scope.project(s, &owner, 30)?;
            assert_eq!(pending["phase"], "reading");
            assert!(scope.decide(s, &owner, true, 30).is_err());
            scope.google_details(s, &revision, None, 31)?;
            let hold = scope.project(s, &owner, 32)?;
            assert_eq!(hold["outage"]["status"], 503);
            assert_eq!(hold["phase"], "review");
            assert_eq!(hold["cause"], "unknown");
            Ok(())
        })
        .unwrap();
}

#[test]
fn r1241_untrusted_or_automatic_outage_records_are_never_usable() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let scope = subject("google-gemini");
    owner
        .commit(|s| {
            scope.unavailable(s, issue(&scope, 503, 200, "1"))?;
            let value: Value = read(s, &scope.key())?.unwrap();
            for (status, seen, manual) in [
                (529, 200, true),
                (503, 201, true),
                (503, 0, true),
                (503, 200, false),
            ] {
                let mut changed = value.clone();
                changed["manual"] = json!(manual);
                changed["outage"] = json!({"status":status,"seenAtMs":seen});
                save(s, &scope.key(), changed, 300)?;
                assert!(scope.review(s, &owner, 5000).is_err());
                assert!(scope.project(s, &owner, 5000).is_err());
            }
            Ok(())
        })
        .unwrap();
}
