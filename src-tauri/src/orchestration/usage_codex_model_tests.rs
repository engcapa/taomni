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

fn stored_response(s: &OrchestrationStore) -> (i64, String, String, String, i64) {
    s.conn.query_row(
        "SELECT count(*) OVER (),turn_id,request_id,source_kind,output_tokens FROM usage_records",
        [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))
    ).unwrap()
}

fn live_response() -> CanonicalUsageInput {
    let mut row = named("gpt-5-codex");
    row.record_key = "rt:codex:acct:session:resp".into();
    row.source_kind = "realtime_provisional".into();
    row.usage_quality = "provisional".into();
    row.output = 20;
    row
}

#[test]
fn r2758_known_model_does_not_authorize_another_turn_to_correct_the_response() {
    let mut s = OrchestrationStore::open_in_memory("confirmed-turn").unwrap();
    let row = named("gpt-5-codex");
    add(&mut s, &row, NOW).unwrap();
    let mut line = legacy();
    line["model"] = json!("gpt-5-codex");
    line["turn_id"] = json!("elsewhere");
    line["usage"]["output_tokens"] = json!(3);
    let foreign = parse(&line).unwrap();
    assert_eq!(foreign.record_key, row.record_key);
    let err = add(&mut s, &foreign, NOW + 1).unwrap_err();
    assert_eq!(err.message_key, "orch.error.usageAttributionMismatch");
    assert_eq!(
        stored_response(&s),
        (1, "turn".into(), "resp".into(), "codex_jsonl".into(), 4)
    );
    let original = reference(&s);
    assert_eq!(original.observed_at, NOW);
    assert_eq!(original.version.as_deref(), Some(DEFAULT_PRICING_VERSION));
    assert_eq!(original.confirmed(&s, "codex_jsonl"), Some(52_750));
}

#[test]
fn r2759_live_and_logged_response_cannot_replace_an_unrelated_turn_in_either_order() {
    let live = live_response();
    let log = named("gpt-5-codex");
    for (prior, incoming) in [(&live, &log), (&log, &live), (&live, &live)] {
        let mut s = OrchestrationStore::open_in_memory("turn-conflict").unwrap();
        add(&mut s, prior, NOW).unwrap();
        let before = stored_response(&s);
        let mut other = incoming.clone();
        other.turn_id = Some("other".into());
        assert_eq!(
            add(&mut s, &other, NOW + 1).unwrap_err().message_key,
            "orch.error.usageAttributionMismatch"
        );
        assert_eq!(stored_response(&s), before);
        let mut rebound = prior.clone();
        rebound.request_id = Some("other".into());
        assert!(add(&mut s, &rebound, NOW + 1).is_err());
        assert_eq!(stored_response(&s), before);
    }
}

fn linked_turns() -> OrchestrationStore {
    let s = OrchestrationStore::open_in_memory("turn-alias").unwrap();
    s.conn.execute_batch("INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
        VALUES('r','project','main','test','human','Codex','v1','active',1);
        INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
        VALUES('t','r','one','Codex','branch','{}','[]','running',1,1);
        INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at)
        VALUES('a','t',1,'Codex','local','wt','g','active',1);
        INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
        VALUES('s','a','codex','1','acct','session','wt',1);
        INSERT INTO reservation_request_links(dispatch_id,reservation_turn_id,local_turn_id,native_turn_id,provider_request_id,created_at_ms)
        VALUES('a','turn-1','','turn','resp',1),('a','turn-1','local','turn','resp',1);").unwrap();
    s
}

