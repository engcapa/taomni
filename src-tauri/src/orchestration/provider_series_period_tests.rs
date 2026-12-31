//! A time-limited renewal while an already activated series is still
//! pending. Only paid logins can enter this history.
use super::*;

type Log = Vec<(Login, i64, i64)>;

fn record(log: &mut Log, svc: &OrchestrationService, root: &Path, at: i64) {
    let (login, seq) = capture(svc, root, at);
    log.push((login, seq, at));
}

fn records(log: &[(Login, i64, i64)]) -> Vec<Span<'_>> {
    log.iter()
        .map(|(login, seq, at)| Span {
            login,
            first: *at,
            last: *at + 10,
            first_claim: *seq,
            last_claim: *seq,
        })
        .collect()
}

fn start() -> (tempfile::TempDir, Fixture, OrchestrationService, i64, Log) {
    let (dir, f, svc, at) = setup_series(3);
    let mut log = Vec::new();
    record(&mut log, &svc, dir.path(), now_ms());
    perform(&svc, book(&catalog(&svc), 3)).unwrap();
    claim_at(&svc, at + 1).unwrap();
    record(&mut log, &svc, dir.path(), at + 4);
    (dir, f, svc, at, log)
}

#[test]
fn r1091_a_bounded_renewal_can_close_the_paid_generations_while_the_next_appointment_is_still_pending()
 {
    let (dir, _f, svc, at, log) = start();
    let spans = records(&log);
    let s = svc.store_guard().unwrap();
    let now = at + 100;
    let chain = lineage::review(&s, &spans, now).unwrap();
    let last = &chain.periods[1];
    assert_eq!(last.window_start, Some(at));
    assert!(chain.periods[0].approval.is_none());
    let series = last.approval.as_ref().unwrap();
    assert_eq!(series.position, 1);
    assert_eq!(series.total, 3);
    assert_eq!(Some(series.approved_at_ms), last.scheduled);
    let gate = chain.remaining.as_ref().unwrap();
    assert!(gate.current(&s, now));
    assert!(!gate.current(&s, at + PERIOD));
    let root = dir.path();
    let check = |until| lineage::verify_files(root, &spans, &chain, now, until, || Ok(()));
    assert!(check(at + PERIOD).is_ok());
    assert!(check(at + PERIOD + 1).is_err());
    assert!(check(now - 1).is_err());
    assert_eq!(
        lineage::review(&s, &spans, now).unwrap().digest,
        chain.digest
    );
    drop(s);
    assert_eq!(ledger(&svc, "provider.rotation_applied"), 1);
    assert_eq!(ledger(&svc, "provider.rotation_scheduled"), 2);
}

#[test]
fn r1091_each_real_activation_withdraws_the_prior_ticket_and_preserves_original_consent_and_prior_debits()
 {
    let (dir, _f, svc, at, mut log) = start();
    let first = lineage::review(&svc.store_guard().unwrap(), &records(&log), at + 100).unwrap();
    let old = first.remaining.unwrap();
    let approved = first.periods[1].approval.as_ref().unwrap().approved_at_ms;
    for i in 1..=2 {
        let time = at + i * PERIOD;
        claim_at(&svc, time + 1).unwrap();
        record(&mut log, &svc, dir.path(), time + 4);
        let s = svc.store_guard().unwrap();
        assert!(!old.current(&s, time + 5));
        assert!(lineage::review(&s, &records(&log[..2]), time + 100).is_err());
        let spans = records(&log);
        let history = lineage::review(&s, &spans, time + 100).unwrap();
        assert_eq!(history.remaining.is_some(), i == 1);
        let latest = history.periods.last().unwrap();
        assert_eq!(latest.activated, Some(time + 1));
        let series = latest.approval.as_ref().unwrap();
        assert_eq!(series.approved_at_ms, approved);
        assert!(latest.scheduled.unwrap() > approved);
        assert_eq!(series.position, i as usize + 1);
        assert_eq!(series.total, 3);
        assert!(
            lineage::verify_files(dir.path(), &spans, &history, time + 100, time + 200, || Ok(
                ()
            ))
            .is_ok()
        );
        let suffix = records(&log[log.len() - 2..]);
        let just_two = lineage::review(&s, &suffix, time + 100).unwrap();
        assert_eq!(just_two.periods.len(), 2);
        assert_eq!(
            just_two.periods[1]
                .approval
                .as_ref()
                .unwrap()
                .approved_at_ms,
            approved
        );
        assert!(
            lineage::verify_files(
                dir.path(),
                &suffix,
                &just_two,
                time + 100,
                time + 200,
                || Ok(())
            )
            .is_ok()
        );
    }
}

