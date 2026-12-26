//! End-to-end offer → choose → transfer → publish flows over a local origin.

use super::super::publish;
use super::support::*;
use crate::browser::model::{DownloadOffer, DownloadState as State, ErrorCode};
use base64::Engine;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::time::Duration;

fn multi_thread() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

#[test]
fn fresh_200_completes_and_records_actual_sha_without_server_digest() {
    multi_thread().block_on(async {
        let body = body_of(5000);
        let server = TestServer::start(body.clone());
        let dir = tempfile::tempdir().unwrap();
        let harness = Harness::new();
        let (task_id, target) = harness.start(&server.url("/file.bin"), dir.path(), "file.bin");
        let task = harness.wait_state(&task_id, State::Completed, WAIT).await;
        assert_eq!(std::fs::read(&target).unwrap(), body);
        assert_eq!(
            task.actual_sha256.as_deref(),
            Some(sha256_hex(&body).as_str())
        );
        assert_eq!(task.expected_sha256, None);
        assert_eq!(task.checksum_kind.as_deref(), Some("none"));
        assert_eq!(task.received_bytes, 5000);
        assert_eq!(task.total_bytes, Some(5000));
        assert_eq!(task.percent, Some(100.0));
        assert_eq!(task.verifier.kind, "etag");
        assert_eq!(task.verifier.value.as_deref(), Some("\"v1\""));
        assert!(task.completed_at.is_some());
        assert!(
            !task.can_pause
                && !task.can_resume
                && !task.can_cancel
                && !task.can_retry
                && !task.can_cleanup
        );
        assert!(task.error.is_none());
        assert_eq!(task.route, "direct");
        let partial = publish::partial_path_for(target.parent().unwrap(), &task_id);
        assert!(!partial.exists(), "published partial must be gone");
        // Every delta went to the owner window that created the offer.
        assert!(harness.events().iter().all(|(_, owner)| owner == "main"));
        assert_eq!(server.request_count(), 1);
        assert!(server.requests()[0].header("range").is_none());
        assert_eq!(server.requests()[0].header("if-range"), None);
        let _ = harness;
    });
}

#[test]
fn fresh_200_with_content_digest_verifies_and_labels_sha256() {
    multi_thread().block_on(async {
        let body = body_of(3000);
        let digest = sha256_hex(&body);
        let server = TestServer::start(body.clone());
        server.script(vec![Reply::resource_with(ResourceOptions {
            content_digest: Some(content_digest_header(&body)),
            ..Default::default()
        })]);
        let dir = tempfile::tempdir().unwrap();
        let harness = Harness::new();
        let (task_id, target) = harness.start(&server.url("/file.bin"), dir.path(), "file.bin");
        let task = harness.wait_state(&task_id, State::Completed, WAIT).await;
        assert_eq!(std::fs::read(&target).unwrap(), body);
        assert_eq!(task.expected_sha256.as_deref(), Some(digest.as_str()));
        assert_eq!(task.actual_sha256.as_deref(), Some(digest.as_str()));
        assert_eq!(task.checksum_kind.as_deref(), Some("sha-256"));
        assert!(task.error.is_none());
    });
}

#[test]
fn fresh_200_with_legacy_digest_header_is_verified() {
    multi_thread().block_on(async {
        let body = body_of(1200);
        let digest = sha256_hex(&body);
        let legacy = format!(
            "sha-256={}",
            base64::engine::general_purpose::STANDARD.encode(Sha256::digest(&body))
        );
        let server = TestServer::start(body.clone());
        server.script(vec![Reply::resource_with(ResourceOptions {
            digest: Some(legacy),
            ..Default::default()
        })]);
        let dir = tempfile::tempdir().unwrap();
        let harness = Harness::new();
        let (task_id, target) = harness.start(&server.url("/file.bin"), dir.path(), "file.bin");
        let task = harness.wait_state(&task_id, State::Completed, WAIT).await;
        assert_eq!(task.expected_sha256.as_deref(), Some(digest.as_str()));
        assert_eq!(task.actual_sha256.as_deref(), Some(digest.as_str()));
        assert_eq!(std::fs::read(&target).unwrap(), body);
    });
}

