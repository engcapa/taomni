//! S08 restart-hint regression: an explicit whole-file Retry (ResetAll) and a
//! Range-ignored 200 full restart keep `restarted` set on the task snapshot
//! until completion and after reopening/restoring. Normal first downloads,
//! normal 206 resumes and local publish-only retries never set it.

use super::support::*;
use crate::browser::model::{DownloadState as State, ErrorCode};
use crate::runtime::paths::ProfilePaths;

fn slow_reply(etag: &str, delay_ms: u64) -> Reply {
    Reply::resource_with(ResourceOptions {
        etag: Some(etag.to_owned()),
        chunk_size: 1024,
        chunk_delay_ms: delay_ms,
        ..Default::default()
    })
}

fn profile() -> (tempfile::TempDir, ProfilePaths) {
    let dir = tempfile::tempdir().unwrap();
    let paths = ProfilePaths::isolated(dir.path());
    (dir, paths)
}

#[test]
fn explicit_restart_retry_marks_restarted_through_resume_completion_and_reopen() {
    let (dir, paths) = profile();
    let work = dir.path().join("downloads");
    std::fs::create_dir_all(&work).unwrap();
    let old = b"old-artifact".to_vec();
    let new_body = body_of(12_000);
    let server = TestServer::start(new_body.clone());
    server.set_default(slow_reply("\"v2\"", 80));
    let target = work.join("changing.bin");
    std::fs::write(&target, &old).unwrap();
    let h = Harness::open(paths.clone());
    let url = server.url("/download/changing");
    let offer = h
        .make_offer_with_identity(
            &url,
            "changing.bin",
            Some(&url),
            Some("application/octet-stream"),
            Some("\"v1\""),
            Some(new_body.len() as u64),
            None,
        )
        .unwrap()
        .expect("offer");
    let task_id = h
        .choose(&offer.offer_id, &target, true)
        .task_id
        .expect("task");

    // A validator change on the first replay requires an explicit restart and
    // is not itself a completed restart.
    let restart = h.wait_for_sync(&task_id, WAIT, |task| task.state == State::RestartRequired);
    assert!(
        !restart.restarted,
        "validator conflict is not a restart yet"
    );
    assert!(restart.can_retry);
    assert_eq!(std::fs::read(&target).unwrap(), old);
    assert_eq!(server.request_count(), 1);

    h.clear_events();
    h.manager.retry(&task_id).unwrap();
    // The explicit whole-file retry records the restart fact before the
    // network response arrives and exposes it on the first task snapshot.
    let connecting = h.task(&task_id).expect("task after retry");
    assert_eq!(connecting.state, State::Connecting);
    assert!(
        connecting.restarted,
        "explicit whole-file retry must set restarted"
    );
    assert!(
        h.events().iter().any(|(delta, _)| {
            delta
                .task
                .as_ref()
                .is_some_and(|task| task.state == State::Connecting && task.restarted)
        }),
        "retry delta must carry restarted"
    );
    h.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 1024 && task.restarted
    });
    // The old artifact stays protected until the atomic publish step.
    assert_eq!(std::fs::read(&target).unwrap(), old);

    // Pausing and resuming the restarted transfer with a 206 must preserve the
    // hint; this is no longer a "normal 206 resume" without a restart fact.
    h.manager.pause(&task_id).unwrap();
    let paused = h.wait_for_sync(&task_id, WAIT, |task| task.state == State::Paused);
    assert!(paused.restarted, "paused restarted task keeps the hint");
    let paused_len = paused.received_bytes;
    assert!(paused_len > 0 && paused_len < new_body.len() as u64);
    h.manager.resume(&task_id).unwrap();
    let completed = h.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), new_body);
    assert_eq!(
        completed.actual_sha256.as_deref(),
        Some(sha256_hex(&new_body).as_str())
    );
    assert!(completed.restarted, "completed restart keeps the hint");
    assert_eq!(server.request_count(), 3);
    let requests = server.requests();
    assert!(
        requests[1].header("range").is_none(),
        "explicit retry starts from byte zero"
    );
    assert_eq!(
        requests[2].header("range"),
        Some(format!("bytes={paused_len}-").as_str())
    );
    assert_eq!(requests[2].header("if-range"), Some("\"v2\""));
    assert!(
        h.events()
            .iter()
            .filter_map(|(delta, _)| delta.task.as_ref())
            .all(|task| task.restarted),
        "every retry/resume snapshot carries the restart fact"
    );

    // Reopening the panel/app restores the same completed task and hint.
    drop(h);
    let reopened = Harness::open(paths);
    reopened.manager.restore().unwrap();
    let restored = reopened.task(&task_id).expect("completed task restored");
    assert_eq!(restored.state, State::Completed);
    assert!(restored.restarted, "restart hint must remain after reopen");
    assert_eq!(
        restored.actual_sha256.as_deref(),
        Some(sha256_hex(&new_body).as_str())
    );
}

