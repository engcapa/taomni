//! Exercise actual inventory, confirmation and admitted claims against
//! isolated signed fixtures. The injected times enter only the scheduler.
use super::*;
use crate::orchestration::billing_admission::Login;
use accounts::lineage::{self, Span};

const PERIOD: i64 = 500_000;

fn additional(dir: &Path, f: &Fixture, index: i64, at: i64) {
    let mut identity = successor(f);
    identity["generation"] = json!(4 + index);
    identity["proofId"] = json!(format!("revision-{index}"));
    next(
        dir,
        f,
        &format!("account-{index}"),
        identity,
        at,
        at + PERIOD,
        format!("sample-{index}").as_bytes(),
    );
}

fn setup_series(count: i64) -> (tempfile::TempDir, Fixture, OrchestrationService, i64) {
    let (dir, f, svc, start) = setup();
    for index in 1..count {
        additional(dir.path(), &f, index, start + index * PERIOD);
    }
    (dir, f, svc, start)
}

fn book(report: &Value, count: usize) -> Value {
    let mut op = decision(report);
    let windows = report["windowSeries"].as_array().unwrap();
    op["rotate"]["action"] = json!({"kind":"scheduleSeries","windows":&windows[..count]});
    op
}

fn cancel(report: &Value) -> Value {
    let mut op = decision(report);
    let series = &report["rotation"]["series"];
    op["rotate"]["action"] = json!({"kind":"cancelSeries","windows":series["windows"],"approvedAtMs":series["approvedAtMs"]});
    op
}

fn claim_at(svc: &OrchestrationService, at: i64) -> Result<(), OrchestrationError> {
    svc.commit(|s| gate::claim(s, true, at).map(drop))
}

fn ledger(svc: &OrchestrationService, kind: &str) -> usize {
    svc.store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT count(*) FROM events WHERE event_type=?1",
            [kind],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
        .try_into()
        .unwrap()
}

fn capture(svc: &OrchestrationService, dir: &Path, at: i64) -> (Login, i64) {
    let s = svc.store_guard().unwrap();
    let login = accounts::login_for(&s, dir, PROVIDER, None, at)
        .unwrap()
        .unwrap();
    let seq = s
        .append_event(
            Some("run"),
            &format!("claim-{at}"),
            2,
            "dispatch.claimed",
            &json!({"fixture":at}),
            at,
        )
        .unwrap();
    (login, seq as i64)
}

#[test]
fn r1081_seven_contiguous_successors_preserve_one_ordered_claim_history_and_a_hard_boundary() {
    let (dir, _f, svc, start) = setup_series(8);
    let root = dir.path();
    let mut pins = vec![capture(&svc, root, now_ms())];
    let report = catalog(&svc);
    let rows = report["windowSeries"].as_array().unwrap();
    assert_eq!(rows.len(), 7);
    assert_eq!(report["unavailable"], 1);
    assert_eq!(report["nextWindows"], json!([rows[0]]));
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(row["credentialGeneration"], (i + 4).to_string());
        assert_eq!(row["startsAtMs"], start + PERIOD * i as i64);
        assert_eq!(row["expiresAtMs"], start + PERIOD * (1 + i as i64));
    }
    let after = perform(&svc, book(&report, 7)).unwrap();
    assert!(after.get("windowSeries").is_none());
    let plan = &after["rotation"]["series"];
    assert_eq!(plan["verified"], true);
    assert_eq!(plan["windows"], report["windowSeries"]);
    assert_eq!(
        after["rotationReceipt"],
        json!({"kind":"scheduleSeries","review":report["review"],
        "atMs":start,"slotRef":rows[0]["slotRef"],"approvedAtMs":plan["approvedAtMs"],"windows":rows})
    );
    for secret in [
        "account-1",
        "next-login",
        "revision-1",
        "sample-1",
        "verified-a",
        "credential.json",
        "proof-7",
    ] {
        assert!(!after.to_string().contains(secret));
    }
    for i in 0..7 {
        let at = start + i * PERIOD;
        claim_at(&svc, at - 1).unwrap();
        assert_eq!(ledger(&svc, "provider.rotation_applied"), i as usize);
        claim_at(&svc, at + 3).unwrap();
        claim_at(&svc, at + 4).unwrap();
        let pin = capture(&svc, root, at + 5);
        assert_eq!(pin.0.identity.generation, 4 + i);
        pins.push(pin);
    }
    assert_eq!(ledger(&svc, "provider.rotation_scheduled"), 7);
    assert_eq!(ledger(&svc, "provider.rotation_applied"), 7);
    assert_eq!(ledger(&svc, "provider.rotation_blocked"), 0);
    let spans: Vec<_> = pins
        .iter()
        .enumerate()
        .map(|(i, (login, seq))| {
            let time = start + (i as i64 - 1) * PERIOD + 5;
            Span {
                login,
                first: time,
                last: time + 50,
                first_claim: *seq,
                last_claim: *seq,
            }
        })
        .collect();
    let s = svc.store_guard().unwrap();
    let now = start + 6 * PERIOD + 100;
    let chain = lineage::review(&s, &spans, now).unwrap();
    assert_eq!(chain.periods.len(), 8);
    assert_eq!(chain.periods[7].activated, Some(now - 97));
    assert!(lineage::verify_files(root, &spans, &chain, now, now + 1, || Ok(())).is_ok());
    drop(s);
    claim_at(&svc, start + 7 * PERIOD).unwrap();
    assert!(
        accounts::login_for(
            &svc.store_guard().unwrap(),
            root,
            PROVIDER,
            None,
            start + 7 * PERIOD
        )
        .is_err()
    );
}

