//! A future window can only be used after the observed activation.
//! No clock override, provider process or real account is involved.
use super::*;
use crate::orchestration::billing_admission::Login;
use accounts::lineage::{self, Span};

fn event(owner: &OrchestrationService, id: &str, at: i64) -> i64 {
    owner
        .store_guard()
        .unwrap()
        .append_event(
            Some("run"),
            id,
            2,
            "dispatch.claimed",
            &json!({"fixture":true}),
            at,
        )
        .unwrap() as i64
}

fn chosen(svc: &OrchestrationService, root: &Path, at: i64) -> Login {
    accounts::login_for(&*svc.store_guard().unwrap(), root, PROVIDER, None, at)
        .unwrap()
        .unwrap()
}

fn pair<'a>(first: &'a Login, second: &'a Login, boundary: i64, claims: [i64; 2]) -> Vec<Span<'a>> {
    vec![
        Span {
            login: first,
            first: boundary - 20,
            last: boundary - 1,
            first_claim: claims[0],
            last_claim: claims[0],
        },
        Span {
            login: second,
            first: boundary + 8,
            last: boundary + 20,
            first_claim: claims[1],
            last_claim: claims[1],
        },
    ]
}

#[test]
fn r1071_the_same_timed_login_can_be_settled_only_after_approval_actual_switch_and_first_use() {
    let (folder, _f, svc, expiry) = setup();
    let root = folder.path();
    let before = chosen(&svc, root, now_ms());
    let first = event(&svc, "first", now_ms());
    perform(&svc, decision(&catalog(&svc))).unwrap();
    svc.commit(|s| {
        gate::claim(s, true, expiry - 1)?;
        assert!(accounts::login_for(s, root, PROVIDER, None, expiry - 1)?.unwrap() == before);
        gate::claim(s, true, expiry + 5)?;
        Ok(())
    })
    .unwrap();
    let after = chosen(&svc, root, expiry + 8);
    let second = event(&svc, "second", expiry + 8);
    let mut spans = pair(&before, &after, expiry, [first, second]);
    let now = expiry + 25;
    let s = svc.store_guard().unwrap();
    let chain = lineage::review(&s, &spans, now).unwrap();
    assert_eq!(chain.periods[0].window_start, None);
    assert_eq!(chain.periods[1].window_start, Some(expiry));
    assert!(chain.periods[1].scheduled.unwrap() < expiry);
    assert_eq!(chain.periods[1].activated, Some(expiry + 5));
    let guard = lineage::verify_files(root, &spans, &chain, now, now + 100, || Ok(())).unwrap();
    assert!(guard.current(root, now));
    assert!(guard.refresh(root, now).is_ok());
    spans[1].first = expiry + 4;
    assert!(lineage::review(&s, &spans, now).is_err());
    spans[1].first = expiry + 8;
    spans[0].last = expiry;
    assert!(lineage::review(&s, &spans, now).is_err());
}

