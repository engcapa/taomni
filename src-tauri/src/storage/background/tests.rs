use super::*;

#[test]
fn only_successful_matching_passes_acknowledge_changes() {
    let id = Uuid::new_v4();
    let mut reports = Reports::default();
    reports.changed(id);
    let first = reports.dirty.get(&id).copied();
    reports.finish(Uuid::new_v4(), None, Health::default());
    assert_eq!(reports.snapshot()[&id].pending, 1);
    reports.finish(
        id,
        first,
        Health {
            error: Some("NETWORK".into()),
            ..Default::default()
        },
    );
    assert_eq!(reports.snapshot()[&id].pending, 1);
    reports.changed(id);
    reports.finish(id, first, Health::default());
    assert_eq!(reports.snapshot()[&id].pending, 1);
    reports.finish(id, reports.dirty.get(&id).copied(), Health::default());
    assert_eq!(reports.snapshot()[&id].pending, 0);
}

#[tokio::test]
async fn a_foreground_request_waits_for_a_short_probe_and_prevents_the_next_one() {
    let worker = Worker::default();
    let probe = worker.admission.try_write().unwrap();
    let acquire = worker.foreground();
    tokio::pin!(acquire);
    tokio::select! {
        biased;
        _ = &mut acquire => panic!("foreground must wait for the active probe"),
        _ = tokio::task::yield_now() => {}
    }
    drop(probe);
    // The waiting reader has precedence even before the next executor tick.
    assert!(worker.admission.try_write().is_err());
    let foreground = acquire.await.unwrap();
    assert!(worker.admission.try_write().is_err());
    // Other foreground commands still reach the cross-process profile lock.
    assert!(worker.admission.try_read().is_ok());
    drop(foreground);
    assert!(worker.admission.try_write().is_ok());
}

#[test]
fn only_actual_commits_advance_the_last_sync_time() {
    let worker = Worker::default();
    let id = Uuid::new_v4();
    let head = Uuid::new_v4();
    let mut reports = worker.reports.lock().unwrap();
    reports.finish(
        id,
        None,
        Health {
            checked_at: 42,
            heads: vec![head],
            catalog_read: true,
            ..Default::default()
        },
    );
    drop(reports);
    worker.activity(id, Activity::Observed, true);
    assert_eq!(worker.snapshot()[&id].last_synced_at, None);
    worker.activity(id, Activity::Committed, true);
    let synced = worker.snapshot()[&id].last_synced_at.unwrap();
    worker.reports.lock().unwrap().finish(
        id,
        None,
        Health {
            checked_at: 47,
            error: Some("NETWORK".into()),
            ..Default::default()
        },
    );
    let snapshot = worker.snapshot();
    assert_eq!(snapshot[&id].last_synced_at, Some(synced));
    assert_eq!(snapshot[&id].checked_at, 47);
    assert_eq!(snapshot[&id].heads, vec![head]);
}

#[test]
fn probe_metrics_include_request_retries_without_record_contents() {
    let worker = Worker::default();
    let id = Uuid::new_v4();
    for retry in [false, true] {
        worker.activity(
            id,
            Activity::Request {
                retry,
                header_wait: Duration::from_millis(20),
            },
            true,
        );
    }
    let snapshot = worker.snapshot();
    let metrics = snapshot.get(&id).and_then(|s| s.metrics.as_ref());
    if cfg!(debug_assertions) {
        let metrics = metrics.unwrap();
        assert_eq!(metrics.requests, 2);
        assert_eq!(metrics.retries, 1);
        assert_eq!(metrics.header_wait_ms, 40);
    } else {
        assert!(metrics.is_none());
    }
}
