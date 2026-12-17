//! R08 engine-managed captures: authenticated/one-time/unknown/POST sources
//! are fulfilled by the native engine's single response, imported into the
//! user-chosen target, verified and published without any second request.

use super::super::publish;
use super::support::*;
use crate::browser::download::DownloadRequest;
use crate::browser::model::{DownloadState as State, DownloadTransport, ErrorCode};
use crate::runtime::paths::ProfilePaths;
use std::time::Duration;

fn multi_thread() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

fn profile() -> (tempfile::TempDir, ProfilePaths) {
    let dir = tempfile::tempdir().unwrap();
    let paths = ProfilePaths::isolated(dir.path());
    (dir, paths)
}

fn partial_for(dir: &std::path::Path, task_id: &str) -> std::path::PathBuf {
    publish::partial_path_for(dir.canonicalize().unwrap().as_path(), task_id)
}

#[test]
fn authenticated_get_is_captured_once_and_never_replayed() {
    multi_thread().block_on(async {
        let body = body_of(4096);
        let server = TestServer::start(b"login-page-must-not-be-used".to_vec());
        let dir = tempfile::tempdir().unwrap();
        let harness = Harness::new();
        let fake = harness.attach_fake_engine();
        let id = "auth-transfer-0001";
        let url = server.url("/auth/download");
        harness.write_engine_temp(id, &body);
        fake.finished(id, body.len() as u64, Some(body.len() as u64));
        let offer = harness
            .make_engine_offer(
                id,
                &url,
                "browser-qa-auth.bin",
                "GET",
                Some(&url),
                Some("application/octet-stream"),
                Some(body.len() as u64),
            )
            .unwrap()
            .expect("offer");
        assert_eq!(offer.kind, "native-response");
        let target = dir.path().join("browser-qa-auth.bin");
        let task_id = harness
            .choose(&offer.offer_id, &target, false)
            .task_id
            .expect("task");
        let task = harness.wait_state(&task_id, State::Completed, WAIT).await;
        assert_eq!(task.transport, DownloadTransport::EngineManaged);
        assert_eq!(std::fs::read(&target).unwrap(), body);
        assert_eq!(
            task.actual_sha256.as_deref(),
            Some(sha256_hex(&body).as_str())
        );
        assert_eq!(task.checksum_kind.as_deref(), Some("none"));
        assert_eq!(task.total_bytes, Some(body.len() as u64));
        assert_eq!(
            server.request_count(),
            0,
            "an engine-owned response is never re-issued by the managed client"
        );
        assert_eq!(fake.cancel_count(id), 1, "capture released after publish");
        assert!(!harness.engine_temp_exists(id));
        assert!(!partial_for(dir.path(), &task_id).exists());
    });
}