#[test]
fn r1071_a_missing_record_or_wrong_scheduled_event_blocks_future_login_without_fallback() {
    for change in [
        "DELETE FROM settings WHERE key GLOB 'provider.rotation.schedule.v1.*'",
        "UPDATE settings SET value_json=json_remove(value_json,'$.window_start') WHERE key GLOB 'provider.rotation.schedule.v1.*'",
        "UPDATE settings SET value_json=json_set(value_json,'$.deadline',1) WHERE key GLOB 'provider.rotation.schedule.v1.*'",
        "UPDATE settings SET value_json=json_set(value_json,'$.approval','other') WHERE key GLOB 'provider.rotation.schedule.v1.*'",
        "UPDATE settings SET value_json=json_set(value_json,'$.expires',8888888888888) WHERE key GLOB 'provider.rotation.schedule.v1.*'",
        "UPDATE settings SET value_json=json_remove(value_json,'$.window_review') WHERE key GLOB 'provider.rotation.schedule.v1.*'",
        "UPDATE settings SET updated_at=updated_at+1 WHERE key GLOB 'provider.rotation.schedule.v1.*'",
        "DELETE FROM events WHERE event_type='provider.rotation_scheduled'",
        "UPDATE events SET projection_json='{}' WHERE event_type='provider.rotation_scheduled'",
    ] {
        let (dir, _f, svc, expiry) = setup();
        perform(&svc, decision(&catalog(&svc))).unwrap();
        svc.commit(|s|{
            assert_eq!(s.conn.execute(change,[]).unwrap(),1);
            gate::claim(s,true,expiry)?;
            gate::claim(s,true,expiry+1)?;
            assert!(accounts::login_for(s,dir.path(),PROVIDER,None,expiry+1).is_err(),"{change}");
            assert_eq!(s.conn.query_row("SELECT COUNT(*) FROM events WHERE event_type='provider.rotation_blocked'",[],|r|r.get::<_,u32>(0)).unwrap(),1);
            assert_eq!(s.conn.query_row("SELECT COUNT(*) FROM settings WHERE key GLOB 'provider.rotation.applied.v1.*'",[],|r|r.get::<_,u32>(0)).unwrap(),0);
            Ok(())
        }).unwrap();
    }
}

#[test]
fn r1071_the_historical_check_does_not_guess_deferred_approval_from_a_coinciding_date() {
    let (dir, f, svc, expiry) = setup();
    let root = dir.path();
    let before = chosen(&svc, root, now_ms());
    let first = event(&svc, "earlier", now_ms());
    perform(&svc, decision(&catalog(&svc))).unwrap();
    svc.commit(|s| gate::claim(s, true, expiry).map(drop))
        .unwrap();
    let after = chosen(&svc, root, expiry + 8);
    let second = event(&svc, "later", expiry + 8);
    let spans = pair(&before, &after, expiry, [first, second]);
    let s = svc.store_guard().unwrap();
    let now = expiry + 25;
    let mut chain = lineage::review(&s, &spans, now).unwrap();
    for invalid in [None, Some(expiry - 1), Some(expiry + 1)] {
        chain.periods[1].window_start = invalid;
        assert!(lineage::verify_files(root, &spans, &chain, now, now + 1, || Ok(())).is_err());
    }
    chain.periods[1].window_start = Some(expiry);
    let guard = lineage::verify_files(root, &spans, &chain, now, now + 1, || Ok(())).unwrap();
    next(
        root,
        &f,
        SLOT,
        successor(&f),
        expiry - 1,
        expiry + 500_000,
        b"second",
    );
    assert!(!guard.current(root, now));
    assert!(lineage::verify_files(root, &spans, &chain, now, now + 1, || Ok(())).is_err());
}

#[test]
fn r1071_future_review_and_usage_cannot_survive_a_changed_historical_start_or_document() {
    let (dir, _f, svc, expiry) = setup();
    let root = dir.path();
    let before = chosen(&svc, root, now_ms());
    let first = event(&svc, "first", now_ms());
    perform(&svc, decision(&catalog(&svc))).unwrap();
    svc.commit(|s| gate::claim(s, true, expiry + 2).map(drop))
        .unwrap();
    let after = chosen(&svc, root, expiry + 8);
    let second = event(&svc, "second", expiry + 8);
    let spans = pair(&before, &after, expiry, [first, second]);
    let s = svc.store_guard().unwrap();
    let now = expiry + 25;
    let chain = lineage::review(&s, &spans, now).unwrap();
    assert_eq!(chain.periods[1].window_start, Some(expiry));
    assert_eq!(s.conn.execute(
        "UPDATE settings SET value_json=json_remove(value_json,'$.window_start') WHERE key GLOB 'provider.rotation.schedule.v1.*'",[]
    ).unwrap(),1);
    assert!(lineage::review(&s, &spans, now).is_err());
    std::fs::remove_file(root.join("provider-login/claude-code/credential.proof.json")).unwrap();
    assert!(lineage::verify_files(root, &spans, &chain, now, now + 100, || Ok(())).is_err());
}