#[test]
fn r1081_selecting_a_prefix_or_one_earlier_appointment_does_not_authorize_the_rest() {
    for count in [1, 2] {
        let (dir, _f, svc, start) = setup_series(4);
        let report = catalog(&svc);
        let op = if count == 1 {
            decision(&report)
        } else {
            book(&report, count)
        };
        let done = perform(&svc, op.clone()).unwrap();
        assert_eq!(done["rotation"].get("series").is_some(), count > 1);
        assert!(perform(&svc, op).is_err());
        for index in 0..=count {
            claim_at(&svc, start + index as i64 * PERIOD).unwrap();
        }
        assert_eq!(ledger(&svc, "provider.rotation_applied"), count);
        assert_eq!(ledger(&svc, "provider.rotation_scheduled"), count);
        assert!(
            accounts::login_for(
                &svc.store_guard().unwrap(),
                dir.path(),
                PROVIDER,
                None,
                start + count as i64 * PERIOD
            )
            .is_err()
        );
    }
}

#[test]
fn r1081_cancellation_requires_the_exact_series_and_cannot_be_sent_as_a_single_window() {
    let (_dir, _f, svc, start) = setup_series(3);
    let done = perform(&svc, book(&catalog(&svc), 2)).unwrap();
    let mut remove = cancel(&done);
    let original = remove.clone();
    remove["rotate"]["action"]["approvedAtMs"] = json!(start);
    assert!(perform(&svc, remove).is_err());
    let mut partial = original.clone();
    partial["rotate"]["action"]["windows"]
        .as_array_mut()
        .unwrap()
        .pop();
    assert!(perform(&svc, partial).is_err());
    let mut single = original.clone();
    single["rotate"]["action"] = json!({"kind":"cancel"});
    assert!(perform(&svc, single).is_err());
    assert_eq!(ledger(&svc, "provider.rotation_cancelled"), 0);
    let reply = perform(&svc, original.clone()).unwrap();
    assert_eq!(reply["rotationReceipt"]["kind"], "cancelSeries");
    assert_eq!(
        reply["rotationReceipt"]["windows"],
        done["rotation"]["series"]["windows"]
    );
    assert!(reply["rotation"].is_null());
    assert!(perform(&svc, original).is_err());
    claim_at(&svc, start).unwrap();
    assert_eq!(ledger(&svc, "provider.rotation_cancelled"), 1);
    assert_eq!(ledger(&svc, "provider.rotation_applied"), 0);
}