#[test]
fn one_time_unknown_and_post_sources_never_reissue_requests() {
    multi_thread().block_on(async {
        let server = TestServer::start(b"never-contacted".to_vec());
        let harness = Harness::new();
        let fake = harness.attach_fake_engine();
        let cases = [
            ("POST", "/export/download", "browser-qa-post.bin"),
            ("UNKNOWN", "/api/export", "browser-qa-unknown.bin"),
            (
                "GET",
                "/one-time/download?token=opaque-once",
                "browser-qa-onetime.bin",
            ),
        ];
        for (index, (method, path, name)) in cases.iter().enumerate() {
            let transfer_id = format!("capture-{index}-0001");
            let body = body_of(1500 + index * 100);
            let url = server.url(path);
            harness.write_engine_temp(&transfer_id, &body);
            fake.finished(&transfer_id, body.len() as u64, Some(body.len() as u64));
            let offer = harness
                .make_engine_offer(
                    &transfer_id,
                    &url,
                    name,
                    method,
                    Some(&url),
                    Some("application/octet-stream"),
                    Some(body.len() as u64),
                )
                .unwrap()
                .expect("offer");
            assert_eq!(offer.kind, "native-response");
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join(name);
            let task_id = harness
                .choose(&offer.offer_id, &target, false)
                .task_id
                .expect("task");
            let task = harness.wait_state(&task_id, State::Completed, WAIT).await;
            assert_eq!(task.transport, DownloadTransport::EngineManaged);
            assert_eq!(std::fs::read(&target).unwrap(), body, "{method} {path}");
            assert_eq!(
                task.actual_sha256.as_deref(),
                Some(sha256_hex(&body).as_str())
            );
            assert_eq!(fake.cancel_count(&transfer_id), 1);
            assert!(!harness.engine_temp_exists(&transfer_id));
        }
        assert_eq!(
            server.request_count(),
            0,
            "unknown/non-GET/one-time captures must never become a managed GET"
        );
        // Defense in depth: Core rejects re-classifying these methods as a
        // replayable managed GET.
        for method in ["POST", "UNKNOWN", ""] {
            let error = harness
                .manager
                .create_offer(
                    DownloadRequest {
                        tab_id: "tab-1".into(),
                        url: "https://example.org/export".into(),
                        method: method.into(),
                        suggested_name: "x.bin".into(),
                        size: None,
                        mime: None,
                        etag: None,
                        last_modified: None,
                        digest_sha256: None,
                        transport: DownloadTransport::ManagedGet,
                        final_url: None,
                        status: Some(200),
                        engine_transfer_id: None,
                        route_version: None,
                    },
                    "main",
                )
                .expect_err("must not replay non-GET/unknown");
            assert_eq!(error.code, ErrorCode::Unsupported, "method {method}");
            assert_eq!(error.detail_id.as_deref(), Some("non-replayable-download"));
        }
    });
}

#[test]
fn engine_offer_cancel_expiry_and_decision_cancel_discard_temp() {
    multi_thread().block_on(async {
        let harness = Harness::new();
        let fake = harness.attach_fake_engine();

        // 1. Cancel at path choice: no task, no artifact, capture aborted.
        let id = "cancel-choice-0001";
        let body = body_of(3000);
        harness.write_engine_temp(id, &body[..900]);
        fake.running(id, 900, Some(body.len() as u64));
        let offer = harness
            .make_engine_offer(
                id,
                "https://example.org/auth/download",
                "cancelled.bin",
                "GET",
                Some("https://example.org/auth/download"),
                Some("application/octet-stream"),
                Some(body.len() as u64),
            )
            .unwrap()
            .expect("offer");
        let outcome = harness
            .manager
            .choose_with_outcome(&offer.offer_id, None, false)
            .unwrap();
        assert!(outcome.cancelled);
        assert!(harness.tasks().is_empty());
        assert!(harness.manager.snapshot().1.is_empty());
        assert_eq!(fake.cancel_count(id), 1);
        assert!(!harness.engine_temp_exists(id));

        // 2. Offer expiry aborts the capture and removes the private temp.
        harness.manager.set_offer_ttl_ms(12);
        let id = "expired-capture-0001";
        harness.write_engine_temp(id, &body[..400]);
        fake.running(id, 400, Some(body.len() as u64));
        let offer = harness
            .make_engine_offer(
                id,
                "https://example.org/auth/download",
                "expired.bin",
                "GET",
                Some("https://example.org/auth/download"),
                Some("application/octet-stream"),
                Some(body.len() as u64),
            )
            .unwrap()
            .expect("offer");
        std::thread::sleep(Duration::from_millis(35));
        let (tasks, offers, _) = harness.manager.snapshot();
        assert!(
            tasks.is_empty() && offers.is_empty(),
            "expired offer pruned"
        );
        assert_eq!(fake.cancel_count(id), 1);
        assert!(!harness.engine_temp_exists(id));
        harness.manager.set_offer_ttl_ms(60_000);

        // 3. Overwrite decision cancelled: old target intact, capture aborted.
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("existing.bin");
        std::fs::write(&target, b"old-target").unwrap();
        let id = "decision-cancel-0001";
        harness.write_engine_temp(id, &body[..500]);
        fake.running(id, 500, Some(body.len() as u64));
        let offer = harness
            .make_engine_offer(
                id,
                "https://example.org/auth/download",
                "existing.bin",
                "GET",
                Some("https://example.org/auth/download"),
                Some("application/octet-stream"),
                Some(body.len() as u64),
            )
            .unwrap()
            .expect("offer");
        let outcome = harness.choose(&offer.offer_id, &target, false);
        let decision_id = outcome.decision_id.expect("overwrite decision");
        assert!(
            harness.tasks().is_empty(),
            "no task until overwrite confirmed"
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"old-target");
        assert!(
            harness.engine_temp_exists(id),
            "capture waits while deciding"
        );
        harness
            .manager
            .answer_with_outcome(&decision_id, "cancel")
            .unwrap();
        assert!(harness.manager.snapshot().1.is_empty());
        assert!(harness.manager.snapshot().2.is_empty());
        assert_eq!(fake.cancel_count(id), 1);
        assert!(!harness.engine_temp_exists(id));
        assert_eq!(std::fs::read(&target).unwrap(), b"old-target");
    });
}

