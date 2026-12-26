//! R08 managed-GET source identity: a replay with a different final URL,
//! MIME type, validator or digest must never write/truncate the partial or
//! replace an existing artifact, while user-intended HTML downloads remain
//! allowed when their identity matches the native response.

use super::super::publish;
use super::support::*;
use crate::browser::download::DownloadRequest;
use crate::browser::model::{DownloadState as State, DownloadTransport, ErrorCode};
use std::time::Duration;

fn multi_thread() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

fn login_html() -> Vec<u8> {
    b"<!doctype html><html><head><title>Browser QA Login</title></head><body><h1>Sign in</h1></body></html>".to_vec()
}

fn partial_for(dir: &std::path::Path, task_id: &str) -> std::path::PathBuf {
    publish::partial_path_for(dir.canonicalize().unwrap().as_path(), task_id)
}

#[test]
fn login_redirect_200_never_overwrites_existing_artifact() {
    multi_thread().block_on(async {
        let old = b"old-export-bytes".to_vec();
        let html = login_html();
        let server = TestServer::start(html.clone());
        // Request #1 (managed replay of /download-auth) redirects to login;
        // request #2 (/login?next=...) is the 200 HTML login page.
        server.script(vec![Reply::Fixed(
            FixedReply::new(302).header("Location", "/login?next=/download-auth"),
        )]);
        server.set_default(Reply::resource_with(ResourceOptions {
            etag: Some("\"login\"".into()),
            content_type: "text/html; charset=utf-8".into(),
            ..Default::default()
        }));
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("export.bin");
        std::fs::write(&target, &old).unwrap();
        let harness = Harness::new();
        let url = server.url("/download-auth");
        let offer = harness
            .make_offer_with_identity(
                &url,
                "export.bin",
                Some(&url),
                Some("application/octet-stream"),
                Some("\"v1\""),
                Some(2048),
                None,
            )
            .unwrap()
            .expect("offer");
        let task_id = harness
            .choose(&offer.offer_id, &target, true)
            .task_id
            .expect("task");
        let task = harness.wait_terminal(&task_id, WAIT).await;
        assert_eq!(task.state, State::NeedsSource);
        let error = task.error.as_ref().expect("error");
        assert_eq!(error.code, ErrorCode::SourceChanged);
        assert_eq!(error.detail_id.as_deref(), Some("final-url-changed"));
        assert_eq!(
            std::fs::read(&target).unwrap(),
            old,
            "old artifact must survive a login-page 200"
        );
        assert!(
            !partial_for(dir.path(), &task_id).exists(),
            "identity rejection happens before any partial write"
        );
        assert_eq!(
            server.request_count(),
            2,
            "replay followed one login redirect"
        );
        let requests = server.requests();
        assert_eq!(requests[0].target, "/download-auth");
        assert!(requests[1].target.starts_with("/login"));
    });
}

#[test]
fn same_url_login_html_200_is_rejected_before_overwriting() {
    multi_thread().block_on(async {
        let old = b"old-export-bytes".to_vec();
        let html = login_html();
        let server = TestServer::start(html.clone());
        server.set_default(Reply::resource_with(ResourceOptions {
            etag: Some("\"login\"".into()),
            content_type: "text/html; charset=utf-8".into(),
            ..Default::default()
        }));
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("export.bin");
        std::fs::write(&target, &old).unwrap();
        let harness = Harness::new();
        let url = server.url("/auth/download");
        let offer = harness
            .make_offer_with_identity(
                &url,
                "export.bin",
                Some(&url),
                Some("application/octet-stream"),
                Some("\"v1\""),
                Some(html.len() as u64),
                None,
            )
            .unwrap()
            .expect("offer");
        let task_id = harness
            .choose(&offer.offer_id, &target, true)
            .task_id
            .expect("task");
        let task = harness.wait_terminal(&task_id, WAIT).await;
        assert_eq!(task.state, State::NeedsSource);
        let error = task.error.as_ref().expect("error");
        assert_eq!(error.detail_id.as_deref(), Some("content-type-changed"));
        assert_eq!(std::fs::read(&target).unwrap(), old);
        assert!(!partial_for(dir.path(), &task_id).exists());
        assert_eq!(server.request_count(), 1);
        // The recorded native representation was binary; the HTML page could
        // never be accepted as the same resource.
        assert_eq!(task.expected_sha256, None);
    });
}

