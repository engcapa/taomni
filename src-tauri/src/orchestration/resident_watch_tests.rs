use super::*;
use crate::orchestration::service::OrchestrationService;
use tokio::sync::broadcast;
use watch::Cursor;

#[test]
fn r501_pages_only_current_pending_decisions_and_never_treats_old_events_as_new() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let f = Fixture::seed(&mut s);
    let old = f.open(&mut s, 1).unwrap();
    f.decide(&mut s, &old, "deny");
    let mut cursor = Cursor::current(&s).unwrap();
    let mut expected = Vec::new();
    for i in 0..35 {
        let item = f.open(&mut s, i + 2).unwrap();
        let seq = f.decide(&mut s, &item, "allow");
        if i == 4 {
            f.begin(&mut s, &item, Source::Live(true)).unwrap();
        } else {
            expected.push((seq, item.id));
        }
    }
    let first = cursor.next(&s).unwrap();
    assert_eq!(first.len(), 16);
    let late = f.open(&mut s, 44).unwrap();
    let late_seq = f.decide(&mut s, &late, "deny");
    let second = cursor.next(&s).unwrap();
    assert_eq!(second.len(), 16);
    let last = cursor.next(&s).unwrap();
    assert_eq!(last.len(), 2);
    let rows = first
        .into_iter()
        .chain(second)
        .chain(last)
        .map(|row| {
            assert_eq!(row.dispatch, f.origin.claim.dispatch_id);
            (row.seq, row.id)
        })
        .collect::<Vec<_>>();
    assert_eq!(rows, expected);
    let newer = cursor.next(&s).unwrap();
    assert_eq!(newer.len(), 1);
    assert_eq!(newer[0].seq, late_seq);
    assert_eq!(newer[0].id, late.id);
    assert!(cursor.next(&s).unwrap().is_empty());
    assert!(Cursor::current(&s).unwrap().next(&s).unwrap().is_empty());
}

#[test]
fn r501_a_real_broadcast_lag_does_not_drop_the_durable_decision() {
    let svc = OrchestrationService::open_in_memory("g").unwrap();
    let f = svc.commit(|s| Ok(Fixture::seed(s))).unwrap();
    let pending = svc.commit(|s| f.open(s, 3)).unwrap();
    let mut cursor = Cursor::current(&*svc.store_guard().unwrap()).unwrap();
    let mut events = svc.event_receiver();
    let decision = svc.commit(|s| Ok(f.decide(s, &pending, "deny"))).unwrap();
    for _ in 0..3 {
        svc.commit(|s| {
            for n in 0..200 {
                s.append_event(
                    Some(&f.origin.claim.run_id),
                    "other",
                    n,
                    "test.tick",
                    &json!({}),
                    f.now + 1,
                )
                .map_err(|_| stale())?;
            }
            Ok(())
        })
        .unwrap();
    }
    assert!(matches!(
        events.try_recv(),
        Err(broadcast::error::TryRecvError::Lagged(_))
    ));
    let mut s = svc.store_guard().unwrap();
    let rows = cursor.next(&s).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].seq, decision);
    let sent = f.begin(&mut s, &pending, Source::Ledger(decision)).unwrap();
    assert!(!sent.allow);
    assert!(cursor.next(&s).unwrap().is_empty());
    assert!(f.begin(&mut s, &pending, Source::Live(false)).is_err());
}

#[test]
fn r501_one_oversized_commit_can_hide_a_decision_without_lagging_the_receiver() {
    let svc = OrchestrationService::open_in_memory("g").unwrap();
    let f = svc.commit(|s| Ok(Fixture::seed(s))).unwrap();
    let item = svc.commit(|s| f.open(s, 5)).unwrap();
    let mut cursor = Cursor::current(&*svc.store_guard().unwrap()).unwrap();
    let mut events = svc.event_receiver();
    let seq = svc
        .commit(|s| {
            for n in 0..500 {
                s.append_event(
                    Some(&f.origin.claim.run_id),
                    "other",
                    n,
                    "test.progress",
                    &json!({}),
                    f.now + 1,
                )
                .map_err(|_| stale())?;
            }
            Ok(f.decide(s, &item, "allow"))
        })
        .unwrap();
    assert_eq!(events.len(), 500);
    while let Ok(event) = events.try_recv() {
        assert_ne!(event.entity_id, item.id);
    }
    let rows = cursor.next(&*svc.store_guard().unwrap()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].seq, seq);
    assert_eq!(rows[0].id, item.id);
    assert!(
        cursor
            .next(&*svc.store_guard().unwrap())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn r501_deferred_scan_excludes_reassigned_and_non_owner_approvals() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let f = Fixture::seed(&mut s);
    let mut cursor = Cursor::current(&s).unwrap();
    for i in 0..4 {
        let p = f.open(&mut s, i).unwrap();
        f.decide(&mut s, &p, "deny");
        let update = match i {
            0 => "UPDATE approvals SET owner_revision=3 WHERE id=?1",
            1 => "UPDATE approvals SET owner_label='other' WHERE id=?1",
            2 => "UPDATE approvals SET principal_ref='im:service' WHERE id=?1",
            _ => "UPDATE approvals SET action_binding_json='{}' WHERE id=?1",
        };
        s.conn.execute(update, [p.id]).unwrap();
    }
    assert!(cursor.next(&s).unwrap().is_empty());
}