#[test]
fn engine_offer_and_network_change_cancel_old_route_captures() {
    multi_thread().block_on(async {
        let harness = Harness::new();
        let fake = harness.attach_fake_engine();
        let id = "network-change-0001";
        harness.write_engine_temp(id, &body_of(800));
        fake.running(id, 800, Some(800));
        let engine_offer = harness
            .make_engine_offer(
                id,
                "https://example.org/auth/download",
                "auth.bin",
                "GET",
                Some("https://example.org/auth/download"),
                Some("application/octet-stream"),
                Some(800),
            )
            .unwrap()
            .expect("engine offer");
        let managed_offer = harness.make_offer("https://example.org/public.bin", "public.bin");
        harness.manager.on_network_changed().unwrap();
        let (tasks, offers, decisions) = harness.manager.snapshot();
        assert!(tasks.is_empty() && decisions.is_empty());
        assert!(
            offers
                .iter()
                .all(|offer| offer.offer_id == managed_offer.offer_id)
        );
        assert!(
            offers
                .iter()
                .all(|offer| offer.offer_id != engine_offer.offer_id),
            "engine offer bound to old route removed"
        );
        assert_eq!(fake.cancel_count(id), 1);
        assert!(!harness.engine_temp_exists(id));
    });
}

#[test]
fn cancel_during_engine_capture_removes_temp_and_never_retries() {
    multi_thread().block_on(async {
        let harness = Harness::new();
        let fake = harness.attach_fake_engine();
        let id = "cancel-running-0001";
        let body = body_of(4096);
        harness.write_engine_temp(id, &body[..512]);
        fake.running(id, 512, Some(body.len() as u64));
        let url = "https://example.org/auth/download";
        let offer = harness
            .make_engine_offer(
                id,
                url,
                "cancel.bin",
                "GET",
                Some(url),
                Some("application/octet-stream"),
                Some(body.len() as u64),
            )
            .unwrap()
            .expect("offer");
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("cancel.bin");
        let task_id = harness
            .choose(&offer.offer_id, &target, false)
            .task_id
            .expect("task");
        let running = harness.wait_for_sync(&task_id, WAIT, |task| {
            task.state == State::Downloading && task.received_bytes == 512
        });
        assert!(!running.can_pause, "engine captures cannot be paused");
        assert!(running.can_cancel);
        let error = harness.manager.pause(&task_id).expect_err("not pausable");
        assert_eq!(error.detail_id.as_deref(), Some("not-pausable"));
        harness.manager.cancel(&task_id).unwrap();
        let cancelled = harness.wait_state(&task_id, State::Cancelled, WAIT).await;
        assert!(
            !cancelled.can_retry,
            "cancelled engine capture never retries"
        );
        assert!(!cancelled.can_pause && !cancelled.can_resume);
        assert_eq!(fake.cancel_count(id), 1);
        assert!(!harness.engine_temp_exists(id));
        assert!(!target.exists());
        assert!(!partial_for(dir.path(), &task_id).exists());
        let error = harness.manager.retry(&task_id).expect_err("no retry");
        assert_eq!(error.detail_id.as_deref(), Some("not-retryable"));
    });
}