#[test]
fn checksum_mismatch_fails_integrity_and_preserves_existing_target() {
    multi_thread().block_on(async {
        let body = body_of(2048);
        let server = TestServer::start(body.clone());
        server.script(vec![Reply::resource_with(ResourceOptions {
            content_digest: Some(content_digest_header(b"different-body")),
            ..Default::default()
        })]);
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("report.bin");
        std::fs::write(&target, b"old-planned-content").unwrap();
        let harness = Harness::new();
        let offer = harness.make_offer(&server.url("/report.bin"), "report.bin");
        let outcome = harness.choose(&offer.offer_id, &target, true);
        let task_id = outcome.task_id.unwrap();
        let task = harness.wait_terminal(&task_id, WAIT).await;
        assert_eq!(task.state, State::Failed);
        let error = task.error.as_ref().expect("error");
        assert_eq!(error.code, ErrorCode::IntegrityFailed);
        assert_eq!(error.detail_id.as_deref(), Some("checksum-mismatch"));
        assert!(task.can_retry);
        assert!(task.can_cleanup);
        assert_eq!(
            task.actual_sha256.as_deref(),
            Some(sha256_hex(&body).as_str())
        );
        assert_eq!(
            task.expected_sha256.as_deref(),
            Some(sha256_hex(b"different-body").as_str())
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"old-planned-content");
        let partial =
            publish::partial_path_for(dir.path().canonicalize().unwrap().as_path(), &task_id);
        assert!(
            partial.exists(),
            "failed verification keeps the partial for retry/cleanup"
        );
        assert_eq!(std::fs::read(&partial).unwrap(), body);
    });
}

#[test]
fn http_404_fails_without_creating_a_target_and_is_not_retryable() {
    multi_thread().block_on(async {
        let body = body_of(500);
        let server = TestServer::start(body.clone());
        server.script(vec![Reply::fixed(404).body("missing")]);
        let dir = tempfile::tempdir().unwrap();
        let harness = Harness::new();
        let (task_id, target) = harness.start(&server.url("/gone.bin"), dir.path(), "gone.bin");
        let task = harness.wait_terminal(&task_id, WAIT).await;
        assert_eq!(task.state, State::Failed);
        let error = task.error.as_ref().unwrap();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(error.detail_id.as_deref(), Some("http-404"));
        assert!(!error.retryable);
        assert!(!task.can_retry);
        assert!(!target.exists());
        assert!(!publish::partial_path_for(dir.path(), &task_id).exists());
    });
}

#[test]
fn http_401_marks_needs_source_with_auth_expired() {
    multi_thread().block_on(async {
        let server = TestServer::start(body_of(100));
        server.script(vec![Reply::fixed(401).body("login")]);
        let dir = tempfile::tempdir().unwrap();
        let harness = Harness::new();
        let (task_id, target) =
            harness.start(&server.url("/private.bin"), dir.path(), "private.bin");
        let task = harness.wait_state(&task_id, State::NeedsSource, WAIT).await;
        let error = task.error.as_ref().unwrap();
        assert_eq!(error.code, ErrorCode::PolicyDenied);
        assert_eq!(error.detail_id.as_deref(), Some("auth-expired"));
        assert!(
            task.can_retry,
            "needsSource exposes explicit retry after re-authorization"
        );
        assert!(!target.exists());
        assert_eq!(server.request_count(), 1);
    });
}

#[test]
fn http_500_fails_retryably_and_retry_completes() {
    multi_thread().block_on(async {
        let body = body_of(1500);
        let server = TestServer::start(body.clone());
        server.script(vec![Reply::fixed(500).body("oops")]);
        let dir = tempfile::tempdir().unwrap();
        let harness = Harness::new();
        let (task_id, target) = harness.start(&server.url("/retry.bin"), dir.path(), "retry.bin");
        let failed = harness.wait_state(&task_id, State::Failed, WAIT).await;
        let error = failed.error.as_ref().unwrap();
        assert_eq!(error.code, ErrorCode::Unavailable);
        assert_eq!(error.detail_id.as_deref(), Some("http-500"));
        assert!(failed.can_retry);
        assert!(!target.exists());
        harness.clear_events();
        harness.manager.retry(&task_id).unwrap();
        let task = harness.wait_state(&task_id, State::Completed, WAIT).await;
        assert_eq!(std::fs::read(&target).unwrap(), body);
        assert_eq!(
            task.actual_sha256.as_deref(),
            Some(sha256_hex(&body).as_str())
        );
        assert_eq!(server.request_count(), 2);
    });
}