#[test]
fn changed_validator_requires_explicit_restart_and_keeps_old_artifact() {
    multi_thread().block_on(async {
        let old = b"old-export-bytes".to_vec();
        let new_body = body_of(2000);
        let server = TestServer::start(new_body.clone());
        server.set_default(Reply::resource_with(ResourceOptions {
            etag: Some("\"v2\"".into()),
            ..Default::default()
        }));
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("changing.bin");
        std::fs::write(&target, &old).unwrap();
        let harness = Harness::new();
        let url = server.url("/download/changing");
        let offer = harness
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
        let task_id = harness
            .choose(&offer.offer_id, &target, true)
            .task_id
            .expect("task");
        let restart = harness.wait_terminal(&task_id, WAIT).await;
        assert_eq!(restart.state, State::RestartRequired);
        assert_eq!(restart.restart_reason.as_deref(), Some("validator-changed"));
        assert_eq!(
            restart.error.as_ref().unwrap().detail_id.as_deref(),
            Some("validator-changed")
        );
        assert_eq!(
            restart.error.as_ref().unwrap().code,
            ErrorCode::SourceChanged
        );
        assert!(restart.can_retry);
        assert_eq!(std::fs::read(&target).unwrap(), old);
        assert!(!partial_for(dir.path(), &task_id).exists());
        assert_eq!(server.request_count(), 1);

        // An explicit restart re-records validators from the new response.
        harness.manager.retry(&task_id).unwrap();
        let done = harness.wait_state(&task_id, State::Completed, WAIT).await;
        assert_eq!(std::fs::read(&target).unwrap(), new_body);
        assert_eq!(done.verifier.value.as_deref(), Some("\"v2\""));
        assert_eq!(
            done.actual_sha256.as_deref(),
            Some(sha256_hex(&new_body).as_str())
        );
        assert_eq!(server.request_count(), 2);
        assert!(!partial_for(dir.path(), &task_id).exists());
    });
}

#[test]
fn user_intended_html_download_succeeds_when_identity_matches() {
    multi_thread().block_on(async {
        let html =
            b"<!doctype html><html><body><h1>Report</h1><table>42</table></body></html>".to_vec();
        let server = TestServer::start(html.clone());
        server.set_default(Reply::resource_with(ResourceOptions {
            etag: Some("\"html-v1\"".into()),
            content_type: "text/html; charset=utf-8".into(),
            ..Default::default()
        }));
        let dir = tempfile::tempdir().unwrap();
        let harness = Harness::new();
        let url = server.url("/download/html");
        let offer = harness
            .make_offer_with_identity(
                &url,
                "browser-qa.html",
                Some(&url),
                Some("text/html; charset=utf-8"),
                Some("\"html-v1\""),
                Some(html.len() as u64),
                None,
            )
            .unwrap()
            .expect("offer");
        let target = dir.path().join("browser-qa.html");
        let picked = harness.choose(&offer.offer_id, &target, false);
        assert!(
            picked.task_id.is_none(),
            "active HTML needs an explicit choice"
        );
        let risk = picked.decision_id.expect("HTML risk prompt");
        assert_eq!(
            server.request_count(),
            0,
            "no fetch before explicit consent"
        );
        let task_id = harness
            .manager
            .answer_with_outcome(&risk, "allow-once")
            .unwrap()
            .task_id
            .expect("task");
        let task = harness.wait_state(&task_id, State::Completed, WAIT).await;
        assert_eq!(task.transport, DownloadTransport::ManagedGet);
        assert_eq!(std::fs::read(&target).unwrap(), html);
        assert_eq!(
            task.actual_sha256.as_deref(),
            Some(sha256_hex(&html).as_str())
        );
        assert!(task.error.is_none());
        assert_eq!(server.request_count(), 1);
    });
}

