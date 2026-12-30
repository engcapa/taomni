use super::*;
use crate::orchestration::model_gateway::limits::{OrchestrationService, Signal, tests::login};
use serde_json::{Value, json};

fn status(details: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"error":{
        "code":429,"status":"RESOURCE_EXHAUSTED",
        "message":"Please retry in 1s for project PRIVATE",
        "details":details
    }}))
    .unwrap()
}

fn quota() -> Value {
    json!({"@type":"type.googleapis.com/google.rpc.QuotaFailure",
        "violations":[{"quotaId":"example","quotaMetric":"example.dev/tokens",
            "quotaDimensions":{"model":"example","location":"global"},"quotaValue":"1"}]})
}

fn retry(delay: &str) -> Value {
    json!({"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":delay})
}

fn scope() -> Scope {
    Scope::new(&login("google-gemini", "one", 1)).unwrap()
}

#[test]
fn r1031_proto_duration_rounds_up_at_nanosecond_precision_and_preserves_a_bounded_wait() {
    for (raw, ms) in [
        ("1s", 1000),
        ("0.000000001s", 1),
        ("0.000999999s", 1),
        ("2.900000001s", 2901),
        ("1.000000000s", 1000),
        ("24.35s", 24350),
        ("2678399.999999999s", MAX_DELAY_MS),
        ("2678400s", MAX_DELAY_MS),
    ] {
        assert_eq!(duration_ms(raw), Some(ms), "{raw}");
    }
    for invalid in [
        "",
        "0s",
        "0.000000000s",
        "3.s",
        ".1s",
        "03s",
        "-1s",
        "+2s",
        " 1s",
        "10ms",
        "1.1.1s",
        "1e1s",
        "12s ",
        "0.1234567891s",
        "1.0000000000s",
        "1.0S",
        "NaNs",
        "2678400.000000001s",
        "18446744073709551616s",
    ] {
        assert_eq!(duration_ms(invalid), None, "{invalid}");
    }
}

