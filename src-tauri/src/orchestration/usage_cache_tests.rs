use super::{Basis, CanonicalUsageInput, OrchestrationStore, UsageSummaryReport, Writes};
use crate::orchestration::{
    store::schema,
    usage_scanner::{parse_claude_jsonl_entry, scan_authorized_directory},
};
use serde_json::{Value, json};
use std::{io::Write, sync::atomic::AtomicBool};

const NOW: i64 = 1_700_000_000_000;
fn message(usage: Value) -> Value {
    json!({"requestId":"r1","sessionId":"s1","message":{"id":"m1","model":"claude-sonnet-4","usage":usage}})
}
fn detail(short: u64, long: u64) -> Value {
    json!({"cache_creation_input_tokens":short+long,
         "cache_creation":{"ephemeral_5m_input_tokens":short,"ephemeral_1h_input_tokens":long}})
}
fn total(n: u64) -> Value {
    json!({"cache_creation_input_tokens":n})
}
fn parse(usage: Value) -> Option<Vec<(CanonicalUsageInput, Basis)>> {
    parse_claude_jsonl_entry(&message(usage), "local", "file", 0, 1, NOW)
}
fn add(s: &mut OrchestrationStore, usage: Value) {
    for (input, basis) in parse(usage).unwrap() {
        s.upsert_measured_usage(&input, basis, NOW).unwrap();
    }
}
fn report(s: &OrchestrationStore) -> UsageSummaryReport {
    s.query_usage_summary(None, None, None, 0, NOW + 1).unwrap()
}
fn counters(r: &UsageSummaryReport) -> [u64; 4] {
    [
        r.total_cache_write,
        r.total_cache_write_one_hour,
        r.total_cache_write_unclassified,
        r.cache_write_conflict_records,
    ]
}
fn open() -> OrchestrationStore {
    OrchestrationStore::open_in_memory("usage-ttl").unwrap()
}

#[test]
fn r1301_total_and_detail_share_one_request_in_any_arrival_order() {
    for sequence in [[total(10), detail(6, 4)], [detail(6, 4), total(10)]] {
        let mut s = open();
        add(&mut s, sequence[0].clone());
        let first = report(&s);
        add(&mut s, sequence[1].clone());
        let second = report(&s);
        assert_eq!(counters(&second), [10, 4, 0, 0]);
        assert_eq!(second.total_tokens, 10);
        assert_eq!(
            first.known_estimated_nano_usd,
            second.known_estimated_nano_usd
        );
        add(&mut s, total(12));
        assert_eq!(counters(&report(&s)), [12, 0, 12, 0]);
        add(&mut s, detail(7, 5));
        assert_eq!(counters(&report(&s)), [12, 5, 0, 0]);
    }
}

#[test]
fn r1301_conflicting_breakdowns_do_not_inflate_cost_or_downgrade_on_replay() {
    for (first, second) in [(detail(7, 3), detail(4, 6)), (detail(4, 6), detail(7, 3))] {
        let mut s = open();
        add(&mut s, first.clone());
        add(&mut s, second);
        add(&mut s, first);
        assert_eq!(counters(&report(&s)), [10, 0, 10, 1]);
        add(&mut s, total(13));
        assert_eq!(counters(&report(&s)), [13, 0, 13, 1]);
        let (mut corrected, basis) = parse(detail(2, 8)).unwrap().remove(0);
        corrected.correction_reason = Some("corrected usage".into());
        s.upsert_measured_usage(&corrected, basis, NOW).unwrap();
        assert_eq!(counters(&report(&s)), [10, 8, 0, 0]);
    }
}

#[test]
fn r1301_missing_negative_oversized_or_inconsistent_evidence_is_not_clamped() {
    for v in [
        json!({"cache_creation_input_tokens":-1}),
        json!({"cache_creation_input_tokens":1.25}),
        json!({"cache_creation_input_tokens":null}),
        json!({"cache_creation_input_tokens":i64::MAX as u64+1}),
        json!({"cache_creation":{"ephemeral_5m_input_tokens":2,"ephemeral_1h_input_tokens":4}}),
        json!({"cache_creation_input_tokens":2,"cache_creation":{"ephemeral_1h_input_tokens":2}}),
        json!({"cache_creation_input_tokens":2,"cache_creation":{"ephemeral_1h_input_tokens":3,"ephemeral_5m_input_tokens":0}}),
        json!({"cache_creation_input_tokens":2,"cache_creation":{"ephemeral_1h_input_tokens":1,"ephemeral_5m_input_tokens":0}}),
        json!({"cache_creation_input_tokens":2,"cache_creation":{"ephemeral_1h_input_tokens":1,"ephemeral_5m_input_tokens":1,"other":0}}),
        json!({"output_tokens":"3"}),
    ] {
        assert!(parse(v.clone()).is_none(), "{v}");
        assert!(parse(json!({"input_tokens":6,"advisor_usage":v})).is_none());
    }
    assert!(Writes::checked(i64::MAX as u64, 1, Basis::Reported).is_err());
    assert!(Writes::checked(4, 1, Basis::Total).is_err());
    assert!(Writes::checked(0, 0, Basis::Conflict).is_err());
}

