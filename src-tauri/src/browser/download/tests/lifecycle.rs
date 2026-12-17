//! Lifecycle: cancel/retry/remove/cleanup/reveal, shutdown, journal privacy.

use super::super::journal::{Journal, LoadOutcome};
use super::super::publish;
use super::support::*;
use crate::browser::model::{DownloadState as State, ErrorCode};
use crate::runtime::paths::ProfilePaths;
use std::time::Duration;

fn slow_reply() -> Reply {
    Reply::resource_with(ResourceOptions {
        chunk_size: 1024,
        chunk_delay_ms: 80,
        ..Default::default()
    })
}

#[test]
fn cancel_then_retry_downloads_from_zero_without_range() {
    let body = body_of(20_000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply());
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let (task_id, target) = harness.start(
        &server.url("/cancel-retry.bin"),
        dir.path(),
        "cancel-retry.bin",
    );
    harness.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 2048
    });
    harness.manager.cancel(&task_id).unwrap();
    let cancelled = harness.task(&task_id).unwrap();
    assert_eq!(cancelled.state, State::Cancelled);
    assert!(cancelled.can_retry);
    assert!(!target.exists());
    let partial = publish::partial_path_for(dir.path().canonicalize().unwrap().as_path(), &task_id);
    assert!(!partial.exists());

    server.set_default(Reply::resource());
    harness.manager.retry(&task_id).unwrap();
    let done = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert_eq!(
        done.actual_sha256.as_deref(),
        Some(sha256_hex(&body).as_str())
    );
    assert_eq!(server.request_count(), 2);
    assert!(
        server.requests()[1].header("range").is_none(),
        "a cancelled task restarts from zero rather than trusting an unverified prefix"
    );
}

#[test]
fn cancelling_a_failed_task_cleans_its_partial_and_keeps_old_target() {
    let body = body_of(1500);
    let server = TestServer::start(body.clone());
    server.script(vec![Reply::resource_with(ResourceOptions {
        content_digest: Some(content_digest_header(b"mismatch")),
        ..Default::default()
    })]);
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("failed-cancel.bin");
    std::fs::write(&target, b"old-target").unwrap();
    let harness = Harness::new();
    let offer = harness.make_offer(&server.url("/failed-cancel.bin"), "failed-cancel.bin");
    let task_id = harness
        .choose(&offer.offer_id, &target, true)
        .task_id
        .unwrap();
    let failed = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Failed);
    assert_eq!(
        failed.error.as_ref().unwrap().code,
        ErrorCode::IntegrityFailed
    );
    let partial = publish::partial_path_for(dir.path().canonicalize().unwrap().as_path(), &task_id);
    assert!(partial.exists());
    harness.manager.cancel(&task_id).unwrap();
    let cancelled = harness.task(&task_id).unwrap();
    assert_eq!(cancelled.state, State::Cancelled);
    assert!(!cancelled.can_cleanup);
    assert!(cancelled.error.is_none());
    assert!(!partial.exists());
    assert_eq!(std::fs::read(&target).unwrap(), b"old-target");
}

#[test]
fn needs_source_retry_is_explicit_and_does_not_synthesise_another_request() {
    let body = body_of(1300);
    let server = TestServer::start(body.clone());
    server.script(vec![Reply::fixed(401).body("login-required")]);
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let (task_id, target) = harness.start(
        &server.url("/needs-source.bin"),
        dir.path(),
        "needs-source.bin",
    );
    let needs = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::NeedsSource);
    assert_eq!(
        needs.error.as_ref().unwrap().detail_id.as_deref(),
        Some("auth-expired")
    );
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(server.request_count(), 1, "needsSource never auto-retries");

    server.set_default(Reply::resource());
    harness.manager.retry(&task_id).unwrap();
    let done = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert_eq!(
        done.actual_sha256.as_deref(),
        Some(sha256_hex(&body).as_str())
    );
    assert_eq!(server.request_count(), 2);
}

#[test]
fn remove_record_requires_terminal_state_and_never_deletes_files() {
    let body = body_of(12_000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply());
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    // Active task cannot be removed.
    let (task_id, target) = harness.start(&server.url("/remove.bin"), dir.path(), "remove.bin");
    harness.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 1024
    });
    let error = harness.manager.remove_record(&task_id).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unavailable);
    assert_eq!(error.detail_id.as_deref(), Some("task-active"));
    // Paused task (active per state machine) also cannot be removed.
    harness.manager.pause(&task_id).unwrap();
    let error = harness.manager.remove_record(&task_id).unwrap_err();
    assert_eq!(error.detail_id.as_deref(), Some("task-active"));
    // Completed task record can be removed; target stays.
    harness.clear_events();
    server.set_default(Reply::resource());
    harness.manager.resume(&task_id).unwrap();
    harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    harness.clear_events();
    harness.manager.remove_record(&task_id).unwrap();
    assert!(harness.task(&task_id).is_none());
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert_eq!(harness.removed_task_ids(), vec![task_id.clone()]);
    assert!(
        harness
            .events()
            .iter()
            .all(|(delta, owner)| delta.removed_task_id.is_some() && owner == "main")
    );
}