#[test]
fn resume_200_login_html_keeps_partial_and_old_artifact() {
    multi_thread().block_on(async {
        let body = body_of(8000);
        let old = b"old-target".to_vec();
        let server = TestServer::start(body.clone());
        server.set_default(Reply::resource_with(ResourceOptions {
            etag: Some("\"v1\"".into()),
            chunk_size: 1024,
            chunk_delay_ms: 40,
            ..Default::default()
        }));
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("resume-login.bin");
        std::fs::write(&target, &old).unwrap();
        let harness = Harness::new();
        let url = server.url("/download/resume-login");
        let offer = harness
            .make_offer_with_identity(
                &url,
                "resume-login.bin",
                Some(&url),
                Some("application/octet-stream"),
                Some("\"v1\""),
                Some(body.len() as u64),
                None,
            )
            .unwrap()
            .expect("offer");
        let task_id = harness
            .choose(&offer.offer_id, &target, true)
            .task_id
            .expect("task");
        harness.wait_for_sync(&task_id, WAIT, |task| {
            task.state == State::Downloading && task.received_bytes >= 1024
        });
        harness.manager.pause(&task_id).unwrap();
        let paused = harness.task(&task_id).expect("paused task");
        assert_eq!(paused.state, State::Paused);
        let paused_len = paused.received_bytes;
        assert!(paused_len > 0 && paused_len < body.len() as u64);
        let partial = partial_for(dir.path(), &task_id);
        let partial_before = std::fs::read(&partial).unwrap();

        // On resume the site answers with a 200 HTML login page instead of a
        // range; the partial and old target must stay untouched.
        server.set_default(Reply::resource_with(ResourceOptions {
            etag: Some("\"login\"".into()),
            content_type: "text/html; charset=utf-8".into(),
            ignore_range: true,
            ..Default::default()
        }));
        harness.manager.resume(&task_id).unwrap();
        let task = harness.wait_terminal(&task_id, WAIT).await;
        assert_eq!(task.state, State::NeedsSource);
        assert_eq!(
            task.error.as_ref().unwrap().detail_id.as_deref(),
            Some("content-type-changed")
        );
        assert_eq!(std::fs::read(&target).unwrap(), old);
        assert_eq!(std::fs::read(&partial).unwrap(), partial_before);
        assert_eq!(server.request_count(), 2);
        // The second request was the resumed ranged request.
        assert_eq!(
            server.requests()[1].header("range"),
            Some(format!("bytes={paused_len}-").as_str())
        );
    });
}

#[test]
fn native_digest_hint_mismatch_never_replaces_existing_target() {
    multi_thread().block_on(async {
        let old = b"old-target".to_vec();
        let expected_body = body_of(3000);
        let served_body = body_of(3000)
            .into_iter()
            .map(|byte| byte.wrapping_add(7))
            .collect::<Vec<_>>();
        let server = TestServer::start(served_body.clone());
        server.set_default(Reply::resource_with(ResourceOptions {
            etag: Some("\"v1\"".into()),
            ..Default::default()
        }));
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("digest.bin");
        std::fs::write(&target, &old).unwrap();
        let harness = Harness::new();
        let url = server.url("/download/digest");
        let digest = sha256_hex(&expected_body);
        let offer = harness
            .make_offer_with_identity(
                &url,
                "digest.bin",
                Some(&url),
                Some("application/octet-stream"),
                Some("\"v1\""),
                Some(served_body.len() as u64),
                Some(&digest),
            )
            .unwrap()
            .expect("offer");
        let task_id = harness
            .choose(&offer.offer_id, &target, true)
            .task_id
            .expect("task");
        let failed = harness.wait_terminal(&task_id, WAIT).await;
        assert_eq!(failed.state, State::Failed);
        let error = failed.error.as_ref().expect("error");
        assert_eq!(error.code, ErrorCode::IntegrityFailed);
        assert_eq!(error.detail_id.as_deref(), Some("checksum-mismatch"));
        assert_eq!(
            failed.actual_sha256.as_deref(),
            Some(sha256_hex(&served_body).as_str())
        );
        assert_eq!(failed.expected_sha256.as_deref(), Some(digest.as_str()));
        assert_eq!(std::fs::read(&target).unwrap(), old);
        let partial = partial_for(dir.path(), &task_id);
        assert_eq!(std::fs::read(&partial).unwrap(), served_body);
        assert!(failed.can_retry && failed.can_cleanup);
        assert_eq!(server.request_count(), 1);
    });
}