#[test]
fn r1301_advisor_lifetimes_never_complete_the_primary_or_change_its_key() {
    let mut s = open();
    let mut usage = total(11);
    usage["advisor_usage"] = detail(2, 5);
    add(&mut s, usage);
    let r = report(&s);
    assert_eq!(counters(&r), [18, 5, 11, 0]);
    assert_eq!(r.advisor_record_count, 1);
    add(&mut s, detail(10, 1));
    assert_eq!(counters(&report(&s)), [18, 6, 0, 0]);
}

#[test]
fn r1301_upgrade_keeps_historical_totals_without_claiming_any_lifetime() {
    let mut s = open();
    add(&mut s, detail(8, 2));
    let original = report(&s);
    s.conn
        .execute_batch(
            "ALTER TABLE usage_records DROP COLUMN cache_write_basis; PRAGMA user_version=36;",
        )
        .unwrap();
    let before = report(&s);
    assert_eq!(counters(&before), [10, 0, 10, 0]);
    schema::initialize_connection(&s.conn).unwrap();
    schema::initialize_connection(&s.conn).unwrap();
    let after = report(&s);
    assert_eq!(counters(&after), counters(&before));
    assert_eq!(
        after.known_estimated_nano_usd,
        original.known_estimated_nano_usd
    );
    let row:(i64,i64,String)=s.conn.query_row("SELECT cache_write_5m_tokens,cache_write_1h_tokens,cache_write_basis FROM usage_records",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(row, (8, 2, "legacy".into()));
    add(&mut s, detail(8, 2));
    assert_eq!(counters(&report(&s)), [10, 2, 0, 0]);
}

#[test]
fn r1301_schema_refuses_prefilled_or_unconstrained_evidence_without_advancing() {
    for altered in [false, true] {
        let mut s = open();
        add(&mut s, detail(1, 1));
        if altered {
            s.conn.execute_batch("ALTER TABLE usage_records DROP COLUMN cache_write_basis;
                ALTER TABLE usage_records ADD COLUMN cache_write_basis TEXT NOT NULL DEFAULT 'legacy';").unwrap();
        }
        s.conn.execute_batch("PRAGMA user_version=36;").unwrap();
        assert!(schema::initialize_connection(&s.conn).is_err());
        assert_eq!(
            s.conn
                .pragma_query_value(None, "user_version", |r| r.get::<_, i32>(0))
                .unwrap(),
            36
        );
    }
}

#[test]
fn r1301_damaged_rows_cannot_masquerade_as_totals() {
    let mut s = open();
    add(&mut s, detail(8, 2));
    assert!(
        s.conn
            .execute("UPDATE usage_records SET cache_write_basis='total'", [])
            .is_err()
    );
    s.conn
        .execute_batch(
            "PRAGMA ignore_check_constraints=ON;
    UPDATE usage_records SET cache_write_basis='total'",
        )
        .unwrap();
    assert!(s.query_usage_summary(None, None, None, 0, NOW).is_err());
    s.conn
        .execute_batch("UPDATE usage_records SET cache_write_basis='unknown'")
        .unwrap();
    assert!(s.query_usage_summary(None, None, None, 0, NOW).is_err());
}

#[test]
fn r1301_cursor_retries_partial_evidence_and_skips_ambiguous_lines_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("usage.jsonl");
    let mut out = std::fs::File::create(&path).unwrap();
    writeln!(out, "{}", message(total(10))).unwrap();
    writeln!(
        out,
        "{}",
        message(json!({"input_tokens":7,"advisor_usage":{"cache_creation_input_tokens":-1}}))
    )
    .unwrap();
    let duplicate = message(total(10)).to_string().replace(
        r#""cache_creation_input_tokens":10"#,
        r#""cache_creation_input_tokens":99,"cache_creation_input_\u0074okens":10"#,
    );
    writeln!(out, "{duplicate}").unwrap();
    let line = message(detail(6, 4)).to_string();
    write!(out, "{}", &line[..20]).unwrap();
    out.flush().unwrap();
    let mut s = open();
    let mut read = || {
        scan_authorized_directory(
            &mut s,
            dir.path(),
            "local",
            "claude",
            &AtomicBool::new(false),
            NOW,
        )
        .unwrap()
    };
    let first = read();
    assert_eq!(
        (
            first.records_upserted,
            first.malformed_lines_skipped,
            first.partial_lines_deferred
        ),
        (1, 2, 1)
    );
    writeln!(out, "{}", &line[20..]).unwrap();
    out.flush().unwrap();
    let next = read();
    assert_eq!(
        (next.records_upserted, next.malformed_lines_skipped),
        (1, 0)
    );
    assert_eq!(read().records_upserted, 0);
    assert_eq!(counters(&report(&s)), [10, 4, 0, 0]);
}