#[test]
fn engine_failure_maps_to_needs_source_without_retry_or_second_request() {
    multi_thread().block_on(async {
        for (failure, expected_code, expected_detail) in [
            ("auth-expired", ErrorCode::PolicyDenied, "auth-expired"),
            (
                "network",
                ErrorCode::SourceChanged,
                "engine-transfer-failed",
            ),
        ] {
            let harness = Harness::new();
            let fake = harness.attach_fake_engine();
            let id = if failure == "network" {
                "failed-network-0001"
            } else {
                "failed-auth-0001"
            };
            let body = body_of(2048);
            harness.write_engine_temp(id, &body[..256]);
            fake.running(id, 256, Some(body.len() as u64));
            let url = "https://example.org/auth/download";
            let offer = harness
                .make_engine_offer(
                    id,
                    url,
                    "failed.bin",
                    "GET",
                    Some(url),
                    Some("application/octet-stream"),
                    Some(body.len() as u64),
                )
                .unwrap()
                .expect("offer");
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("failed.bin");
            let task_id = harness
                .choose(&offer.offer_id, &target, false)
                .task_id
                .expect("task");
            harness.wait_for_sync(&task_id, WAIT, |task| {
                task.state == State::Downloading && task.received_bytes == 256
            });
            fake.failed(id, 256, failure);
            let task = harness.wait_state(&task_id, State::NeedsSource, WAIT).await;
            let error = task.error.as_ref().expect("error");
            assert_eq!(error.code, expected_code, "{failure}");
            assert_eq!(
                error.detail_id.as_deref(),
                Some(expected_detail),
                "{failure}"
            );
            assert!(!task.can_retry, "engine needsSource never auto re-requests");
            assert!(!target.exists());
            assert!(!harness.engine_temp_exists(id));
            let error = harness.manager.retry(&task_id).expect_err("no retry");
            assert_eq!(error.detail_id.as_deref(), Some("needs-source"));
        }
    });
}

#[test]
fn engine_digest_mismatch_needs_source_and_keeps_old_target_and_partial() {
    multi_thread().block_on(async {
        let body = body_of(3000);
        let other_digest = sha256_hex(b"a-different-resource");
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("digest.bin");
        std::fs::write(&target, b"old-target").unwrap();
        let harness = Harness::new();
        let fake = harness.attach_fake_engine();
        let id = "digest-mismatch-0001";
        let url = "https://example.org/auth/download";
        harness.write_engine_temp(id, &body);
        fake.finished(id, body.len() as u64, Some(body.len() as u64));
        let offer = harness
            .manager
            .create_offer(
                DownloadRequest {
                    tab_id: "tab-1".into(),
                    url: url.into(),
                    method: "GET".into(),
                    suggested_name: "digest.bin".into(),
                    size: Some(body.len() as u64),
                    mime: Some("application/octet-stream".into()),
                    etag: None,
                    last_modified: None,
                    digest_sha256: Some(other_digest.clone()),
                    transport: DownloadTransport::EngineManaged,
                    final_url: Some(url.into()),
                    status: Some(200),
                    engine_transfer_id: Some(id.into()),
                    route_version: None,
                },
                "main",
            )
            .unwrap()
            .expect("offer");
        let task_id = harness
            .choose(&offer.offer_id, &target, true)
            .task_id
            .expect("task");
        let task = harness.wait_state(&task_id, State::NeedsSource, WAIT).await;
        let error = task.error.as_ref().expect("error");
        assert_eq!(error.code, ErrorCode::IntegrityFailed);
        assert_eq!(error.detail_id.as_deref(), Some("checksum-mismatch"));
        assert_eq!(
            task.actual_sha256.as_deref(),
            Some(sha256_hex(&body).as_str())
        );
        assert_eq!(task.expected_sha256.as_deref(), Some(other_digest.as_str()));
        assert_eq!(std::fs::read(&target).unwrap(), b"old-target");
        let partial = partial_for(dir.path(), &task_id);
        assert_eq!(std::fs::read(&partial).unwrap(), body, "safe partial kept");
        assert!(task.can_cleanup);
        assert!(!task.can_retry);
        assert!(!harness.engine_temp_exists(id));
        let error = harness.manager.retry(&task_id).expect_err("no retry");
        assert_eq!(error.detail_id.as_deref(), Some("needs-source"));
    });
}