#[test]
fn non_get_and_malformed_requests_never_create_an_offer() {
    let harness = Harness::new();
    let cases = [
        (
            "POST",
            "https://example.org/x",
            ErrorCode::Unsupported,
            "non-replayable-download",
        ),
        (
            "HEAD",
            "https://example.org/x",
            ErrorCode::Unsupported,
            "non-replayable-download",
        ),
        (
            "GET",
            "file:///etc/passwd",
            ErrorCode::InvalidUrl,
            "unsupported-scheme",
        ),
        (
            "GET",
            "http://tauri.localhost/private",
            ErrorCode::PolicyDenied,
            "reserved-address",
        ),
        (
            "GET",
            "http://169.254.169.254/latest/meta-data",
            ErrorCode::PolicyDenied,
            "reserved-address",
        ),
        (
            "GET",
            "http://user:pass@example.org/x",
            ErrorCode::InvalidUrl,
            "credentials",
        ),
    ];
    for (method, url, code, detail) in cases {
        let error = harness
            .manager
            .create_offer(
                crate::browser::download::DownloadRequest {
                    tab_id: "tab-1".into(),
                    url: url.into(),
                    method: method.into(),
                    suggested_name: "x.bin".into(),
                    size: None,
                    mime: None,
                    etag: None,
                    last_modified: None,
                    digest_sha256: None,
                    transport: crate::browser::model::DownloadTransport::ManagedGet,
                    final_url: Some(url.into()),
                    status: Some(200),
                    engine_transfer_id: None,
                    route_version: None,
                },
                "main",
            )
            .expect_err("must reject");
        assert_eq!(error.code, code, "url {url} method {method}");
        assert_eq!(
            error.detail_id.as_deref(),
            Some(detail),
            "url {url} method {method}"
        );
    }
    let (offers, tasks, decisions) = {
        let (tasks, offers, decisions) = harness.manager.snapshot();
        (offers, tasks, decisions)
    };
    assert!(offers.is_empty());
    assert!(tasks.is_empty());
    assert!(decisions.is_empty());
    assert!(harness.events().is_empty());
}

#[test]
fn choose_cancel_removes_the_offer_and_writes_nothing() {
    let harness = Harness::new();
    let dir = tempfile::tempdir().unwrap();
    let offer = harness.make_offer("https://example.org/file.bin?sig=secret", "file.bin");
    assert_eq!(offer.suggested_name, "file.bin");
    assert_eq!(offer.kind, "managed-get");
    let before = harness.events().len();
    let outcome = harness
        .manager
        .choose_with_outcome(&offer.offer_id, None, false)
        .unwrap();
    assert!(outcome.cancelled);
    assert!(outcome.task_id.is_none());
    let (tasks, offers, decisions) = harness.manager.snapshot();
    assert!(tasks.is_empty());
    assert!(offers.is_empty());
    assert!(decisions.is_empty());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    let events = harness.events();
    assert!(events.len() > before);
    assert!(harness.removed_offer_ids().contains(&offer.offer_id));
    // An empty string is also a cancellation, and a consumed offer cannot be reused.
    let offer2 = harness.make_offer("https://example.org/file.bin?sig=secret", "file.bin");
    let outcome = harness
        .manager
        .choose_with_outcome(&offer2.offer_id, Some("   "), false)
        .unwrap();
    assert!(outcome.cancelled);
    let error = harness
        .manager
        .choose(
            &offer2.offer_id,
            Some(dir.path().join("x.bin").to_str().unwrap()),
            false,
        )
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::StaleOwner);
    assert_eq!(error.detail_id.as_deref(), Some("offer-used"));
}

#[test]
fn expired_offer_is_rejected_as_stale_and_removed() {
    multi_thread().block_on(async {
        let harness = Harness::new();
        harness.manager.set_offer_ttl_ms(5);
        let offer = harness.make_offer("https://example.org/file.bin", "file.bin");
        assert!(offer.expires_at > offer.created_at);
        tokio::time::sleep(Duration::from_millis(25)).await;
        let dir = tempfile::tempdir().unwrap();
        let error = harness
            .manager
            .choose(
                &offer.offer_id,
                Some(dir.path().join("x.bin").to_str().unwrap()),
                false,
            )
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::StaleOwner);
        assert_eq!(error.detail_id.as_deref(), Some("offer-expired"));
        assert!(harness.removed_offer_ids().contains(&offer.offer_id));
        let (tasks, offers, _) = harness.manager.snapshot();
        assert!(tasks.is_empty());
        assert!(offers.is_empty());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    });
}