#[test]
fn managed_offer_rejects_non_get_and_redirected_identity_before_any_state() {
    let harness = Harness::new();
    let reject = |request: DownloadRequest| -> (ErrorCode, Option<String>) {
        let error = harness
            .manager
            .create_offer(request, "main")
            .expect_err("must reject");
        (error.code, error.detail_id)
    };
    let base = |url: &str, method: &str| DownloadRequest {
        tab_id: "tab-1".into(),
        url: url.into(),
        method: method.into(),
        suggested_name: "x.bin".into(),
        size: None,
        mime: None,
        etag: None,
        last_modified: None,
        digest_sha256: None,
        transport: DownloadTransport::ManagedGet,
        final_url: Some(url.into()),
        status: Some(200),
        engine_transfer_id: None,
        route_version: None,
    };
    // Unknown (empty) and non-GET methods are never rewritten to GET.
    for method in ["", "POST", "HEAD", "PUT"] {
        let (code, detail) = reject(base("https://example.org/x", method));
        assert_eq!(code, ErrorCode::Unsupported, "method {method}");
        assert_eq!(detail.as_deref(), Some("non-replayable-download"));
    }
    let mut redirected = base("https://example.org/x", "GET");
    redirected.final_url = Some("https://example.org/login?next=/x".into());
    let (code, detail) = reject(redirected);
    assert_eq!(code, ErrorCode::Unsupported);
    assert_eq!(detail.as_deref(), Some("redirected-download"));
    let mut auth = base("https://example.org/x", "GET");
    auth.status = Some(401);
    let (code, detail) = reject(auth);
    assert_eq!(code, ErrorCode::Unsupported);
    assert_eq!(detail.as_deref(), Some("non-200-response"));
    // Engine transport requires a live engine and an opaque transfer id.
    let mut engine = base("https://example.org/x", "POST");
    engine.transport = DownloadTransport::EngineManaged;
    engine.engine_transfer_id = Some("transfer-0001".into());
    let error = harness
        .manager
        .create_offer(engine, "main")
        .expect_err("no engine");
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert_eq!(error.detail_id.as_deref(), Some("engine-unavailable"));
    let _fake = harness.attach_fake_engine();
    let mut engine = base("https://example.org/x", "POST");
    engine.transport = DownloadTransport::EngineManaged;
    engine.engine_transfer_id = Some("transfer-0001".into());
    let offer = harness
        .manager
        .create_offer(engine, "main")
        .unwrap()
        .expect("offer");
    assert_eq!(offer.kind, "native-response");
    let (tasks, offers, decisions) = harness.manager.snapshot();
    assert_eq!(offers.len(), 1);
    assert!(tasks.is_empty() && decisions.is_empty());
    // A managed engine request with auth status is rejected defensively.
    let mut auth_engine = base("https://example.org/x", "GET");
    auth_engine.transport = DownloadTransport::EngineManaged;
    auth_engine.engine_transfer_id = Some("transfer-0002".into());
    auth_engine.status = Some(403);
    let error = harness
        .manager
        .create_offer(auth_engine, "main")
        .expect_err("auth status");
    assert_eq!(error.code, ErrorCode::PolicyDenied);
    assert_eq!(error.detail_id.as_deref(), Some("auth-required"));
    assert!(!harness.events().is_empty());
}

#[test]
fn core_rejects_managed_get_missing_final_url_status_or_mime() {
    let harness = Harness::new();
    let base = |url: &str| DownloadRequest {
        tab_id: "tab-1".into(),
        url: url.into(),
        method: "GET".into(),
        suggested_name: "x.bin".into(),
        size: None,
        mime: Some("application/octet-stream".into()),
        etag: None,
        last_modified: None,
        digest_sha256: None,
        transport: DownloadTransport::ManagedGet,
        final_url: Some(url.into()),
        status: Some(200),
        engine_transfer_id: None,
        route_version: None,
    };
    let reject = |request: DownloadRequest| -> Option<String> {
        let error = harness
            .manager
            .create_offer(request, "main")
            .expect_err("incomplete identity must be rejected");
        assert_eq!(error.code, ErrorCode::Unsupported);
        error.detail_id
    };

    // The driver could not prove the final URI: never guess a public GET.
    let mut missing_final = base("https://example.org/download/x.bin");
    missing_final.final_url = None;
    assert_eq!(reject(missing_final).as_deref(), Some("final-url-missing"));

    let mut missing_status = base("https://example.org/download/x.bin");
    missing_status.status = None;
    assert_eq!(reject(missing_status).as_deref(), Some("status-missing"));

    let mut missing_mime = base("https://example.org/download/x.bin");
    missing_mime.mime = None;
    assert_eq!(reject(missing_mime).as_deref(), Some("mime-missing"));

    // A non-GET or unknown method is rejected before any other fact matters.
    for method in ["", "UNKNOWN", "POST", "PUT"] {
        let mut request = base("https://example.org/download/x.bin");
        request.method = method.into();
        assert_eq!(
            reject(request).as_deref(),
            Some("non-replayable-download"),
            "method {method:?}"
        );
    }

    let (tasks, offers, decisions) = harness.manager.snapshot();
    assert!(offers.is_empty() && tasks.is_empty() && decisions.is_empty());
}