#[test]
fn r1081_approval_checks_every_position_both_times_scope_lock_and_exact_review() {
    let (dir, f, svc, start) = setup_series(3);
    let report = catalog(&svc);
    let op = book(&report, 3);
    assert!(perform(&svc, book(&report, 1)).is_err());
    for (field, value) in [
        ("startsAtMs", json!(start + PERIOD + 1)),
        ("expiresAtMs", json!(start + 2 * PERIOD + 1)),
        ("slotRef", json!("a".repeat(64))),
        ("credentialGeneration", json!("6")),
        ("secret", json!(true)),
    ] {
        let mut invalid = op.clone();
        invalid["rotate"]["action"]["windows"][1][field] = value;
        if field == "secret" {
            assert!(serde_json::from_value::<accounts::Request>(invalid).is_err());
        } else {
            assert!(perform(&svc, invalid).is_err());
        }
        assert_eq!(ledger(&svc, "provider.rotation_scheduled"), 0);
    }
    let mut reversed = op.clone();
    reversed["rotate"]["action"]["windows"]
        .as_array_mut()
        .unwrap()
        .reverse();
    assert!(perform(&svc, reversed).is_err());
    assert!(
        accounts::execute(
            &svc,
            "detached",
            svc.vault_epoch(),
            serde_json::from_value(op.clone()).unwrap()
        )
        .is_err()
    );
    svc.on_vault_locked(now_ms()).unwrap();
    assert!(perform(&svc, op.clone()).is_err());
    svc.on_vault_unlocked();
    assert!(perform(&svc, op).is_err());
    let fresh = book(&catalog(&svc), 3);
    additional(dir.path(), &f, 2, start + 2 * PERIOD + 1);
    assert!(perform(&svc, fresh).is_err());
    assert_eq!(ledger(&svc, "provider.rotation_scheduled"), 0);
    assert_eq!(catalog(&svc)["windowSeries"].as_array().unwrap().len(), 2);
}

#[test]
fn r1081_gaps_overlaps_duplicate_generations_and_different_accounts_cannot_form_a_chain() {
    for kind in [
        "gap",
        "overlap",
        "ambiguous",
        "account",
        "instance",
        "same-proof",
        "old-generation",
    ] {
        let (dir, f, svc, start) = setup();
        let mut id = successor(&f);
        id["generation"] = json!(5);
        id["proofId"] = json!("future-proof");
        let mut from = start + PERIOD;
        match kind {
            "gap" => from += 1,
            "overlap" => from -= 1,
            "ambiguous" => additional(dir.path(), &f, 1, from),
            "account" => id["account"] = json!("other"),
            "instance" => id["instance"] = json!("other"),
            "same-proof" => id["proofId"] = json!("only-next"),
            "old-generation" => id["generation"] = json!(4),
            _ => unreachable!(),
        }
        next(dir.path(), &f, "more", id, from, from + PERIOD, b"third");
        let report = catalog(&svc);
        assert!(report.get("windowSeries").is_none(), "{kind}");
        assert_eq!(report["nextWindows"].as_array().unwrap().len(), 1);
        assert!(perform(&svc, decision(&report)).is_ok());
    }
}

#[test]
fn r1081_any_missing_or_changed_later_slot_freezes_the_entire_appointment_at_the_first_switch() {
    for change in ["missing", "different", "duplicate"] {
        let (dir, f, svc, start) = setup_series(3);
        let after = perform(&svc, book(&catalog(&svc), 3)).unwrap();
        let folder = dir
            .path()
            .join("provider-login/claude-code/accounts/account-2");
        match change {
            "missing" => std::fs::remove_file(folder.join("credential.proof.json")).unwrap(),
            "different" => additional(dir.path(), &f, 2, start + 2 * PERIOD + 1),
            "duplicate" => additional(dir.path(), &f, 3, start + 2 * PERIOD),
            _ => unreachable!(),
        }
        let stale = catalog(&svc);
        assert_ne!(stale["review"], after["review"]);
        assert_eq!(stale["rotation"]["series"]["verified"], false, "{change}");
        assert!(perform(&svc, cancel(&after)).is_err());
        claim_at(&svc, start).unwrap();
        claim_at(&svc, start + 1).unwrap();
        assert_eq!(ledger(&svc, "provider.rotation_blocked"), 1);
        assert_eq!(ledger(&svc, "provider.rotation_applied"), 0);
        assert!(
            accounts::login_for(
                &svc.store_guard().unwrap(),
                dir.path(),
                PROVIDER,
                None,
                start + 1
            )
            .is_err()
        );
    }
}