#[test]
fn reveal_parent_validates_task_and_folder_without_launching_anything() {
    let body = body_of(600);
    let server = TestServer::start(body.clone());
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().join("out");
    std::fs::create_dir(&parent).unwrap();
    let harness = Harness::new();
    let offer = harness.make_offer(&server.url("/reveal.bin"), "reveal.bin");
    let task_id = harness
        .choose(&offer.offer_id, &parent.join("reveal.bin"), false)
        .task_id
        .unwrap();
    harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    let resolved = harness.manager.reveal_parent(&task_id).unwrap();
    assert_eq!(resolved, parent.canonicalize().unwrap());
    let error = harness.manager.reveal_parent("missing-task").unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    // If the folder disappeared, reveal reports a safe storage error.
    std::fs::remove_dir_all(&parent).unwrap();
    let error = harness.manager.reveal_parent(&task_id).unwrap_err();
    assert_eq!(error.code, ErrorCode::StorageFailed);
    assert_eq!(error.detail_id.as_deref(), Some("target-missing"));
}

#[test]
fn shutdown_pauses_workers_blocks_new_work_and_preserves_partials() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ProfilePaths::isolated(dir.path());
    let work = dir.path().join("downloads");
    std::fs::create_dir_all(&work).unwrap();
    let body = body_of(12_000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply());
    let target = work.join("shutdown.bin");
    let h1 = Harness::open(paths.clone());
    let (task_id, _) = h1.start(&server.url("/shutdown.bin"), &work, "shutdown.bin");
    h1.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 2048
    });
    h1.manager.shutdown();
    let paused = h1.task(&task_id).unwrap();
    assert_eq!(paused.state, State::Paused);
    let paused_len = paused.received_bytes;
    assert!(paused_len >= 2048 && paused_len < 12_000);
    let partial = publish::partial_path_for(work.canonicalize().unwrap().as_path(), &task_id);
    assert_eq!(std::fs::metadata(&partial).unwrap().len(), paused_len);
    assert!(!target.exists());
    // After shutdown no new offer/task/resume is accepted.
    let error = h1
        .make_offer_for(&server.url("/late.bin"), "late.bin", "main")
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Unavailable);
    assert_eq!(error.detail_id.as_deref(), Some("shutting-down"));
    let error = h1.manager.resume(&task_id).unwrap_err();
    assert_eq!(error.detail_id.as_deref(), Some("shutting-down"));
    assert_eq!(h1.manager.pause(&task_id).unwrap(), ());
    h1.manager.shutdown();
    drop(h1);

    // Restart: partial is intact and resumable.
    let h2 = Harness::open(paths.clone());
    h2.manager.restore().unwrap();
    let restored = h2.task(&task_id).unwrap();
    assert_eq!(restored.state, State::Paused);
    assert_eq!(restored.received_bytes, paused_len);
    server.set_default(Reply::resource());
    h2.manager.resume(&task_id).unwrap();
    let done = h2.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert_eq!(
        done.actual_sha256.as_deref(),
        Some(sha256_hex(&body).as_str())
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[1].header("range"),
        Some(format!("bytes={paused_len}-").as_str())
    );
}

#[test]
fn journal_is_owner_only_and_contains_no_plaintext_url_owner_or_filename() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ProfilePaths::isolated(dir.path());
    let work = dir.path().join("downloads");
    std::fs::create_dir_all(&work).unwrap();
    let body = body_of(9000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply());
    let h = Harness::open(paths.clone());
    let offer = h
        .make_offer_for(
            &server.url("/secret-file.bin?token=TOPSECRET&user=alice"),
            "secret-file.bin",
            "browser-secret-window",
        )
        .unwrap()
        .unwrap();
    let target = work.join("secret-file.bin");
    let task_id = h.choose(&offer.offer_id, &target, false).task_id.unwrap();
    h.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 2048
    });
    h.manager.pause(&task_id).unwrap();
    let journal_path = paths.data.join("browser/private/downloads/tasks.json");
    let raw = std::fs::read_to_string(&journal_path).unwrap();
    let work_text = work.to_string_lossy().into_owned();
    for forbidden in [
        "TOPSECRET",
        "alice",
        "secret-file.bin",
        "browser-secret-window",
        "127.0.0.1",
        ".taomni-",
        work_text.as_str(),
    ] {
        assert!(
            !raw.contains(forbidden),
            "journal leaked {forbidden:?}: {raw}"
        );
    }
    let envelope: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(envelope["schema"], 1);
    assert!(
        envelope["ciphertext"]
            .as_str()
            .is_some_and(|value| value.len() > 64)
    );

    // The decrypted payload still round-trips all sensitive fields.
    match Journal::new(&paths).load(&paths) {
        LoadOutcome::Loaded(entries) => {
            assert_eq!(entries.len(), 1);
            assert_eq!(
                entries[0].url,
                server.url("/secret-file.bin?token=TOPSECRET&user=alice")
            );
            assert_eq!(entries[0].owner_window, "browser-secret-window");
            let expected_target = work.canonicalize().unwrap().join("secret-file.bin");
            assert_eq!(
                entries[0].target_path,
                expected_target.to_string_lossy().into_owned()
            );
        }
        other => panic!(
            "unexpected load outcome {}",
            matches!(&other, LoadOutcome::Missing)
        ),
    }
    // The delta delivered to the renderer never contains URL/owner internals.
    let serialized = serde_json::to_string(
        &h.events()
            .into_iter()
            .map(|(delta, _)| delta)
            .collect::<Vec<_>>(),
    )
    .unwrap();
    assert!(!serialized.contains("TOPSECRET"));
    assert!(!serialized.contains("browser-secret-window"));
    assert!(!serialized.contains("alice"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file_mode = std::fs::metadata(&journal_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(file_mode, 0o600, "journal file must be owner-only");
        let dir_mode = std::fs::metadata(paths.data.join("browser/private/downloads"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700, "private download dir must be owner-only");
        let private_mode = std::fs::metadata(paths.data.join("browser/private"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(private_mode, 0o700, "private dir must be owner-only");
    }
}