#[test]
fn engine_size_mismatch_needs_source_without_publishing() {
    multi_thread().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("short.bin");
        let harness = Harness::new();
        let fake = harness.attach_fake_engine();
        let id = "short-capture-0001";
        let url = "https://example.org/auth/download";
        harness.write_engine_temp(id, &body_of(900));
        fake.finished(id, 900, Some(900));
        let offer = harness
            .make_engine_offer(
                id,
                url,
                "short.bin",
                "GET",
                Some(url),
                Some("application/octet-stream"),
                Some(1000),
            )
            .unwrap()
            .expect("offer");
        let task_id = harness
            .choose(&offer.offer_id, &target, false)
            .task_id
            .expect("task");
        let task = harness.wait_state(&task_id, State::NeedsSource, WAIT).await;
        let error = task.error.as_ref().expect("error");
        assert_eq!(error.code, ErrorCode::SourceChanged);
        assert_eq!(
            error.detail_id.as_deref(),
            Some("engine-transfer-interrupted")
        );
        assert!(!target.exists());
        assert!(!harness.engine_temp_exists(id));
        assert!(!task.can_retry);
    });
}

#[test]
fn engine_completes_after_overwrite_confirmation_and_keeps_unknown_length_progress() {
    multi_thread().block_on(async {
        // Known target conflict: overwrite answer publishes the captured bytes.
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("report.bin");
        std::fs::write(&target, b"old-report").unwrap();
        let body = body_of(2500);
        let harness = Harness::new();
        let fake = harness.attach_fake_engine();
        let id = "overwrite-engine-0001";
        let url = "https://example.org/auth/download?token=once";
        harness.write_engine_temp(id, &body);
        fake.finished(id, body.len() as u64, Some(body.len() as u64));
        let offer = harness
            .make_engine_offer(
                id,
                url,
                "report.bin",
                "POST",
                Some("https://example.org/auth/download?token=once"),
                Some("application/octet-stream"),
                Some(body.len() as u64),
            )
            .unwrap()
            .expect("offer");
        let outcome = harness.choose(&offer.offer_id, &target, false);
        let decision_id = outcome.decision_id.expect("overwrite decision");
        assert_eq!(std::fs::read(&target).unwrap(), b"old-report");
        let answer = harness
            .manager
            .answer_with_outcome(&decision_id, "overwrite")
            .unwrap();
        let task_id = answer.task_id.expect("task after overwrite answer");
        let task = harness.wait_state(&task_id, State::Completed, WAIT).await;
        assert_eq!(task.transport, DownloadTransport::EngineManaged);
        assert_eq!(std::fs::read(&target).unwrap(), body);
        assert_eq!(fake.cancel_count(id), 1);
        assert!(!harness.engine_temp_exists(id));
    });
}