#[test]
fn overwrite_decision_cancel_and_overwrite_flows() {
    multi_thread().block_on(async {
        let body = body_of(2500);
        let server = TestServer::start(body.clone());
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("existing.bin");
        std::fs::write(&target, b"old-content").unwrap();
        let harness = Harness::new();

        // 1. Existing target without overwrite → decision, no task, no write.
        let offer = harness.make_offer(&server.url("/existing.bin"), "existing.bin");
        let outcome = harness.choose(&offer.offer_id, &target, false);
        let decision_id = outcome.decision_id.expect("decision created");
        assert!(outcome.task_id.is_none());
        let (tasks, offers, decisions) = harness.manager.snapshot();
        assert!(tasks.is_empty());
        assert_eq!(offers.len(), 1);
        assert_eq!(decisions.len(), 1);
        let decision = &decisions[0];
        assert_eq!(decision.decision_id, decision_id);
        assert_eq!(decision.kind, "overwrite");
        assert_eq!(decision.offer_id.as_deref(), Some(offer.offer_id.as_str()));
        assert_eq!(decision.file_name.as_deref(), Some("existing.bin"));
        assert_eq!(decision.message_code.as_deref(), Some("target-exists"));
        assert_eq!(std::fs::read(&target).unwrap(), b"old-content");
        assert_eq!(server.request_count(), 0);
        // Asking again returns the same pending decision without duplicating it.
        let again = harness.choose(&offer.offer_id, &target, false);
        assert_eq!(again.decision_id.as_deref(), Some(decision_id.as_str()));
        assert_eq!(harness.manager.snapshot().2.len(), 1);

        // 2. Invalid choice is rejected and keeps the decision.
        let error = harness.manager.answer(&decision_id, "bogus").unwrap_err();
        assert_eq!(error.code, ErrorCode::Unsupported);
        assert_eq!(error.detail_id.as_deref(), Some("invalid-choice"));
        assert_eq!(harness.manager.snapshot().2.len(), 1);

        // 3. Cancel removes both offer and decision, target untouched.
        let outcome = harness
            .manager
            .answer_with_outcome(&decision_id, "cancel")
            .unwrap();
        assert!(outcome.cancelled);
        let (tasks, offers, decisions) = harness.manager.snapshot();
        assert!(tasks.is_empty() && offers.is_empty() && decisions.is_empty());
        assert_eq!(std::fs::read(&target).unwrap(), b"old-content");
        assert_eq!(server.request_count(), 0);
        assert!(harness.removed_offer_ids().contains(&offer.offer_id));

        // 4. Overwrite confirmation creates the task, replaces atomically.
        let offer = harness.make_offer(&server.url("/existing.bin"), "existing.bin");
        let decision_id = harness
            .choose(&offer.offer_id, &target, false)
            .decision_id
            .unwrap();
        let outcome = harness
            .manager
            .answer_with_outcome(&decision_id, "overwrite")
            .unwrap();
        let task_id = outcome
            .task_id
            .expect("task created after overwrite answer");
        let task = harness.wait_state(&task_id, State::Completed, WAIT).await;
        assert!(task.error.is_none());
        assert_eq!(std::fs::read(&target).unwrap(), body);
        let (tasks, offers, decisions) = harness.manager.snapshot();
        assert_eq!(tasks.len(), 1);
        assert!(offers.is_empty() && decisions.is_empty());
        assert_eq!(server.request_count(), 1);
        // A compatibility flag on an untrusted picker result cannot authorize replacement.
        let offer = harness.make_offer(&server.url("/existing.bin"), "existing.bin");
        let outcome = harness
            .manager
            .choose_with_outcome(&offer.offer_id, target.to_str(), true)
            .unwrap();
        assert!(outcome.task_id.is_none());
        let id = outcome.decision_id.expect("requires an issued decision");
        assert_eq!(server.request_count(), 1);
        let task2 = harness
            .manager
            .answer_with_outcome(&id, "overwrite")
            .unwrap()
            .task_id
            .unwrap();
        harness.wait_state(&task2, State::Completed, WAIT).await;
        assert_eq!(std::fs::read(&target).unwrap(), body);
        assert_eq!(harness.manager.snapshot().2.len(), 0);
    });
}