#[test]
fn range_ignored_200_resume_marks_restarted_through_completion_and_reopen() {
    let (dir, paths) = profile();
    let work = dir.path().join("downloads");
    std::fs::create_dir_all(&work).unwrap();
    let v1 = body_of(8000);
    let v2: Vec<u8> = body_of(9000)
        .into_iter()
        .map(|b| b.wrapping_add(5))
        .collect();
    let server = TestServer::start(v1.clone());
    server.set_default(slow_reply("\"v1\"", 80));
    let target = work.join("slow-changed.bin");
    let h = Harness::open(paths.clone());
    let url = server.url("/download/slow");
    let offer = h
        .make_offer_with_identity(
            &url,
            "slow-changed.bin",
            Some(&url),
            Some("application/octet-stream"),
            Some("\"v1\""),
            Some(v1.len() as u64),
            None,
        )
        .unwrap()
        .expect("offer");
    let task_id = h
        .choose(&offer.offer_id, &target, true)
        .task_id
        .expect("task");
    h.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 1024 && !task.restarted
    });
    h.manager.pause(&task_id).unwrap();
    let paused = h.wait_for_sync(&task_id, WAIT, |task| task.state == State::Paused);
    assert!(!paused.restarted, "a normal partial is not a restart");

    // The representation changed while paused: the server ignores the old
    // If-Range/Range and answers with a full 200 of the new bytes.
    server.set_body(v2.clone());
    server.set_default(Reply::resource_with(ResourceOptions {
        etag: Some("\"v2\"".into()),
        ignore_range: true,
        chunk_size: 1024,
        chunk_delay_ms: 80,
        ..Default::default()
    }));
    h.clear_events();
    h.manager.resume(&task_id).unwrap();
    let downloading = h.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.restarted
    });
    assert!(downloading.restarted);
    let completed = h.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), v2);
    assert_eq!(
        completed.actual_sha256.as_deref(),
        Some(sha256_hex(&v2).as_str())
    );
    assert_eq!(completed.total_bytes, Some(v2.len() as u64));
    assert!(completed.restarted, "full 200 restart keeps the hint");
    assert_eq!(server.request_count(), 2);
    let requests = server.requests();
    assert_eq!(
        requests[1].header("range"),
        Some(format!("bytes={}-", paused.received_bytes).as_str())
    );
    assert_eq!(requests[1].header("if-range"), Some("\"v1\""));
    let deltas: Vec<_> = h
        .events()
        .into_iter()
        .filter_map(|(delta, _)| delta.task)
        .collect();
    assert!(
        deltas
            .iter()
            .any(|task| task.state == State::Downloading && task.restarted),
        "download delta must expose the restart"
    );
    assert!(deltas.last().unwrap().restarted);

    drop(h);
    let reopened = Harness::open(paths);
    reopened.manager.restore().unwrap();
    let restored = reopened.task(&task_id).expect("completed task restored");
    assert_eq!(restored.state, State::Completed);
    assert!(restored.restarted, "restart hint must remain after reopen");
    assert_eq!(
        restored.actual_sha256.as_deref(),
        Some(sha256_hex(&v2).as_str())
    );
}

#[test]
fn normal_first_download_and_206_resume_never_mark_restarted() {
    let body = body_of(8000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply("\"v1\"", 80));
    let dir = tempfile::tempdir().unwrap();
    let h = Harness::new();
    let (task_id, target) = h.start(&server.url("/normal.bin"), dir.path(), "normal.bin");
    let downloading = h.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 1024
    });
    assert!(!downloading.restarted);
    h.manager.pause(&task_id).unwrap();
    let paused = h.wait_for_sync(&task_id, WAIT, |task| task.state == State::Paused);
    assert!(!paused.restarted);
    h.manager.resume(&task_id).unwrap();
    let completed = h.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert!(!completed.restarted, "normal 206 resume is not a restart");
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[1].header("range").is_some());
    assert!(
        h.events()
            .iter()
            .filter_map(|(delta, _)| delta.task.as_ref())
            .all(|task| !task.restarted)
    );
}

#[test]
fn local_publish_only_retry_never_marks_restarted() {
    let body = body_of(12_000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply("\"v1\"", 60));
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("race.bin");
    let h = Harness::new();
    let (task_id, _) = h.start(&server.url("/race.bin"), dir.path(), "race.bin");
    h.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 1024
    });
    std::fs::write(&target, b"external-file").unwrap();
    let failed = h.wait_for_sync(&task_id, WAIT, |task| task.state == State::Failed);
    assert_eq!(
        failed.error.as_ref().unwrap().code,
        ErrorCode::OverwriteRequired
    );
    assert!(!failed.restarted);
    std::fs::remove_file(&target).unwrap();
    h.clear_events();
    h.manager.retry(&task_id).unwrap();
    let completed = h.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert!(!completed.restarted, "local publish retry is not a restart");
    assert_eq!(server.request_count(), 1);
    assert!(
        h.events()
            .iter()
            .filter_map(|(delta, _)| delta.task.as_ref())
            .all(|task| !task.restarted)
    );
}