#[test]
fn r1091_an_earlier_unbilled_window_still_needs_its_original_approval_and_events() {
    let (dir, _f, svc, at, mut log) = start();
    claim_at(&svc, at + PERIOD).unwrap();
    record(&mut log, &svc, dir.path(), at + PERIOD + 17);
    claim_at(&svc, at + 2 * PERIOD).unwrap();
    record(&mut log, &svc, dir.path(), at + 2 * PERIOD + 7);
    let s = svc.store_guard().unwrap();
    let spans = records(&log[2..]);
    let now = at + 2 * PERIOD + 50;
    assert!(lineage::review(&s, &spans, now).is_ok());
    assert_eq!(s.conn.execute(
        "DELETE FROM events WHERE seq=(SELECT MIN(seq) FROM events WHERE event_type='provider.rotation_applied')",[]
    ).unwrap(),1);
    assert!(lineage::review(&s, &spans, now).is_err());
}

#[test]
fn r1091_current_appointment_original_approval_clock_and_events_are_all_rechecked_during_admission()
{
    let (_dir, _f, svc, at, log) = start();
    let s = svc.store_guard().unwrap();
    let spans = records(&log);
    let check = || lineage::review(&s, &spans, at + 60);
    let gate = check().unwrap().remaining.unwrap();
    for sql in [
        "DELETE FROM settings WHERE key GLOB 'provider.choice.v1.*'",
        "UPDATE settings SET updated_at=updated_at+1 WHERE key GLOB 'provider.choice.v1.*'",
        "UPDATE settings SET value_json=json_set(value_json,'$.rotation.series.index',0) WHERE key GLOB 'provider.choice.v1.*'",
        "UPDATE settings SET value_json=json_set(value_json,'$.rotation.series.approved_at',1) WHERE key GLOB 'provider.choice.v1.*'",
        "UPDATE settings SET value_json=json_remove(value_json,'$.rotation.series') WHERE key GLOB 'provider.choice.v1.*'",
        "DELETE FROM settings WHERE key GLOB 'provider.rotation.schedule.v1.*' AND json_extract(value_json,'$.series.index')=0",
        "UPDATE settings SET value_json=json_set(value_json,'$.previous',NULL) WHERE key GLOB 'provider.rotation.schedule.v1.*' AND json_extract(value_json,'$.series.index')=1",
        "UPDATE settings SET value_json=json_set(value_json,'$.seal','forged') WHERE key GLOB 'provider.rotation.applied.v1.*'",
        "DELETE FROM events WHERE seq=(SELECT MAX(seq) FROM events WHERE event_type='provider.rotation_scheduled')",
        "UPDATE events SET revision=2 WHERE event_type='provider.rotation_applied'",
    ] {
        s.conn.execute_batch("SAVEPOINT change_review").unwrap();
        assert_eq!(s.conn.execute(sql, []).unwrap(), 1);
        assert!(!gate.current(&s, at + 61), "{sql}");
        assert!(check().is_err(), "{sql}");
        s.conn
            .execute_batch("ROLLBACK TO change_review; RELEASE change_review")
            .unwrap();
        assert!(gate.current(&s, at + 62));
    }
}

#[test]
fn r1091_renewal_does_not_use_later_credentials_or_invent_consumption_for_an_unpaid_middle_login() {
    let (dir, _f, svc, at, mut log) = start();
    claim_at(&svc, at + PERIOD).unwrap();
    claim_at(&svc, at + 2 * PERIOD).unwrap();
    record(&mut log, &svc, dir.path(), at + 2 * PERIOD + 10);
    let s = svc.store_guard().unwrap();
    assert!(lineage::review(&s, &records(&log), at + 2 * PERIOD + 100).is_err());
}

#[test]
fn r1091_review_does_not_redeem_future_credentials_and_the_next_scheduler_check_still_freezes_a_missing_slot()
 {
    let (dir, _f, svc, at, log) = start();
    let root = dir.path();
    let future = root.join("provider-login/claude-code/accounts/account-2/credential.json");
    std::fs::remove_file(future).unwrap();
    let spans = records(&log);
    let now = at + 60;
    let chain = lineage::review(&svc.store_guard().unwrap(), &spans, now).unwrap();
    assert!(lineage::verify_files(root, &spans, &chain, now, now + 100, || Ok(())).is_ok());
    claim_at(&svc, at + PERIOD).unwrap();
    assert_eq!(ledger(&svc, "provider.rotation_blocked"), 1);
    assert_eq!(ledger(&svc, "provider.rotation_applied"), 1);
    assert!(
        !chain
            .remaining
            .unwrap()
            .current(&svc.store_guard().unwrap(), at + PERIOD)
    );
}

#[path = "provider_idle_window_tests.rs"]
mod idle;