#[test]
fn duplicate_url_and_target_reuses_the_active_task_and_removes_the_new_offer() {
    multi_thread().block_on(async {
        let body = body_of(16_000);
        let server = TestServer::start(body.clone());
        server.set_default(Reply::resource_with(ResourceOptions {
            chunk_size: 1024,
            chunk_delay_ms: 40,
            ..Default::default()
        }));
        let dir = tempfile::tempdir().unwrap();
        let harness = Harness::new();
        let url = server.url("/dup.bin");
        let (task_id, target) = harness.start(&url, dir.path(), "dup.bin");
        harness
            .wait_for(&task_id, WAIT, |task| {
                task.state == State::Downloading && task.received_bytes > 0
            })
            .await;
        let second = harness.make_offer(&url, "dup.bin");
        let outcome = harness.choose(&second.offer_id, &target, false);
        assert_eq!(outcome.reused_task_id.as_deref(), Some(task_id.as_str()));
        assert!(outcome.task_id.is_none());
        assert!(harness.removed_offer_ids().contains(&second.offer_id));
        assert_eq!(harness.manager.snapshot().0.len(), 1);
        assert!(harness.manager.snapshot().1.is_empty());
        let task = harness.wait_state(&task_id, State::Completed, WAIT).await;
        assert_eq!(std::fs::read(&target).unwrap(), body);
        assert_eq!(server.request_count(), 1, "no second transfer started");
        let _ = task;
        // Once completed, a new offer for the existing target asks for overwrite.
        let third = harness.make_offer(&url, "dup.bin");
        let outcome = harness.choose(&third.offer_id, &target, false);
        assert!(outcome.decision_id.is_some());
        assert!(outcome.reused_task_id.is_none());
    });
}

#[test]
fn cancel_stops_the_stream_leaves_no_target_and_removes_the_partial() {
    multi_thread().block_on(async {
        let body = body_of(200_000);
        let server = TestServer::start(body.clone());
        server.set_default(Reply::resource_with(ResourceOptions {
            chunk_size: 8192,
            chunk_delay_ms: 15,
            ..Default::default()
        }));
        let dir = tempfile::tempdir().unwrap();
        let harness = Harness::new();
        let (task_id, target) = harness.start(&server.url("/big.bin"), dir.path(), "big.bin");
        harness
            .wait_for(&task_id, WAIT, |task| {
                task.state == State::Downloading && task.received_bytes >= 8192
            })
            .await;
        let partial =
            publish::partial_path_for(dir.path().canonicalize().unwrap().as_path(), &task_id);
        assert!(partial.exists());
        harness.manager.cancel(&task_id).unwrap();
        let task = harness
            .task(&task_id)
            .expect("task kept as cancelled record");
        assert_eq!(task.state, State::Cancelled);
        assert!(task.can_retry);
        assert!(!task.can_cleanup, "partial removed cleanly");
        assert!(!task.can_resume);
        assert!(task.error.is_none());
        assert!(!target.exists());
        assert!(!partial.exists(), "cancel removes the partial");
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!partial.exists());
        assert!(!target.exists());
        assert_eq!(harness.task(&task_id).unwrap().state, State::Cancelled);
    });
}