#[test]
fn r1031_only_typed_google_quota_and_retry_details_are_used_without_message_inference() {
    let help = json!({"@type":"type.googleapis.com/google.rpc.Help","links":[{"url":"https://invalid.example"}]});
    let bytes = status(json!([help, quota(), retry("23.000002s")]));
    assert_eq!(
        parse(&bytes),
        Some(Details {
            quota: true,
            delay_ms: Some(23001)
        })
    );
    assert_eq!(
        parse(&status(json!([quota()]))),
        Some(Details {
            quota: true,
            delay_ms: None
        })
    );
    assert_eq!(
        parse(&status(json!([retry("1s")]))),
        Some(Details {
            quota: false,
            delay_ms: Some(1000)
        })
    );
    for bad in [
        json!([]),
        json!([retry("1s"), retry("2s")]),
        json!([quota(), quota()]),
        json!([retry("0.0s"), quota()]),
        json!([{"@type":"google.rpc.RetryInfo","retryDelay":"9s"}]),
        json!([{"@type":"type.googleapis.com/google.rpc.QuotaFailure","violations":[]}]),
        json!([{"@type":"type.googleapis.com/google.rpc.QuotaFailure","violations":[{"description":"credit"}]}]),
        json!([{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":2}]),
        json!({"type":"insufficient_quota"}),
    ] {
        assert_eq!(parse(&status(bad)), None);
    }
    let valid = String::from_utf8(bytes).unwrap();
    for changed in [
        valid.replace("RESOURCE_EXHAUSTED", "UNAVAILABLE"),
        valid.replace("429", "503"),
        valid.replace("429", r#""429""#),
        valid.replace(r#""code":429"#, r#""code":429,"code":429"#),
        valid.replace(r#""retryDelay":"#, r#""retryDelay":"99s","retryDelay":"#),
        valid.replace(r#""@type":"#, r#""@type":"different","@type":"#),
    ] {
        assert_eq!(parse(changed.as_bytes()), None);
    }
}

#[test]
fn r1031_body_completion_fences_new_admission_while_two_429s_finish_in_reverse_order() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let g = scope();
    owner
        .commit(|s| {
            let a = g.observe(
                s,
                "old",
                &Signal {
                    at: 100,
                    after: None,
                },
            )?;
            assert_eq!(g.project(s, &owner, 101)?["phase"], "reading");
            assert!(g.decide(s, &owner, true, 101).is_err());
            let b = g.observe(
                s,
                "new",
                &Signal {
                    at: 102,
                    after: Some(105),
                },
            )?;
            g.google_details(s, &b, parse(&status(json!([retry("1s")]))), 103)?;
            assert!(g.decide(s, &owner, true, 1104).is_err());
            g.google_details(s, &a, parse(&status(json!([quota(), retry("9s")]))), 1105)?;
            let read = g.project(s, &owner, 1106)?;
            assert_eq!(read["retryAtMs"], 10105);
            assert_eq!(read["cause"], "resourceQuota");
            assert_eq!(read["phase"], "waiting");
            assert_eq!(read["observedAtMs"], 102);
            g.google_details(s, &a, parse(&status(json!([retry("99s")]))), 1107)?;
            assert_eq!(g.project(s, &owner, 1108)?, read);
            assert!(g.admit(s, "queued", 10104).is_err());
            assert!(g.review(s, &owner, 10105).is_err());
            assert_eq!(g.project(s, &owner, 10105)?["phase"], "review");
            g.decide(s, &owner, true, 10105)?;
            let stamp = g.review(s, &owner, 10106)?;
            let rotated = Scope::new(&login("google-gemini", "one", 2))?;
            assert!(rotated.review(s, &owner, 10107).is_err());
            g.consume(s, &owner, &stamp, "one-check", 10108)?;
            assert!(g.consume(s, &owner, &stamp, "second-check", 10109).is_err());
            Ok(())
        })
        .unwrap();
}

#[test]
fn r1031_crashed_detail_read_never_clears_a_hold_or_reactivates_after_owner_approval() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let g = scope();
    owner
        .commit(|s| {
            let token = g.observe(
                s,
                "a",
                &Signal {
                    at: 100,
                    after: None,
                },
            )?;
            assert!(g.decide(s, &owner, true, 100 + READ_FENCE_MS - 1).is_err());
            let now = 100 + READ_FENCE_MS;
            assert_eq!(g.project(s, &owner, now)?["phase"], "review");
            assert!(g.admit(s, "child", now).is_err());
            g.decide(s, &owner, true, now)?;
            let approved = g.project(s, &owner, now)?;
            assert_eq!(approved["phase"], "armed");
            g.google_details(
                s,
                &token,
                parse(&status(json!([quota(), retry("7s")]))),
                now + 1,
            )?;
            assert_eq!(g.project(s, &owner, now + 1)?, approved);
            Ok(())
        })
        .unwrap();
}

#[test]
fn r1031_google_evidence_never_shortens_headers_or_changes_an_unrelated_provider() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let g = scope();
    let other = Scope::new(&login("codex", "one", 1)).unwrap();
    owner
        .commit(|s| {
            let token = g.observe(
                s,
                "a",
                &Signal {
                    at: 100,
                    after: Some(90000),
                },
            )?;
            assert!(g.classify(s, &token, Kind::Rate, 101).is_err());
            assert!(
                other
                    .google_details(s, &token, parse(&status(json!([quota()]))), 101)
                    .is_err()
            );
            g.google_details(s, &token, parse(&status(json!([retry("1s")]))), 102)?;
            let view = g.project(s, &owner, 103)?;
            assert_eq!(view["retryAtMs"], 90000);
            assert_eq!(view["cause"], "unknown");
            assert!(g.review(s, &owner, 90000).is_err());
            other.admit(s, "unrelated", 150)?;
            assert!(other.project(s, &owner, 150)?.is_null());
            Ok(())
        })
        .unwrap();
}