#[test]
fn r1081_a_delayed_scheduler_cannot_skip_even_one_approved_period() {
    let (dir, _f, svc, start) = setup_series(3);
    perform(&svc, book(&catalog(&svc), 3)).unwrap();
    claim_at(&svc, start + PERIOD).unwrap();
    assert!(
        accounts::login_for(
            &svc.store_guard().unwrap(),
            dir.path(),
            PROVIDER,
            None,
            start + PERIOD
        )
        .is_err()
    );
    assert_eq!(ledger(&svc, "provider.rotation_blocked"), 1);
    assert_eq!(ledger(&svc, "provider.rotation_applied"), 0);
}

#[test]
fn r1081_replaced_approval_event_or_intermediate_seal_blocks_the_next_continuation() {
    for sql in [
        "DELETE FROM events WHERE seq=(SELECT MIN(seq) FROM events WHERE event_type='provider.rotation_scheduled')",
        "UPDATE settings SET value_json=json_set(value_json,'$.seal','other') WHERE key GLOB 'provider.rotation.applied.v1.*'",
        "UPDATE settings SET value_json=json_set(value_json,'$.series.index',2) WHERE key GLOB 'provider.rotation.schedule.v1.*' AND json_extract(value_json,'$.series.index')=0",
        "UPDATE events SET projection_json='{}' WHERE event_type='provider.rotation_applied'",
        "UPDATE settings SET value_json=json_set(value_json,'$.rotation.series.approved_at',0) WHERE key GLOB 'provider.choice.v1.*'",
    ] {
        let (dir, _f, svc, start) = setup_series(3);
        perform(&svc, book(&catalog(&svc), 3)).unwrap();
        claim_at(&svc, start + 20).unwrap();
        assert_eq!(ledger(&svc, "provider.rotation_applied"), 1);
        assert_eq!(svc.store_guard().unwrap().conn.execute(sql, []).unwrap(), 1);
        claim_at(&svc, start + PERIOD).unwrap();
        assert_eq!(ledger(&svc, "provider.rotation_applied"), 1, "{sql}");
        assert_eq!(ledger(&svc, "provider.rotation_blocked"), 1);
        assert!(
            accounts::login_for(
                &svc.store_guard().unwrap(),
                dir.path(),
                PROVIDER,
                None,
                start + PERIOD
            )
            .is_err()
        );
    }
}

#[test]
fn r1081_failure_to_journal_a_continuation_rolls_back_the_switch_its_event_and_the_instance() {
    let (dir, _f, svc, start) = setup_series(2);
    perform(&svc, book(&catalog(&svc), 2)).unwrap();
    let before = catalog(&svc);
    svc.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER fail_next BEFORE INSERT ON events WHEN NEW.event_type='provider.rotation_scheduled'
         BEGIN SELECT RAISE(ABORT,'reject continuation'); END;"
    ).unwrap();
    assert!(claim_at(&svc, start).is_err());
    assert_eq!(catalog(&svc), before);
    assert_eq!(ledger(&svc, "provider.rotation_applied"), 0);
    assert_eq!(ledger(&svc, "provider.rotation_scheduled"), 1);
    svc.store_guard()
        .unwrap()
        .conn
        .execute("DROP TRIGGER fail_next", [])
        .unwrap();
    claim_at(&svc, start + 2).unwrap();
    claim_at(&svc, start + PERIOD).unwrap();
    assert_eq!(ledger(&svc, "provider.rotation_applied"), 2);
    assert_eq!(ledger(&svc, "provider.rotation_scheduled"), 2);
    let login = accounts::login_for(
        &svc.store_guard().unwrap(),
        dir.path(),
        PROVIDER,
        None,
        start + PERIOD + 1,
    )
    .unwrap()
    .unwrap();
    assert_eq!(login.identity.generation, 5);
}

#[path = "provider_series_period_tests.rs"]
mod billing;