#[test]
fn pause_then_resume_in_session_uses_range_if_range_and_verifies() {
    multi_thread().block_on(async {
        let body = body_of(60_000);
        let server = TestServer::start(body.clone());
        server.set_default(Reply::resource_with(ResourceOptions {
            chunk_size: 2048,
            chunk_delay_ms: 40,
            ..Default::default()
        }));
        let dir = tempfile::tempdir().unwrap();
        let harness = Harness::new();
        let (task_id, target) = harness.start(&server.url("/resume.bin"), dir.path(), "resume.bin");
        harness
            .wait_for(&task_id, WAIT, |task| {
                task.state == State::Downloading && task.received_bytes >= 2048
            })
            .await;
        harness.manager.pause(&task_id).unwrap();
        let paused = harness.task(&task_id).expect("paused task");
        assert_eq!(paused.state, State::Paused);
        assert!(paused.can_resume && paused.can_cancel && !paused.can_pause);
        let paused_len = paused.received_bytes;
        assert!(paused_len >= 2048 && paused_len < 60_000);
        let partial =
            publish::partial_path_for(dir.path().canonicalize().unwrap().as_path(), &task_id);
        assert_eq!(std::fs::metadata(&partial).unwrap().len(), paused_len);
        assert!(!target.exists());
        assert_eq!(server.request_count(), 1);
        assert!(server.requests()[0].header("range").is_none());

        harness.manager.resume(&task_id).unwrap();
        let task = harness.wait_state(&task_id, State::Completed, WAIT).await;
        assert_eq!(std::fs::read(&target).unwrap(), body);
        assert_eq!(
            task.actual_sha256.as_deref(),
            Some(sha256_hex(&body).as_str())
        );
        assert_eq!(task.received_bytes, 60_000);
        assert!(!partial.exists());
        let requests = server.requests();
        assert_eq!(requests.len(), 2);
        let resume = &requests[1];
        assert_eq!(
            resume.header("range"),
            Some(format!("bytes={paused_len}-").as_str())
        );
        assert_eq!(resume.header("if-range"), Some("\"v1\""));

        // Progress deltas include an initial Downloading(0), bytes+total+percent
        // and, once rate is known, speed+ETA.
        let deltas: Vec<_> = harness
            .events()
            .into_iter()
            .filter_map(|(delta, _)| delta.task)
            .collect();
        assert!(
            deltas
                .iter()
                .any(|task| task.state == State::Downloading && task.received_bytes == 0)
        );
        assert!(deltas.iter().any(|task| {
            task.state == State::Downloading
                && task.received_bytes > 0
                && task.total_bytes == Some(60_000)
                && task.percent.is_some()
        }));
        assert!(deltas.iter().any(|task| {
            task.state == State::Downloading
                && task.bytes_per_second.is_some()
                && task.eta_seconds.is_some()
        }));
        assert!(deltas.iter().any(|task| task.state == State::Verifying));
        assert!(deltas.iter().any(|task| task.state == State::Paused));
    });
}

#[test]
fn redirects_to_other_targets_require_source_and_reserved_or_looping_redirects_fail() {
    multi_thread().block_on(async {
        let body = body_of(900);
        let server = TestServer::start(body.clone());
        server.script(vec![Reply::Fixed(
            FixedReply::new(302).header("Location", "/final.bin"),
        )]);
        let dir = tempfile::tempdir().unwrap();
        let harness = Harness::new();
        let (task_id, target) = harness.start(&server.url("/start.bin"), dir.path(), "out.bin");
        // A managed replay must end on the native response's final URL. A
        // redirect changes the representation's identity, so the replay is
        // rejected as `final-url-changed` and no artifact is written.
        let task = harness.wait_terminal(&task_id, WAIT).await;
        assert_eq!(task.state, State::NeedsSource);
        let error = task.error.as_ref().unwrap();
        assert_eq!(error.code, ErrorCode::SourceChanged);
        assert_eq!(error.detail_id.as_deref(), Some("final-url-changed"));
        assert!(
            !target.exists(),
            "redirected replay never writes the target"
        );
        let requests = server.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1].target, "/final.bin");

        // Redirect to a reserved application origin is blocked.
        server.script(vec![Reply::Fixed(
            FixedReply::new(302).header("Location", "http://tauri.localhost/private"),
        )]);
        let harness = Harness::new();
        let (task_id, target) = harness.start(&server.url("/jump.bin"), dir.path(), "jump.bin");
        let failed = harness.wait_state(&task_id, State::Failed, WAIT).await;
        let error = failed.error.as_ref().unwrap();
        assert_eq!(error.code, ErrorCode::PolicyDenied);
        assert_eq!(error.detail_id.as_deref(), Some("redirect-reserved"));
        assert!(!target.exists());

        // Redirect loops stop after exactly 10 followed hops.
        server.set_default(Reply::Fixed(
            FixedReply::new(302).header("Location", "/loop"),
        ));
        let harness = Harness::new();
        let before = server.requests().len();
        let (task_id, target) = harness.start(&server.url("/loop"), dir.path(), "loop.bin");
        let failed = harness.wait_state(&task_id, State::Failed, WAIT).await;
        let error = failed.error.as_ref().unwrap();
        assert_eq!(error.code, ErrorCode::InvalidUrl);
        assert_eq!(error.detail_id.as_deref(), Some("redirect-limit"));
        assert!(!target.exists());
        let loop_requests = server.requests().len() - before;
        assert_eq!(loop_requests, 11, "initial request + 10 followed hops");
    });
}

