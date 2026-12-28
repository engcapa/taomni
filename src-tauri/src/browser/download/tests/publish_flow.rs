//! Atomic publication, overwrite identity, conflict handling and retry.

use super::super::publish;
use super::support::*;
use crate::browser::model::{DownloadState as State, ErrorCode};
use std::time::Duration;

fn slow_reply() -> Reply {
    Reply::resource_with(ResourceOptions {
        chunk_size: 1024,
        chunk_delay_ms: 80,
        ..Default::default()
    })
}

#[test]
fn overwrite_keeps_old_target_until_the_atomic_publish_step() {
    let body = body_of(16_000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply());
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("report.bin");
    std::fs::write(&target, b"old-version").unwrap();
    let harness = Harness::new();
    let offer = harness.make_offer(&server.url("/report.bin"), "report.bin");
    let task_id = harness
        .choose(&offer.offer_id, &target, true)
        .task_id
        .unwrap();
    harness.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 1024
    });
    assert_eq!(std::fs::read(&target).unwrap(), b"old-version");
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert_eq!(
        task.actual_sha256.as_deref(),
        Some(sha256_hex(&body).as_str())
    );
    assert!(task.error.is_none());
    assert_eq!(server.request_count(), 1);
    let partial = publish::partial_path_for(dir.path().canonicalize().unwrap().as_path(), &task_id);
    assert!(!partial.exists());
}

#[test]
fn target_created_during_download_refuses_publish_and_local_retry_publishes_without_network() {
    let body = body_of(12_000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply());
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("race.bin");
    let harness = Harness::new();
    let (task_id, _) = harness.start(&server.url("/race.bin"), dir.path(), "race.bin");
    harness.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 1024
    });
    // A different file appears where the user chose a non-existing target.
    std::fs::write(&target, b"external-file").unwrap();
    let failed = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Failed);
    let error = failed.error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::OverwriteRequired);
    assert_eq!(error.detail_id.as_deref(), Some("overwrite-required"));
    assert!(error.retryable);
    assert!(failed.can_retry);
    assert!(failed.can_cleanup);
    assert_eq!(std::fs::read(&target).unwrap(), b"external-file");
    let partial = publish::partial_path_for(dir.path().canonicalize().unwrap().as_path(), &task_id);
    assert_eq!(
        std::fs::read(&partial).unwrap(),
        body,
        "verified partial kept intact"
    );
    assert_eq!(server.request_count(), 1);

    // Resolve the conflict and retry: local verification + publish only.
    std::fs::remove_file(&target).unwrap();
    harness.clear_events();
    harness.manager.retry(&task_id).unwrap();
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert_eq!(
        task.actual_sha256.as_deref(),
        Some(sha256_hex(&body).as_str())
    );
    assert_eq!(
        server.request_count(),
        1,
        "local publish retry must not hit the network again"
    );
    assert!(harness.events().iter().any(|(delta, _)| {
        delta
            .task
            .as_ref()
            .is_some_and(|task| task.state == State::Verifying)
    }));
    assert!(!partial.exists());
}

#[test]
fn changed_target_identity_refuses_overwrite_even_after_retry() {
    let body = body_of(12_000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply());
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("identity.bin");
    std::fs::write(&target, b"old-content").unwrap();
    let harness = Harness::new();
    let offer = harness.make_offer(&server.url("/identity.bin"), "identity.bin");
    let task_id = harness
        .choose(&offer.offer_id, &target, true)
        .task_id
        .unwrap();
    harness.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 1024
    });
    // The user-confirmed file is edited in place while the transfer runs.
    std::fs::write(&target, b"external-edit-that-changed-the-file").unwrap();
    let failed = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Failed);
    let error = failed.error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::OverwriteRequired);
    assert_eq!(error.detail_id.as_deref(), Some("target-changed"));
    assert_eq!(
        std::fs::read(&target).unwrap(),
        b"external-edit-that-changed-the-file"
    );
    assert_eq!(server.request_count(), 1);

    harness.manager.retry(&task_id).unwrap();
    let failed_again = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Failed);
    assert_eq!(
        failed_again.error.as_ref().unwrap().detail_id.as_deref(),
        Some("target-changed")
    );
    assert_eq!(
        std::fs::read(&target).unwrap(),
        b"external-edit-that-changed-the-file"
    );
    assert_eq!(
        server.request_count(),
        1,
        "no re-download for a local publish failure"
    );
    // Cleanup removes only the partial, never the conflicting target.
    harness.manager.cleanup(&task_id).unwrap();
    let after = harness.task(&task_id).unwrap();
    assert!(!after.can_cleanup);
    let partial = publish::partial_path_for(dir.path().canonicalize().unwrap().as_path(), &task_id);
    assert!(!partial.exists());
    assert_eq!(
        std::fs::read(&target).unwrap(),
        b"external-edit-that-changed-the-file"
    );
    harness.manager.remove_record(&task_id).unwrap();
    assert_eq!(
        std::fs::read(&target).unwrap(),
        b"external-edit-that-changed-the-file"
    );
}

