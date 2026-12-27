use super::support::*;
use crate::browser::model::DownloadState;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pending_native_responses_need_no_temp_and_only_release_after_choosing() {
    let h = Harness::new();
    let fake = h.attach_fake_engine();
    let dir = tempfile::tempdir().unwrap();
    let url = "https://files.example.test/large.bin";
    let mut offers = vec![];
    for i in 0..10 {
        let id = format!("held-response-{i}");
        fake.running(&id, 0, Some(5 * 1024 * 1024 * 1024));
        let o = h
            .make_engine_offer(
                &id,
                url,
                "large.bin",
                "UNKNOWN",
                None,
                None,
                Some(5 * 1024 * 1024 * 1024),
            )
            .unwrap()
            .unwrap();
        assert_eq!(fake.accepted(&id), 0);
        assert!(!h.engine_temp_exists(&id));
        offers.push((id, o));
    }
    let e = h
        .make_engine_offer(
            "held-response-11",
            url,
            "large.bin",
            "UNKNOWN",
            None,
            None,
            None,
        )
        .unwrap_err();
    assert_eq!(e.detail_id.as_deref(), Some("download-pending-limit"));
    assert!(e.retryable);
    h.manager
        .choose(&offers[0].1.offer_id, None, false)
        .unwrap();
    assert_eq!(fake.accepted(&offers[0].0), 0);
    assert_eq!(fake.cancel_count(&offers[0].0), 1);
    let replacement = h
        .make_engine_offer(
            "held-response-12",
            url,
            "large.bin",
            "UNKNOWN",
            None,
            None,
            None,
        )
        .unwrap()
        .unwrap();
    h.manager
        .choose(&replacement.offer_id, None, false)
        .unwrap();
    let (native, o) = &offers[1];
    let task = h
        .choose(&o.offer_id, &dir.path().join("large.bin"), false)
        .task_id
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while fake.accepted(native) == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await
        }
    })
    .await
    .unwrap();
    assert_eq!(fake.accepted(native), 1);
    assert!(!dir.path().join("large.bin").exists());
    h.manager.cancel(&task).unwrap();
    h.wait_state(&task, DownloadState::Cancelled, WAIT).await;
}