#[test]
fn r2759_only_a_single_original_dispatch_request_link_can_explain_two_turn_names() {
    let mut live = live_response();
    live.turn_id = Some("local".into());
    live.dispatch_id = Some("a".into());
    let log = named("gpt-5-codex");
    for pair in [[&live, &log], [&log, &live]] {
        let mut s = linked_turns();
        for row in pair {
            add(&mut s, row, NOW).unwrap();
        }
        assert_eq!(
            stored_response(&s),
            (1, "turn".into(), "resp".into(), "codex_jsonl".into(), 4)
        );
        let owner: String = s
            .conn
            .query_row("SELECT dispatch_id FROM usage_records", [], |r| r.get(0))
            .unwrap();
        assert_eq!(owner, "a");
        assert_eq!(reference(&s).confirmed(&s, "codex_jsonl"), Some(52_750));
    }
    let mut missing = linked_turns();
    add(&mut missing, &live, NOW).unwrap();
    // A missing model still requires the exact turn, even with a proven alias.
    assert!(add(&mut missing, &parse(&legacy()).unwrap(), NOW + 1).is_err());
    assert_eq!(stored_response(&missing).1, "local");
    for sql in [
        "UPDATE sessions SET native_session_ref='other'",
        "UPDATE sessions SET profile_ref='other'",
        "DELETE FROM reservation_request_links",
        "UPDATE reservation_request_links SET provider_request_id='other' WHERE local_turn_id='local'",
        "UPDATE reservation_request_links SET local_turn_id='other' WHERE local_turn_id=''",
        "UPDATE reservation_request_links SET native_turn_id='other' WHERE local_turn_id=''",
        "UPDATE reservation_request_links SET reservation_turn_id='resume-2' WHERE local_turn_id=''",
    ] {
        let mut s = linked_turns();
        add(&mut s, &live, NOW).unwrap();
        s.conn.execute_batch(sql).unwrap();
        assert_eq!(
            add(&mut s, &log, NOW + 1).unwrap_err().message_key,
            "orch.error.usageAttributionMismatch",
            "{sql}"
        );
        assert_eq!(
            stored_response(&s),
            (
                1,
                "local".into(),
                "resp".into(),
                "realtime_provisional".into(),
                20
            )
        );
    }
}

#[test]
fn r2760_the_same_response_name_does_not_change_other_providers_turn_rules() {
    let mut s = OrchestrationStore::open_in_memory("provider-turn").unwrap();
    add(&mut s, &named("gpt-5-codex"), NOW).unwrap();
    let mut other = live_response();
    other.record_key = "rt:claude-code:acct:session:resp".into();
    other.provider_instance = "claude-code".into();
    other.model = "claude-sonnet-4".into();
    other.turn_id = Some("provider-local".into());
    add(&mut s, &other, NOW + 1).unwrap();
    other.record_key = "claude:acct:session:resp".into();
    other.source_kind = "claude_jsonl".into();
    other.usage_quality = "confirmed".into();
    other.turn_id = Some("provider-native".into());
    other.output = 6;
    add(&mut s, &other, NOW + 2).unwrap();
    let rows: (i64, i64, i64) = s
        .conn
        .query_row(
            "SELECT count(*),
            sum(provider_instance='codex' AND turn_id='turn' AND output_tokens=4),
            sum(provider_instance='claude-code' AND turn_id='provider-native' AND output_tokens=6)
         FROM usage_records WHERE request_id='resp' AND usage_quality='confirmed'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(rows, (2, 1, 1));
}

#[test]
fn r2760_one_response_keeps_same_turn_corrections_duplicates_and_missing_turn_backfill() {
    let live = live_response();
    let log = named("gpt-5-codex");
    for rows in [
        [&live, &live, &log],
        [&log, &live, &log],
        [&log, &log, &live],
    ] {
        let mut s = OrchestrationStore::open_in_memory("turn-repeat").unwrap();
        let mut first = rows[0].clone();
        first.turn_id = None;
        add(&mut s, &first, NOW).unwrap();
        for row in rows {
            add(&mut s, row, NOW + 1).unwrap();
        }
        assert_eq!(
            stored_response(&s),
            (1, "turn".into(), "resp".into(), "codex_jsonl".into(), 4)
        );
        assert_eq!(reference(&s).confirmed(&s, "codex_jsonl"), Some(52_750));
        let mut corrected = log.clone();
        corrected.output = 3;
        add(&mut s, &corrected, NOW + 2).unwrap();
        corrected.turn_id = None;
        add(&mut s, &corrected, NOW + 3).unwrap();
        assert_eq!(
            stored_response(&s),
            (1, "turn".into(), "resp".into(), "codex_jsonl".into(), 3)
        );
        let view = s.query_usage_summary(None, None, None, 0, NOW + 4).unwrap();
        assert_eq!((view.total_tokens, view.estimated_records), (15, 1));
        assert_eq!(reference(&s).confirmed(&s, "codex_jsonl"), Some(42_750));
    }
}
