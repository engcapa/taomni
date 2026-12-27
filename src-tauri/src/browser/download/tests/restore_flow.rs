//! Restart recovery: encrypted persistence, prepare_exit, restore without
//! network I/O, explicit resume and recovery edge cases.

use super::super::journal::{Journal, LoadOutcome};
use super::support::*;
use crate::browser::model::{DownloadState as State, ErrorCode};
use crate::runtime::paths::ProfilePaths;
use std::time::Duration;

fn slow_reply(etag: Option<&str>) -> Reply {
    Reply::resource_with(ResourceOptions {
        etag: etag.map(str::to_owned),
        chunk_size: 1024,
        chunk_delay_ms: 80,
        ..Default::default()
    })
}

fn profile() -> (tempfile::TempDir, ProfilePaths) {
    let dir = tempfile::tempdir().unwrap();
    let paths = ProfilePaths::isolated(dir.path());
    (dir, paths)
}

#[test]
fn prepare_exit_flushes_paused_task_and_restore_waits_for_explicit_resume() {
    let (dir, paths) = profile();
    let work = dir.path().join("downloads");
    std::fs::create_dir_all(&work).unwrap();
    let body = body_of(12_000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply(Some("\"v1\"")));
    let target = work.join("restart.bin");
    let h1 = Harness::open(paths.clone());
    let offer = h1.make_offer(&server.url("/restart.bin?sig=SECRET"), "restart.bin");
    let task_id = h1.choose(&offer.offer_id, &target, false).task_id.unwrap();
    h1.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 2048
    });
    h1.manager.prepare_exit().unwrap();
    let paused = h1.task(&task_id).unwrap();
    assert_eq!(paused.state, State::Paused);
    let paused_len = paused.received_bytes;
    assert!(paused_len >= 2048 && paused_len < 12_000);
    assert_eq!(
        server.request_count(),
        1,
        "prepare_exit performs no new request"
    );

    // The journal on disk is encrypted and records the paused task.
    let raw =
        std::fs::read_to_string(paths.data.join("browser/private/downloads/tasks.json")).unwrap();
    assert!(
        !raw.contains("SECRET"),
        "URL query must not be plaintext: {raw}"
    );
    assert!(
        !raw.contains("restart.bin"),
        "file names must not be plaintext"
    );
    match Journal::new(&paths).load(&paths) {
        LoadOutcome::Loaded(entries) => {
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].id, task_id);
            assert_eq!(entries[0].state, State::Paused);
            assert_eq!(entries[0].received_bytes, paused_len);
            assert_eq!(entries[0].url, server.url("/restart.bin?sig=SECRET"));
            assert_eq!(entries[0].owner_window, "main");
        }
        other => panic!("unexpected journal state: {}", describe(&other)),
    }
    drop(h1);

    // Restart: restore lists the paused task, performs zero network requests
    // and emits no deltas (Core takes a snapshot).
    let h2 = Harness::open(paths.clone());
    h2.manager.restore().unwrap();
    assert!(h2.events().is_empty(), "restore must not emit deltas");
    let restored = h2.task(&task_id).expect("task restored");
    assert_eq!(restored.state, State::Paused);
    assert_eq!(restored.received_bytes, paused_len);
    assert_eq!(restored.restart_reason.as_deref(), Some("app-restarted"));
    assert!(restored.can_resume && restored.can_cancel);
    assert_eq!(h2.manager.owner_for_task(&task_id).as_deref(), Some("main"));
    assert_eq!(
        server.request_count(),
        1,
        "restore performs zero network requests"
    );
    std::thread::sleep(Duration::from_millis(160));
    assert_eq!(server.request_count(), 1);
    assert_eq!(
        h2.task(&task_id).unwrap().state,
        State::Paused,
        "no auto resume"
    );

    // Only an explicit resume reaches the network.
    h2.manager.resume(&task_id).unwrap();
    let done = h2.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert_eq!(
        done.actual_sha256.as_deref(),
        Some(sha256_hex(&body).as_str())
    );
    assert_eq!(server.request_count(), 2);
    let requests = server.requests();
    assert_eq!(
        requests[1].header("range"),
        Some(format!("bytes={paused_len}-").as_str())
    );
    assert_eq!(requests[1].header("if-range"), Some("\"v1\""));
}