#[test]
fn encoded_response_is_rejected_before_any_disk_write() {
    multi_thread().block_on(async {
        let body = body_of(700);
        let server = TestServer::start(body.clone());
        server.script(vec![Reply::resource_with(ResourceOptions {
            content_encoding: Some("gzip".into()),
            ..Default::default()
        })]);
        let dir = tempfile::tempdir().unwrap();
        let harness = Harness::new();
        let (task_id, target) =
            harness.start(&server.url("/encoded.bin"), dir.path(), "encoded.bin");
        let failed = harness.wait_state(&task_id, State::Failed, WAIT).await;
        let error = failed.error.as_ref().unwrap();
        assert_eq!(error.code, ErrorCode::IntegrityFailed);
        assert_eq!(error.detail_id.as_deref(), Some("content-encoding"));
        assert!(!target.exists());
        assert!(!publish::partial_path_for(dir.path(), &task_id).exists());
    });
}

#[test]
fn unknown_total_completes_and_records_actual_size() {
    multi_thread().block_on(async {
        let body = body_of(3000);
        let server = TestServer::start(body.clone());
        server.script(vec![Reply::resource_with(ResourceOptions {
            no_content_length: true,
            ..Default::default()
        })]);
        let dir = tempfile::tempdir().unwrap();
        let harness = Harness::new();
        let (task_id, target) = harness.start(&server.url("/stream.bin"), dir.path(), "stream.bin");
        let task = harness.wait_state(&task_id, State::Completed, WAIT).await;
        assert_eq!(std::fs::read(&target).unwrap(), body);
        assert_eq!(task.received_bytes, 3000);
        assert_eq!(task.total_bytes, Some(3000));
        assert_eq!(task.percent, Some(100.0));
        assert_eq!(task.checksum_kind.as_deref(), Some("none"));
        assert_eq!(
            task.actual_sha256.as_deref(),
            Some(sha256_hex(&body).as_str())
        );
        let deltas: Vec<_> = harness
            .events()
            .into_iter()
            .filter_map(|(delta, _)| delta.task)
            .collect();
        assert!(deltas.iter().any(|task| task.state == State::Downloading
            && task.total_bytes.is_none()
            && task.percent.is_none()));
    });
}

#[test]
fn suggested_names_are_sanitized_and_mime_kept() {
    let harness = Harness::new();
    let offer = harness
        .manager
        .create_offer(
            crate::browser::download::DownloadRequest {
                tab_id: "tab-1".into(),
                url: "https://example.org/a?b=1#frag".into(),
                method: "GET".into(),
                suggested_name: "../../evil\\CON.txt".into(),
                size: Some(42),
                mime: Some("text/plain".into()),
                etag: None,
                last_modified: None,
                digest_sha256: None,
                transport: crate::browser::model::DownloadTransport::ManagedGet,
                final_url: Some("https://example.org/a?b=1#frag".into()),
                status: Some(200),
                engine_transfer_id: None,
                route_version: None,
            },
            "browser-1",
        )
        .unwrap()
        .unwrap();
    assert_eq!(offer.suggested_name, "_CON.txt");
    assert_eq!(offer.tab_id.as_deref(), Some("tab-1"));
    assert_eq!(offer.size, Some(42));
    assert_eq!(offer.mime.as_deref(), Some("text/plain"));
    assert_eq!(offer.kind, "managed-get");
    assert_eq!(
        harness.manager.owner_for_offer(&offer.offer_id).as_deref(),
        Some("browser-1")
    );
    let (_, offers, _) = harness.manager.snapshot();
    assert_eq!(offers.len(), 1);
    let _ = DownloadOffer::clone(&offer);
    let _ = Path::new("/");
}
