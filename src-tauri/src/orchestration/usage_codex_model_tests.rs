//! An explicit request identifies one charge. Its model must still be observed.
use super::{OrchestrationStore, UsageReference};
use crate::orchestration::{
    contract::OrchestrationError,
    pricing_table::{BUILTIN_PRICE_EFFECTIVE_MS as START, BUILTIN_PRICE_EXPIRY_MS as END},
    usage_ledger::{
        CanonicalUsageInput, DEFAULT_PRICING_VERSION, cache_write::Basis, default_pricing_rates,
    },
    usage_scanner::{CodexCumulativeCursor, parse_codex_jsonl_entry},
};
use serde_json::{Value, json};

const NOW: i64 = START + 100;
fn legacy() -> Value {
    json!({"response_id":"resp","session_id":"session","turn_id":"turn","timestamp_ms":NOW,
        "usage":{"input_tokens":12,"cached_input_tokens":2,"output_tokens":4,"reasoning_output_tokens":3}})
}
fn parse(value: &Value) -> Option<CanonicalUsageInput> {
    parse_codex_jsonl_entry(
        value,
        "acct",
        "file",
        1,
        1,
        &mut CodexCumulativeCursor::default(),
        NOW,
    )?
    .pop()
}
fn named(model: &str) -> CanonicalUsageInput {
    let mut row = legacy();
    row["model"] = json!(model);
    parse(&row).unwrap()
}
fn add(
    store: &mut OrchestrationStore,
    row: &CanonicalUsageInput,
    now: i64,
) -> Result<(), OrchestrationError> {
    store.upsert_measured_usage(row, Basis::Total, now)
}
fn reference(s: &OrchestrationStore) -> UsageReference {
    s.conn
        .query_row("SELECT * FROM usage_records", [], UsageReference::read)
        .unwrap()
}
fn unpriced(s: &OrchestrationStore) {
    let view = s
        .query_usage_summary(None, None, None, 0, NOW + 10)
        .unwrap();
    assert_eq!(
        (
            view.total_tokens,
            view.total_cache_read,
            view.total_reasoning
        ),
        (16, 2, 3)
    );
    assert_eq!(
        (
            view.estimated_records,
            view.reported_records,
            view.pricing_gap_count
        ),
        (0, 0, 1)
    );
    assert_eq!(view.by_model.len(), 1);
    assert_eq!(view.by_model[0]["model"], "unknown");
    assert_eq!(view.by_model[0]["pricingGaps"], 1);
    assert_eq!(view.by_model[0]["records"], 1);
    let evidence = reference(s);
    assert_eq!(evidence.price_quality, "missing_model");
    assert!(evidence.estimate.is_none());
    assert!(!evidence.awaits_responses());
    assert_eq!(evidence.confirmed(s, "codex_jsonl"), None);
}

#[test]
fn r2671_unmodelled_response_has_tokens_but_no_estimate_or_budget_reference() {
    for model in [None, Some(json!(null)), Some(json!("unknown"))] {
        let mut s = OrchestrationStore::open_in_memory("model-gap").unwrap();
        let mut line = legacy();
        if let Some(model) = model {
            line["model"] = model;
        }
        let observation = parse(&line).unwrap();
        add(&mut s, &observation, NOW).unwrap();
        add(&mut s, &observation, NOW + 1).unwrap();
        unpriced(&s);
    }
    for malformed in [
        json!(34),
        json!(false),
        json!(""),
        json!("private model\n"),
        json!({"name":"gpt-5-codex"}),
    ] {
        let mut line = legacy();
        line["model"] = malformed;
        assert!(parse(&line).is_none());
    }
}

#[test]
fn r2672_an_unknown_price_entry_cannot_supply_a_missing_request_model() {
    let mut s = OrchestrationStore::open_in_memory("model-name").unwrap();
    let mut rates = default_pricing_rates();
    rates[0].model_id = "unknown".into();
    for r in &mut rates {
        r.pricing_version = "operator".into();
    }
    s.save_pricing_table("operator", &rates, NOW - 2).unwrap();
    add(&mut s, &parse(&legacy()).unwrap(), NOW).unwrap();
    unpriced(&s);
    let original = reference(&s);
    assert!(original.window.is_some());
    add(&mut s, &named("gpt-5-codex"), NOW + 1).unwrap();
    let fixed = reference(&s);
    assert_eq!(fixed.window, original.window);
    assert_eq!(fixed.price_quality, "unverified_price");
    assert_eq!(fixed.estimate.as_deref(), Some("52750"));
    assert_eq!(fixed.confirmed(&s, "codex_jsonl"), None);
}