#[test]
fn restore_without_strong_validator_requires_explicit_restart_then_redownloads() {
    let (dir, paths) = profile();
    let work = dir.path().join("downloads");
    std::fs::create_dir_all(&work).unwrap();
    let body = body_of(10_000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply(None));
    let target = work.join("no-validator.bin");
    let h1 = Harness::open(paths.clone());
    let (task_id, _) = h1.start(&server.url("/no-validator.bin"), &work, "no-validator.bin");
    h1.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 2048
    });
    // In-session pause without a strong validator is allowed.
    h1.manager.pause(&task_id).unwrap();
    h1.manager.prepare_exit().unwrap();
    let paused = h1.task(&task_id).unwrap();
    assert_eq!(paused.state, State::Paused);
    assert_eq!(paused.verifier.kind, "none");
    drop(h1);

    let h2 = Harness::open(paths.clone());
    h2.manager.restore().unwrap();
    let restored = h2.task(&task_id).unwrap();
    assert_eq!(restored.state, State::RestartRequired);
    assert_eq!(
        restored.restart_reason.as_deref(),
        Some("no-strong-validator")
    );
    let error = restored.error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::SourceChanged);
    assert_eq!(error.detail_id.as_deref(), Some("no-strong-validator"));
    assert!(restored.can_retry && restored.can_cleanup);
    assert!(!target.exists());
    assert_eq!(
        server.request_count(),
        1,
        "no network before explicit retry"
    );

    server.set_default(Reply::resource_with(ResourceOptions {
        etag: None,
        ..Default::default()
    }));
    h2.manager.retry(&task_id).unwrap();
    let done = h2.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert_eq!(
        done.actual_sha256.as_deref(),
        Some(sha256_hex(&body).as_str())
    );
    assert_eq!(done.expected_sha256, None);
    assert_eq!(done.checksum_kind.as_deref(), Some("none"));
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert!(
        requests[1].header("range").is_none(),
        "restart retry starts from zero"
    );
}

#[test]
fn restore_keeps_completed_tasks_listed_and_never_touches_them() {
    let (dir, paths) = profile();
    let work = dir.path().join("downloads");
    std::fs::create_dir_all(&work).unwrap();
    let body = body_of(2200);
    let server = TestServer::start(body.clone());
    let target = work.join("done.bin");
    let h1 = Harness::open(paths.clone());
    let (task_id, _) = h1.start(&server.url("/done.bin"), &work, "done.bin");
    let _ = h1.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    drop(h1);

    let h2 = Harness::open(paths.clone());
    h2.manager.restore().unwrap();
    let restored = h2.task(&task_id).expect("completed task listed");
    assert_eq!(restored.state, State::Completed);
    assert_eq!(
        restored.actual_sha256.as_deref(),
        Some(sha256_hex(&body).as_str())
    );
    assert_eq!(restored.completed_at.is_some(), true);
    assert!(
        !restored.can_pause && !restored.can_resume && !restored.can_cancel && !restored.can_retry
    );
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert_eq!(
        server.request_count(),
        1,
        "completed tasks never trigger network on restore"
    );
    assert!(h2.events().is_empty());
    assert!(h2.manager.resume(&task_id).is_err());
    assert!(h2.manager.retry(&task_id).is_err());
    assert!(h2.manager.cancel(&task_id).is_err());
    h2.manager.remove_record(&task_id).unwrap();
    assert!(
        target.exists(),
        "removing a record never deletes the published file"
    );
    assert!(h2.task(&task_id).is_none());
}

#[test]
fn paused_before_any_bytes_restores_as_paused_and_resumes_fresh() {
    let (dir, paths) = profile();
    let work = dir.path().join("downloads");
    std::fs::create_dir_all(&work).unwrap();
    let body = body_of(4000);
    let server = TestServer::start(body.clone());
    server.set_default(Reply::resource_with(ResourceOptions {
        header_delay_ms: 1_200,
        ..Default::default()
    }));
    let target = work.join("connecting.bin");
    let h1 = Harness::open(paths.clone());
    let (task_id, _) = h1.start(&server.url("/connecting.bin"), &work, "connecting.bin");
    h1.wait_for_sync(&task_id, WAIT, |task| task.state == State::Connecting);
    h1.manager.pause(&task_id).unwrap();
    let paused = h1.task(&task_id).unwrap();
    assert_eq!(paused.state, State::Paused);
    assert_eq!(paused.received_bytes, 0);
    let partial =
        super::super::publish::partial_path_for(work.canonicalize().unwrap().as_path(), &task_id);
    assert!(!partial.exists(), "pause during connect creates no partial");
    h1.manager.prepare_exit().unwrap();
    drop(h1);

    let h2 = Harness::open(paths.clone());
    h2.manager.restore().unwrap();
    let restored = h2.task(&task_id).unwrap();
    assert_eq!(restored.state, State::Paused);
    assert_eq!(restored.restart_reason.as_deref(), Some("app-restarted"));
    assert_eq!(restored.received_bytes, 0);
    server.set_default(Reply::resource());
    h2.manager.resume(&task_id).unwrap();
    h2.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    let requests = server.requests();
    assert!(requests.last().unwrap().header("range").is_none());
}