#[test]
fn engine_unknown_length_reports_indeterminate_progress_then_completes() {
    multi_thread().block_on(async {
        let body = body_of(3000);
        let harness = Harness::new();
        let fake = harness.attach_fake_engine();
        let id = "unknown-length-0001";
        let url = "https://example.org/auth/download";
        harness.write_engine_temp(id, &body[..1200]);
        fake.running(id, 1200, None);
        let offer = harness
            .make_engine_offer(
                id,
                url,
                "nolength.bin",
                "GET",
                Some(url),
                Some("application/octet-stream"),
                None,
            )
            .unwrap()
            .expect("offer");
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("nolength.bin");
        let task_id = harness
            .choose(&offer.offer_id, &target, false)
            .task_id
            .expect("task");
        let running = harness.wait_for_sync(&task_id, WAIT, |task| {
            task.state == State::Downloading && task.received_bytes == 1200
        });
        assert_eq!(running.total_bytes, None);
        assert_eq!(running.percent, None);
        assert!(!running.can_pause && running.can_cancel);
        harness.write_engine_temp(id, &body);
        fake.finished(id, body.len() as u64, None);
        let done = harness.wait_state(&task_id, State::Completed, WAIT).await;
        assert_eq!(done.total_bytes, Some(body.len() as u64));
        assert_eq!(done.received_bytes, body.len() as u64);
        assert_eq!(std::fs::read(&target).unwrap(), body);
        assert_eq!(fake.cancel_count(id), 1);
    });
}

#[test]
fn exit_during_running_engine_capture_restores_needs_source_without_request() {
    multi_thread().block_on(async {
        let (dir, paths) = profile();
        let work = dir.path().join("downloads");
        std::fs::create_dir_all(&work).unwrap();
        let target = work.join("interrupted.bin");
        let h1 = Harness::open(paths.clone());
        let fake = h1.attach_fake_engine();
        let id = "interrupted-capture-0001";
        h1.write_engine_temp(id, &body_of(128));
        fake.running(id, 128, Some(1024));
        let url = "https://example.org/auth/download";
        let offer = h1
            .make_engine_offer(
                id,
                url,
                "interrupted.bin",
                "GET",
                Some(url),
                Some("application/octet-stream"),
                Some(1024),
            )
            .unwrap()
            .expect("offer");
        let task_id = h1
            .choose(&offer.offer_id, &target, false)
            .task_id
            .expect("task");
        h1.wait_for_sync(&task_id, WAIT, |task| {
            task.state == State::Downloading && task.received_bytes == 128
        });
        h1.manager.prepare_exit().unwrap();
        let paused = h1.task(&task_id).expect("paused task");
        assert_eq!(paused.state, State::Paused);
        assert_eq!(
            fake.cancel_count(id),
            1,
            "exit aborts the live engine capture"
        );
        assert!(!h1.engine_temp_exists(id));
        drop(h1);

        let h2 = Harness::open(paths.clone());
        h2.manager.restore().unwrap();
        assert!(h2.events().is_empty());
        let restored = h2.task(&task_id).expect("restored task");
        assert_eq!(restored.state, State::NeedsSource);
        assert_eq!(
            restored.error.as_ref().unwrap().detail_id.as_deref(),
            Some("engine-transfer-interrupted")
        );
        assert!(!restored.can_retry);
        let error = h2.manager.retry(&task_id).expect_err("must not re-request");
        assert_eq!(error.detail_id.as_deref(), Some("needs-source"));
        assert!(!target.exists());
    });
}

