//! No billing rows are invented for a scheduled login with no local use.
use super::*;

fn sequence(
    windows: i64,
    latest: i64,
) -> (tempfile::TempDir, Fixture, OrchestrationService, i64, Log) {
    let (dir, f, svc, at) = setup_series(windows);
    let mut log = Vec::new();
    record(&mut log, &svc, dir.path(), now_ms());
    perform(&svc, book(&catalog(&svc), windows as usize)).unwrap();
    for index in 0..latest {
        claim_at(&svc, at + index * PERIOD + 1).unwrap();
    }
    let now = at + (latest - 1) * PERIOD + 100;
    record(&mut log, &svc, dir.path(), now - 30);
    (dir, f, svc, now, log)
}

fn collect(
    svc: &OrchestrationService,
    root: &Path,
    log: &Log,
    now: i64,
) -> Result<lineage::History, OrchestrationError> {
    let probe = {
        let store = svc.store_guard()?;
        lineage::Probe::collect(&store, &records(log), now)?
    };
    probe.open(root, now, || Ok(()))
}

#[test]
fn r1261_six_idle_windows_require_every_approval_without_creating_or_inheriting_a_claim() {
    let (dir, _f, svc, now, log) = sequence(7, 7);
    let history = collect(&svc, dir.path(), &log, now).unwrap();
    assert_eq!(
        history.generations().collect::<Vec<_>>(),
        (3..=10).collect::<Vec<_>>()
    );
    let s = svc.store_guard().unwrap();
    let check = || history.review(&s, now);
    assert!(lineage::review(&s, &records(&log), now).is_err());
    let chain = check().unwrap();
    assert_eq!(chain.periods.len(), 8);
    assert!(chain.remaining.is_none());
    for position in 1..=7 {
        let approval = chain.periods[position].approval.as_ref().unwrap();
        assert_eq!(approval.position, position);
        assert_eq!(approval.total, 7);
    }
    assert!(
        history
            .verify_files(dir.path(), &chain, now, now + 1, || Ok(()))
            .is_ok()
    );
    assert_eq!(check().unwrap().digest, chain.digest);
    let claims: i64 = s
        .conn
        .query_row(
            "SELECT COUNT(*) FROM events WHERE event_type='dispatch.claimed'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(claims, 2);
    for table in [
        "billing_turn_statements",
        "dispatches",
        "billing_identities",
        "budget_reservations",
    ] {
        assert_eq!(
            s.conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}

#[test]
fn r1261_idle_middle_of_an_active_series_neither_opens_future_credentials_nor_extends_funding() {
    let (dir, _f, svc, now, log) = sequence(3, 2);
    let root = dir.path();
    let accounts = root.join("provider-login/claude-code/accounts");
    for slot in ["next-login", "account-2"] {
        std::fs::remove_file(accounts.join(slot).join("credential.json")).unwrap();
    }
    let history = collect(&svc, root, &log, now).unwrap();
    let s = svc.store_guard().unwrap();
    let chain = history.review(&s, now).unwrap();
    let end = chain.periods.last().unwrap().expires;
    assert_eq!(history.generations().collect::<Vec<_>>(), vec![3, 4, 5]);
    assert!(
        history
            .verify_files(root, &chain, now, end, || Ok(()))
            .is_ok()
    );
    assert!(
        history
            .verify_files(root, &chain, now, end + 1, || Ok(()))
            .is_err()
    );
    assert!(chain.remaining.unwrap().current(&s, now));
    assert!(history.review(&s, end).is_err());
}

#[test]
fn r1261_any_unattributed_activation_interval_claim_refuses_the_entire_quiet_period() {
    let (dir, _f, svc, at, mut log) = start();
    claim_at(&svc, at + PERIOD + 1).unwrap();
    let hidden = capture(&svc, dir.path(), at + PERIOD + 5);
    claim_at(&svc, at + 2 * PERIOD + 1).unwrap();
    let now = at + 2 * PERIOD + 100;
    record(&mut log, &svc, dir.path(), now - 20);
    let history = collect(&svc, dir.path(), &log, now).unwrap();
    let s = svc.store_guard().unwrap();
    assert!(history.review(&s, now).is_err());
    log.insert(2, (hidden.0, hidden.1, at + PERIOD + 5));
    assert!(lineage::review(&s, &records(&log), now).is_ok());
    assert!(lineage::Probe::collect(&s, &records(&log), now).is_err());
}

#[test]
fn r1261_review_rechecks_idle_approval_witness_event_order_and_exact_activation_on_every_use() {
    let (dir, _f, svc, now, log) = sequence(2, 2);
    let history = collect(&svc, dir.path(), &log, now).unwrap();
    let s = svc.store_guard().unwrap();
    let check = || history.review(&s, now);
    let digest = check().unwrap().digest;
    for sql in [
        "DELETE FROM settings WHERE key GLOB 'provider.witness.v1.*' AND updated_at=(SELECT MIN(created_at) FROM events WHERE event_type='provider.rotation_applied')",
        "UPDATE settings SET updated_at=updated_at+1 WHERE key GLOB 'provider.witness.v1.*' AND updated_at=(SELECT MIN(created_at) FROM events WHERE event_type='provider.rotation_applied')",
        "UPDATE settings SET value_json=json_set(value_json,'$.proof_location','unknown') WHERE key GLOB 'provider.rotation.schedule.v1.*' AND json_extract(value_json,'$.series.index')=0",
        "UPDATE settings SET value_json=json_remove(value_json,'$.proof_location') WHERE key GLOB 'provider.rotation.schedule.v1.*' AND json_extract(value_json,'$.series.index')=0",
        "DELETE FROM events WHERE seq=(SELECT MIN(seq) FROM events WHERE event_type='provider.rotation_applied')",
        "UPDATE events SET created_at=created_at+1 WHERE seq=(SELECT MAX(seq) FROM events WHERE event_type='provider.rotation_scheduled')",
        "UPDATE settings SET value_json=json_set(value_json,'$.seal','old') WHERE key GLOB 'provider.rotation.applied.v1.*' AND updated_at=(SELECT MIN(created_at) FROM events WHERE event_type='provider.rotation_applied')",
    ] {
        s.conn.execute_batch("SAVEPOINT stale").unwrap();
        assert_eq!(s.conn.execute(sql, []).unwrap(), 1, "{sql}");
        assert!(check().is_err(), "{sql}");
        s.conn
            .execute_batch("ROLLBACK TO stale; RELEASE stale")
            .unwrap();
        assert_eq!(check().unwrap().digest, digest);
    }
}

#[test]
fn r1261_old_proofs_must_survive_replacement_and_legacy_appointments_cannot_gain_locations() {
    let (dir, _f, svc, now, log) = sequence(2, 2);
    let root = dir.path();
    let history = collect(&svc, root, &log, now).unwrap();
    let chain = history.review(&svc.store_guard().unwrap(), now).unwrap();
    let guard = history
        .verify_files(root, &chain, now, now + 1, || Ok(()))
        .unwrap();
    let path = root.join("provider-login/claude-code/accounts/next-login/credential.proof.json");
    let original = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert!(collect(&svc, root, &log, now).is_err());
    write_private_file(&path, &original).unwrap();
    assert!(!guard.current(root, now));
    assert!(collect(&svc, root, &log, now).is_ok());
    let s = svc.store_guard().unwrap();
    assert_eq!(s.conn.execute("UPDATE settings SET value_json=json_remove(value_json,'$.proof_location')
        WHERE key GLOB 'provider.rotation.schedule.v1.*' AND json_extract(value_json,'$.series.index')=0",[]).unwrap(),1);
    assert!(lineage::Probe::collect(&s, &records(&log), now).is_err());
}

#[test]
fn r1261_missing_endpoints_duplicate_proof_and_no_missing_windows_are_not_idle_receipts() {
    let (dir, _f, svc, now, log) = sequence(2, 2);
    let s = svc.store_guard().unwrap();
    let paid = records(&log);
    assert!(lineage::Probe::collect(&s, &paid[..1], now).is_err());
    assert!(lineage::Probe::collect(&s, &paid[1..], now).is_err());
    let mut dup = log.clone();
    dup.insert(1, log[0].clone());
    assert!(lineage::Probe::collect(&s, &records(&dup), now).is_err());
    drop(s);
    let history = collect(&svc, dir.path(), &log, now).unwrap();
    assert_eq!(history.generations().count(), 3);
    drop(history);
    drop(svc);
    drop(_f);
    let (_dir, _next, after, start, log) = start();
    assert!(
        lineage::Probe::collect(&after.store_guard().unwrap(), &records(&log), start + 100)
            .is_err()
    );
}

#[test]
fn r1261_cancellation_disposes_all_intermediate_login_proofs_before_a_review_can_be_issued() {
    let (dir, _f, svc, now, log) = sequence(3, 3);
    for stop_at in 1..=4 {
        let proposal =
            lineage::Probe::collect(&svc.store_guard().unwrap(), &records(&log), now).unwrap();
        let calls = std::cell::Cell::new(0);
        let res = proposal.open(dir.path(), now, || {
            calls.set(calls.get() + 1);
            if calls.get() == stop_at {
                Err(trust::invalid())
            } else {
                Ok(())
            }
        });
        assert!(res.is_err());
        assert_eq!(calls.get(), stop_at);
    }
    assert!(collect(&svc, dir.path(), &log, now).is_ok());
}

#[path = "provider_idle_claim_tests.rs"]
mod claims;