#[test]
fn restore_reports_target_conflict_as_restart_required_and_keeps_intruder() {
    let (dir, paths) = profile();
    let work = dir.path().join("downloads");
    std::fs::create_dir_all(&work).unwrap();
    let body = body_of(10_000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply(Some("\"v1\"")));
    let target = work.join("conflict.bin");
    let h1 = Harness::open(paths.clone());
    let (task_id, _) = h1.start(&server.url("/conflict.bin"), &work, "conflict.bin");
    h1.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 2048
    });
    h1.manager.pause(&task_id).unwrap();
    h1.manager.prepare_exit().unwrap();
    drop(h1);
    std::fs::write(&target, b"intruder-file").unwrap();

    let h2 = Harness::open(paths.clone());
    h2.manager.restore().unwrap();
    let restored = h2.task(&task_id).unwrap();
    assert_eq!(restored.state, State::RestartRequired);
    assert_eq!(
        restored.restart_reason.as_deref(),
        Some("overwrite-required")
    );
    let error = restored.error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::OverwriteRequired);
    assert_eq!(error.detail_id.as_deref(), Some("overwrite-required"));
    assert_eq!(std::fs::read(&target).unwrap(), b"intruder-file");
    assert!(restored.can_retry && restored.can_cleanup);

    std::fs::remove_file(&target).unwrap();
    server.set_default(Reply::resource());
    h2.manager.retry(&task_id).unwrap();
    let done = h2.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert_eq!(
        done.actual_sha256.as_deref(),
        Some(sha256_hex(&body).as_str())
    );
    assert_eq!(server.request_count(), 2);
}

#[test]
fn restore_reports_route_change_against_the_current_route_without_network() {
    let (dir, paths) = profile();
    let work = dir.path().join("downloads");
    std::fs::create_dir_all(&work).unwrap();
    let body = body_of(12_000);
    let origin = TestServer::start(body.clone());
    origin.set_default(slow_reply(Some("\"v1\"")));
    let proxy = TestServer::start(body.clone());
    let target = work.join("route.bin");
    let h1 = Harness::open(paths.clone());
    let (task_id, _) = h1.start(&origin.url("/route.bin"), &work, "route.bin");
    h1.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 2048
    });
    h1.manager.pause(&task_id).unwrap();
    h1.manager.prepare_exit().unwrap();
    drop(h1);

    let h2 = Harness::open(paths.clone());
    let route = http_proxy_route(proxy.port());
    h2.set_route(route.clone());
    h2.manager.restore().unwrap();
    let restored = h2.task(&task_id).unwrap();
    assert_eq!(restored.state, State::Paused);
    assert!(
        restored.route_changed,
        "recorded route version differs from current route"
    );
    assert_eq!(restored.route, route.label);
    assert_eq!(
        origin.request_count(),
        1,
        "restore performs no network request"
    );
    assert_eq!(proxy.request_count(), 0);
    h2.manager.resume(&task_id).unwrap();
    let change = h2
        .manager
        .snapshot()
        .2
        .into_iter()
        .find(|x| x.kind == "route")
        .expect("resume needs current proxy consent");
    assert_eq!(proxy.request_count(), 0);
    assert_eq!(origin.request_count(), 1);
    h2.manager.answer(&change.decision_id, "use-route").unwrap();
    h2.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert_eq!(origin.request_count(), 1);
    assert_eq!(proxy.request_count(), 1);
    assert_eq!(proxy.requests()[0].target, origin.url("/route.bin"));
}

#[test]
fn offers_and_decisions_are_not_restored() {
    let (dir, paths) = profile();
    let work = dir.path().join("downloads");
    std::fs::create_dir_all(&work).unwrap();
    let h1 = Harness::open(paths.clone());
    let existing = work.join("existing.bin");
    std::fs::write(&existing, b"old").unwrap();
    let offer = h1.make_offer("https://example.org/pending.bin", "pending.bin");
    let decision_id = h1
        .choose(&offer.offer_id, &existing, false)
        .decision_id
        .unwrap();
    assert_eq!(h1.manager.snapshot().2.len(), 1);
    h1.manager.prepare_exit().unwrap();
    drop(h1);
    let h2 = Harness::open(paths.clone());
    h2.manager.restore().unwrap();
    let (tasks, offers, decisions) = h2.manager.snapshot();
    assert!(tasks.is_empty());
    assert!(offers.is_empty());
    assert!(decisions.is_empty());
    assert_eq!(h2.manager.owner_for_decision(&decision_id), None);
    assert_eq!(std::fs::read(&existing).unwrap(), b"old");
}