#[test]
fn replaced_parent_directory_is_detected_before_publish() {
    let body = body_of(12_000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply());
    let root = tempfile::tempdir().unwrap();
    let target_dir = root.path().join("out");
    std::fs::create_dir(&target_dir).unwrap();
    let target = target_dir.join("data.bin");
    let harness = Harness::new();
    let offer = harness.make_offer(&server.url("/data.bin"), "data.bin");
    let task_id = harness
        .choose(&offer.offer_id, &target, false)
        .task_id
        .unwrap();
    harness.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 1024
    });
    // Windows pins the parent while the writer owns its partial. Force a
    // local publish conflict, then replace the directory before retrying
    // the verified bytes. The retry must still check the original identity.
    #[cfg(windows)]
    {
        std::fs::write(&target, b"other writer").unwrap();
        let conflict = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Failed);
        assert_eq!(conflict.error.unwrap().code, ErrorCode::OverwriteRequired);
        let partial = publish::partial_path_for(&target_dir, &task_id);
        assert_eq!(std::fs::read(partial).unwrap(), body);
        assert_eq!(std::fs::read(&target).unwrap(), b"other writer");
    }
    // Swap the whole directory behind the task's back (path replacement).
    let moved = root.path().join("out-old");
    std::fs::rename(&target_dir, &moved).unwrap();
    std::fs::create_dir(&target_dir).unwrap();
    #[cfg(windows)]
    let error = harness.manager.retry(&task_id).unwrap_err();
    #[cfg(not(windows))]
    let error = harness
        .wait_for_sync(&task_id, WAIT, |task| task.state == State::Failed)
        .error
        .unwrap();
    assert_eq!(harness.task(&task_id).unwrap().state, State::Failed);
    assert_eq!(error.code, ErrorCode::StorageFailed);
    assert_eq!(error.detail_id.as_deref(), Some("target-dir-changed"));
    assert!(!target.exists(), "new directory must not receive the file");
    assert!(!std::fs::read_dir(&target_dir).unwrap().any(|_| true));
    assert_eq!(server.request_count(), 1);
    // Cleanup only targets the recorded partial path; a missing partial is a
    // successful no-op and never touches the replaced directory.
    harness.manager.cleanup(&task_id).unwrap();
    assert!(!target.exists());
    #[cfg(windows)]
    {
        assert_eq!(
            std::fs::read(moved.join("data.bin")).unwrap(),
            b"other writer"
        );
        let partial = publish::partial_path_for(&moved, &task_id);
        assert_eq!(std::fs::read(partial).unwrap(), body);
    }
}