#[test]
fn r2673_exact_response_repair_rechecks_original_day_rate_and_verified_model() {
    let mut s = OrchestrationStore::open_in_memory("model-repair").unwrap();
    let unknown = parse(&legacy()).unwrap();
    add(&mut s, &unknown, NOW).unwrap();
    let mut latest = default_pricing_rates();
    for r in &mut latest {
        r.pricing_version = "other".into();
        r.input_nano_per_token = 1;
    }
    s.save_pricing_table("other", &latest, NOW + 1).unwrap();
    let mut proof = named("gpt-5-codex");
    proof.observed_at_ms = NOW + 2;
    add(&mut s, &proof, NOW + 2).unwrap();
    add(&mut s, &unknown, NOW + 3).unwrap();
    let refilled = reference(&s);
    assert_eq!(refilled.version.as_deref(), Some(DEFAULT_PRICING_VERSION));
    assert_eq!(refilled.observed_at, NOW);
    assert_eq!(refilled.model, "gpt-5-codex");
    assert_eq!(refilled.confirmed(&s, "codex_jsonl"), Some(52_750));
    let report = s.query_usage_summary(None, None, None, 0, NOW + 4).unwrap();
    assert_eq!(
        (
            report.total_tokens,
            report.estimated_records,
            report.pricing_gap_count
        ),
        (16, 1, 0)
    );
    assert!(add(&mut s, &named("other-model"), NOW + 4).is_err());
    let mut changed = unknown;
    changed.output = 50;
    assert!(add(&mut s, &changed, NOW + 5).is_err());
    assert_eq!(reference(&s).confirmed(&s, "codex_jsonl"), Some(52_750));
}

#[test]
fn r2673_late_model_cannot_revive_an_expired_reference() {
    let mut s = OrchestrationStore::open_in_memory("model-expired").unwrap();
    add(&mut s, &parse(&legacy()).unwrap(), NOW).unwrap();
    add(&mut s, &named("gpt-5-codex"), END).unwrap();
    let fixed = reference(&s);
    assert_eq!(fixed.observed_at, NOW);
    assert_eq!(fixed.price_quality, "stale_price");
    assert_eq!(fixed.estimate.as_deref(), Some("52750"));
    assert_eq!(fixed.confirmed(&s, "codex_jsonl"), None);
}

#[test]
fn r2674_missing_model_requires_the_same_request_scope_session_and_turn() {
    let mut s = OrchestrationStore::open_in_memory("model-owner").unwrap();
    add(&mut s, &parse(&legacy()).unwrap(), NOW).unwrap();
    for target in ["scope", "session", "turn", "request", "source", "category"] {
        let mut alien = named("gpt-5-codex");
        match target {
            "scope" => alien.account_scope = "other".into(),
            "session" => alien.session_id = "other".into(),
            "turn" => alien.turn_id = Some("other".into()),
            "request" => alien.request_id = Some("other".into()),
            "source" => alien.source_kind = "claude_jsonl".into(),
            _ => alien.category = "advisor".into(),
        }
        assert!(add(&mut s, &alien, NOW + 1).is_err(), "{target}");
        unpriced(&s);
    }
    add(&mut s, &named("gpt-5-codex"), NOW + 2).unwrap();
    assert_eq!(reference(&s).confirmed(&s, "codex_jsonl"), Some(52_750));
}

#[test]
fn r2674_realtime_model_is_only_a_consistency_check_in_both_arrival_orders() {
    let mut live = named("gpt-5-codex");
    live.record_key = "rt:codex:acct:session:resp".into();
    live.source_kind = "realtime_provisional".into();
    live.usage_quality = "provisional".into();
    live.output = 20;
    let missing = parse(&legacy()).unwrap();
    for pair in [[&live, &missing], [&missing, &live]] {
        let mut s = OrchestrationStore::open_in_memory("model-cross").unwrap();
        for item in pair {
            add(&mut s, item, NOW).unwrap();
        }
        unpriced(&s);
        assert!(add(&mut s, &named("other-model"), NOW + 1).is_err());
        unpriced(&s);
        add(&mut s, &named("gpt-5-codex"), NOW + 2).unwrap();
        assert_eq!(reference(&s).confirmed(&s, "codex_jsonl"), Some(52_750));
    }
}