#[test]
fn corrupt_journal_is_quarantined_and_service_starts_empty() {
    let (dir, paths) = profile();
    let root = dir.path().join("browser/private/downloads");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("tasks.json"), b"not-a-valid-journal").unwrap();
    let h = Harness::open(paths.clone());
    h.manager.restore().unwrap();
    assert!(h.manager.snapshot().0.is_empty());
    let quarantined: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("tasks.json.corrupt-")
        })
        .collect();
    assert_eq!(quarantined.len(), 1);
    assert_eq!(
        std::fs::read(quarantined[0].path()).unwrap(),
        b"not-a-valid-journal"
    );
    // The active log is recreated as a clean empty journal.
    match Journal::new(&paths).load(&paths) {
        LoadOutcome::Loaded(entries) => assert!(entries.is_empty()),
        other => panic!("expected clean empty journal, got {}", describe(&other)),
    }

    // The service is usable again and writes a clean journal.
    let body = body_of(500);
    let server = TestServer::start(body.clone());
    let work = dir.path().join("downloads");
    std::fs::create_dir_all(&work).unwrap();
    let (task_id, target) = h.start(
        &server.url("/after-corrupt.bin"),
        &work,
        "after-corrupt.bin",
    );
    h.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    match Journal::new(&paths).load(&paths) {
        LoadOutcome::Loaded(entries) => assert_eq!(entries.len(), 1),
        other => panic!("unexpected {}", describe(&other)),
    }
}

#[test]
fn key_unavailable_blocks_restore_and_prevents_plaintext_persistence() {
    let (dir, paths) = profile();
    let work = dir.path().join("downloads");
    std::fs::create_dir_all(&work).unwrap();
    let body = body_of(700);
    let server = TestServer::start(body.clone());
    let h1 = Harness::open(paths.clone());
    let (task_id, target) = h1.start(&server.url("/keyed.bin"), &work, "keyed.bin");
    h1.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    let journal_path = paths.data.join("browser/private/downloads/tasks.json");
    let journal_bytes = std::fs::read(&journal_path).unwrap();
    drop(h1);

    // Simulate an unavailable local key (missing/corrupt key file).
    let key_path = paths.data.join("browser/private/key");
    assert!(key_path.exists());
    std::fs::remove_file(&key_path).unwrap();

    let h2 = Harness::open(paths.clone());
    let error = h2.manager.restore().unwrap_err();
    assert_eq!(error.code, ErrorCode::StorageFailed);
    assert_eq!(error.detail_id.as_deref(), Some("key-unavailable"));
    assert!(h2.manager.snapshot().0.is_empty());
    assert_eq!(
        std::fs::read(&journal_path).unwrap(),
        journal_bytes,
        "the encrypted journal is left untouched when the key is unavailable"
    );

    // New tasks are refused before any task state or network activity, and
    // the offer survives so the user can retry once the key is restored.
    let offer = h2.make_offer(&server.url("/blocked.bin"), "blocked.bin");
    let new_target = work.join("blocked.bin");
    let error = h2
        .manager
        .choose(&offer.offer_id, Some(new_target.to_str().unwrap()), false)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::StorageFailed);
    assert_eq!(error.detail_id.as_deref(), Some("key-unavailable"));
    assert!(h2.manager.snapshot().0.is_empty());
    assert_eq!(h2.manager.snapshot().1.len(), 1, "offer kept for retry");
    assert!(!new_target.exists());
    assert_eq!(
        server.request_count(),
        1,
        "no network request for a blocked task"
    );
    assert_eq!(std::fs::read(&journal_path).unwrap(), journal_bytes);
}

fn describe(outcome: &LoadOutcome) -> &'static str {
    match outcome {
        LoadOutcome::Missing => "missing",
        LoadOutcome::Loaded(_) => "loaded",
        LoadOutcome::KeyUnavailable(_) => "key-unavailable",
        LoadOutcome::Unsupported(_) => "unsupported",
        LoadOutcome::Corrupt(_) => "corrupt",
    }
}