#[test]
fn cleanup_after_failed_verification_removes_partial_but_never_the_target() {
    let body = body_of(900);
    let server = TestServer::start(body.clone());
    server.script(vec![Reply::resource_with(ResourceOptions {
        content_digest: Some(content_digest_header(b"wrong")),
        ..Default::default()
    })]);
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("bad.bin");
    let harness = Harness::new();
    let (task_id, _) = harness.start(&server.url("/bad.bin"), dir.path(), "bad.bin");
    let failed = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Failed);
    assert_eq!(
        failed.error.as_ref().unwrap().code,
        ErrorCode::IntegrityFailed
    );
    let partial = publish::partial_path_for(dir.path().canonicalize().unwrap().as_path(), &task_id);
    assert!(partial.exists());
    assert!(!target.exists());
    harness.manager.cleanup(&task_id).unwrap();
    assert!(!partial.exists());
    let task = harness.task(&task_id).unwrap();
    assert!(!task.can_cleanup);
    assert_eq!(task.state, State::Failed);
    // Cleanup is idempotent and never creates/removes a target.
    harness.manager.cleanup(&task_id).unwrap();
    assert!(!target.exists());
    assert!(!partial.exists());
    // A completed task's cleanup is a no-op and never removes the target.
    server.set_default(Reply::resource());
    server.script(vec![]);
    let (ok_id, ok_target) = harness.start(&server.url("/ok.bin"), dir.path(), "ok.bin");
    let _ = harness.wait_for_sync(&ok_id, WAIT, |task| task.state == State::Completed);
    harness.manager.cleanup(&ok_id).unwrap();
    assert!(ok_target.exists());
    let _ = Duration::from_millis(1);
}

/// Exercise the user-facing retry/choice/answer protocol instead of injecting
/// an already-authorized target into the task record.
#[test]
fn publish_reconsent_binds_replacement_owner_and_verifies_the_copy_without_a_second_request() {
    let body = body_of(14_000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply());
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let (task, target) = harness.start(&server.url("/publish.bin"), dir.path(), "publish.bin");
    harness.wait_for_sync(&task, WAIT, |t| {
        t.state == State::Downloading && t.received_bytes >= 1024
    });
    std::fs::write(&target, b"kept-original").unwrap();
    harness.wait_for_sync(&task, WAIT, |t| t.state == State::Failed);
    let current = || {
        harness
            .manager
            .snapshot()
            .2
            .into_iter()
            .find(|d| d.task_id.as_deref() == Some(&task))
            .expect("owner challenge")
    };
    harness.manager.retry(&task).unwrap();
    let first = current();
    assert_eq!(first.kind, "publish-target");
    assert!(first.offer_id.is_none());
    assert!(
        harness
            .manager
            .reselect_publish(
                "another-window",
                &first.decision_id,
                &other.path().join("new.bin")
            )
            .is_err()
    );
    std::fs::write(&target, b"second-newer-incumbent").unwrap();
    let second = harness
        .manager
        .answer_with_outcome(&first.decision_id, "overwrite")
        .unwrap()
        .decision_id
        .unwrap();
    assert_ne!(first.decision_id, second);
    assert_eq!(std::fs::read(&target).unwrap(), b"second-newer-incumbent");
    assert!(
        harness
            .manager
            .answer(&first.decision_id, "overwrite")
            .is_err()
    );
    assert!(
        harness
            .manager
            .answer_with_outcome(&second, "cancel")
            .unwrap()
            .cancelled
    );
    let original_partial = publish::partial_path_for(&dir.path().canonicalize().unwrap(), &task);
    assert_eq!(std::fs::read(&original_partial).unwrap(), body);
    harness.manager.retry(&task).unwrap();
    let chosen = other.path().join("new.bin");
    let owner = harness.manager.owner_for_task(&task).unwrap();
    let fresh = harness
        .manager
        .reselect_publish(&owner, &current().decision_id, &chosen)
        .unwrap()
        .decision_id
        .unwrap();
    assert!(!chosen.exists());
    assert!(original_partial.exists());
    assert!(
        harness.manager.answer(&fresh, "overwrite").is_err(),
        "a new path is not an overwrite quote"
    );
    harness.manager.answer(&fresh, "save-here").unwrap();
    let finished = harness.wait_for_sync(&task, WAIT, |t| t.state == State::Completed);
    assert_eq!(std::fs::read(&chosen).unwrap(), body);
    assert_eq!(finished.actual_sha256, Some(sha256_hex(&body)));
    assert_eq!(std::fs::read(&target).unwrap(), b"second-newer-incumbent");
    assert!(!original_partial.exists());
    assert_eq!(
        server.request_count(),
        1,
        "all reviews and the transfer across directories were local"
    );
}