#[test]
fn non_replayable_identity_download_uses_one_native_response_and_zero_replays() {
    multi_thread().block_on(async {
        // The origin would answer any replay with a same-length but different
        // anonymous file; the engine capture must win and no request may be
        // issued by Core.
        let captured = body_of(2048);
        let anonymous = captured
            .iter()
            .map(|byte| byte.wrapping_add(11))
            .collect::<Vec<_>>();
        let server = TestServer::start(anonymous.clone());
        let url = server.url("/auth/export");
        let harness = Harness::new();
        let fake = harness.attach_fake_engine();
        let transfer_id = "identity-capture-0001";
        harness.write_engine_temp(transfer_id, &captured);
        fake.finished(
            transfer_id,
            captured.len() as u64,
            Some(captured.len() as u64),
        );
        // Windows/macOS cannot always observe the method; UNKNOWN must stay
        // engine-owned and never be rewritten to GET.
        let offer = harness
            .make_engine_offer(
                transfer_id,
                &url,
                "export.bin",
                "UNKNOWN",
                Some(&url),
                Some("application/octet-stream"),
                Some(captured.len() as u64),
            )
            .unwrap()
            .expect("engine offer");
        assert_eq!(offer.kind, "native-response");
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("export.bin");
        std::fs::write(&target, b"old-artifact").unwrap();
        let task_id = harness
            .choose(&offer.offer_id, &target, true)
            .task_id
            .expect("task");
        let task = harness.wait_terminal(&task_id, WAIT).await;
        assert_eq!(task.state, State::Completed);
        assert_eq!(task.transport, DownloadTransport::EngineManaged);
        assert_eq!(task.received_bytes, captured.len() as u64);
        assert_eq!(std::fs::read(&target).unwrap(), captured);
        assert_eq!(
            server.request_count(),
            0,
            "an engine-managed identity download must make zero second requests"
        );
        assert!(!harness.engine_temp_exists(transfer_id));
    });
}

#[test]
fn proven_public_get_without_content_length_completes_in_one_request() {
    multi_thread().block_on(async {
        let body = body_of(1500);
        let server = TestServer::start(body.clone());
        server.set_default(Reply::resource_with(ResourceOptions {
            no_content_length: true,
            etag: None,
            ..Default::default()
        }));
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("nolength.bin");
        let harness = Harness::new();
        let url = server.url("/download/no-length");
        let offer = harness
            .make_offer_with_identity(
                &url,
                "nolength.bin",
                Some(&url),
                Some("application/octet-stream"),
                None,
                None,
                None,
            )
            .unwrap()
            .expect("offer");
        let task_id = harness
            .choose(&offer.offer_id, &target, false)
            .task_id
            .expect("task");
        let task = harness.wait_terminal(&task_id, WAIT).await;
        assert_eq!(task.state, State::Completed);
        assert_eq!(task.transport, DownloadTransport::ManagedGet);
        assert_eq!(std::fs::read(&target).unwrap(), body);
        assert_eq!(server.request_count(), 1);
    });
}

#[test]
fn strict_managed_attempt_never_follows_redirects_or_publishes_a_session_response() {
    multi_thread().block_on(async {
        for reply in [
            FixedReply::new(302).header("Location", "/other"),
            FixedReply::new(200)
                .header("Set-Cookie", "session=test")
                .body(body_of(512)),
        ] {
            let server = TestServer::start(body_of(512));
            server.script(vec![Reply::Fixed(reply)]);
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("file.bin");
            let harness = Harness::new();
            let url = server.url("/attachment");
            let request = DownloadRequest {
                tab_id: "tab-1".into(),
                url: url.clone(),
                method: "GET".into(),
                suggested_name: "file.bin".into(),
                size: None,
                mime: Some("application/octet-stream".into()),
                etag: None,
                last_modified: None,
                digest_sha256: None,
                transport: DownloadTransport::ManagedGet,
                final_url: Some(url),
                status: Some(200),
                engine_transfer_id: None,
                route_version: None,
            };
            let offer = harness
                .manager
                .create_offer_with_policy(request, "main", true)
                .unwrap()
                .unwrap();
            let id = harness
                .choose(&offer.offer_id, &target, false)
                .task_id
                .unwrap();
            let task = harness.wait_terminal(&id, WAIT).await;
            assert_eq!(task.state, State::NeedsSource);
            assert!(!target.exists());
            assert_eq!(server.request_count(), 1);
            let requests = server.requests();
            assert!(requests[0].header("Cookie").is_none());
            assert!(requests[0].header("Authorization").is_none());
        }
    });
}