#[test]
fn paused_engine_capture_with_complete_temp_survives_restart_and_resumes_without_network() {
    multi_thread().block_on(async {
        let (dir, paths) = profile();
        let work = dir.path().join("downloads");
        std::fs::create_dir_all(&work).unwrap();
        let target = work.join("resume-engine.bin");
        let body = body_of(3600);
        let server = TestServer::start(b"never-contacted".to_vec());
        let h1 = Harness::open(paths.clone());
        let fake = h1.attach_fake_engine();
        let id = "restart-engine-0001";
        let url = server.url("/auth/download");
        h1.write_engine_temp(id, &body[..128]);
        fake.running(id, 128, Some(body.len() as u64));
        let offer = h1
            .make_engine_offer(
                id,
                &url,
                "resume-engine.bin",
                "GET",
                Some(&url),
                Some("application/octet-stream"),
                Some(body.len() as u64),
            )
            .unwrap()
            .expect("offer");
        let task_id = h1
            .choose(&offer.offer_id, &target, false)
            .task_id
            .expect("task");
        h1.wait_for_sync(&task_id, WAIT, |task| {
            task.state == State::Downloading && task.received_bytes == 128
        });
        // Exit while the engine was live: the capture is aborted and the task
        // pauses. Model the engine having finished writing before the process
        // died (complete private temp, recorded offer length).
        h1.manager.prepare_exit().unwrap();
        let paused = h1.task(&task_id).expect("paused");
        assert_eq!(paused.state, State::Paused);
        h1.write_engine_temp(id, &body);
        fake.finished(id, body.len() as u64, Some(body.len() as u64));
        drop(h1);

        let h2 = Harness::open(paths.clone());
        h2.manager.restore().unwrap();
        let restored = h2.task(&task_id).expect("restored task");
        assert_eq!(restored.state, State::Paused);
        assert_eq!(restored.total_bytes, Some(body.len() as u64));
        assert!(restored.can_resume);
        assert!(
            h2.events().is_empty(),
            "restore never emits or auto-resumes"
        );
        assert_eq!(server.request_count(), 0);
        std::thread::sleep(Duration::from_millis(120));
        assert_eq!(h2.task(&task_id).unwrap().state, State::Paused);

        // Explicit resume imports the complete private temp locally; no
        // managed client request is issued.
        h2.manager.resume(&task_id).unwrap();
        let done = h2.wait_state(&task_id, State::Completed, WAIT).await;
        assert_eq!(done.transport, DownloadTransport::EngineManaged);
        assert_eq!(std::fs::read(&target).unwrap(), body);
        assert_eq!(
            done.actual_sha256.as_deref(),
            Some(sha256_hex(&body).as_str())
        );
        assert_eq!(server.request_count(), 0, "no second source request");
        assert!(!h2.engine_temp_exists(id));
    });
}

#[test]
fn transfer_owner_keeps_the_same_engine_task_and_routes_deltas() {
    multi_thread().block_on(async {
        let harness = Harness::new();
        let fake = harness.attach_fake_engine();
        let id = "transfer-owner-0001";
        let body = body_of(2000);
        let url = "https://example.org/auth/download";
        harness.write_engine_temp(id, &body[..200]);
        fake.running(id, 200, Some(body.len() as u64));
        let offer = harness
            .make_engine_offer(
                id,
                url,
                "moved.bin",
                "GET",
                Some(url),
                Some("application/octet-stream"),
                Some(body.len() as u64),
            )
            .unwrap()
            .expect("offer");
        // Window transfer before choose re-homes the offer.
        assert_eq!(harness.manager.transfer_owner("main", "browser-2"), 1);
        assert_eq!(
            harness.manager.owner_for_offer(&offer.offer_id).as_deref(),
            Some("browser-2")
        );
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("moved.bin");
        let task_id = harness
            .choose(&offer.offer_id, &target, false)
            .task_id
            .expect("task");
        harness.wait_for_sync(&task_id, WAIT, |task| {
            task.state == State::Downloading && task.received_bytes == 200
        });
        // Transfer the live task to another window: same task id continues.
        assert_eq!(harness.manager.transfer_owner("browser-2", "browser-3"), 1);
        assert_eq!(
            harness.manager.owner_for_task(&task_id).as_deref(),
            Some("browser-3")
        );
        harness.clear_events();
        harness.write_engine_temp(id, &body);
        fake.finished(id, body.len() as u64, Some(body.len() as u64));
        let done = harness.wait_state(&task_id, State::Completed, WAIT).await;
        assert_eq!(done.id, task_id);
        assert_eq!(std::fs::read(&target).unwrap(), body);
        assert_eq!(fake.cancel_count(id), 1);
        let events = harness.events();
        assert!(!events.is_empty());
        assert!(
            events.iter().all(|(_, owner)| owner == "browser-3"),
            "deltas after transfer go to the new owner"
        );
    });
}
