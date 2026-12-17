//! Resume correctness: short reads, Range validation, 200 restarts and 416.

use super::super::publish;
use super::super::state;
use super::support::*;
use crate::browser::model::{DownloadState as State, ErrorCode};
use std::path::{Path, PathBuf};

fn slow_reply(etag: Option<&str>) -> Reply {
    Reply::resource_with(ResourceOptions {
        etag: etag.map(str::to_owned),
        chunk_size: 1024,
        chunk_delay_ms: 80,
        ..Default::default()
    })
}

fn paused_download(
    harness: &Harness,
    server: &TestServer,
    dir: &Path,
    url: &str,
    name: &str,
    overwrite: bool,
) -> (String, PathBuf) {
    let target = dir.join(name);
    if overwrite {
        std::fs::write(&target, b"old-target").unwrap();
    }
    let offer = harness.make_offer(url, name);
    let task_id = harness
        .choose(&offer.offer_id, &target, overwrite)
        .task_id
        .unwrap();
    harness.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 1024
    });
    harness.manager.pause(&task_id).unwrap();
    (task_id, target)
}

/// Replace the partial and record with a controlled prefix/identity snapshot so
/// each resume edge can be exercised deterministically.
#[allow(clippy::too_many_arguments)]
fn seed_partial(
    harness: &Harness,
    task_id: &str,
    full_len: u64,
    prefix: &[u8],
    expected_digest: Option<&str>,
    strong_etag: Option<&str>,
    content_type: Option<&str>,
) {
    let mut guard = harness.manager.inner.lock_state();
    let entry = guard.task_mut(task_id).expect("task exists");
    let partial = entry.record.partial_path.clone();
    std::fs::write(&partial, prefix).expect("write seeded partial");
    let record = &mut entry.record;
    record.expected_total = Some(full_len);
    record.total_bytes = Some(full_len);
    record.offer_total = None;
    record.received_bytes = prefix.len() as u64;
    record.expected_sha256 = expected_digest.map(str::to_owned);
    record.digest_source = expected_digest.map(|_| "response".to_owned());
    record.checksum_kind = expected_digest.map(|_| "sha-256".to_owned());
    record.actual_sha256 = None;
    record.etag = strong_etag.map(str::to_owned);
    record.strong_etag = strong_etag.map(str::to_owned);
    record.content_type = content_type.map(str::to_owned);
    record.content_encoding = None;
    record.state = State::Paused;
    record.error = None;
    record.restart_reason = None;
    record.publish_pending = false;
    record.retry_restarts = false;
    record.can_cleanup = false;
    record.bytes_per_second = None;
    record.eta_seconds = None;
    state::touch(record);
    harness
        .manager
        .inner
        .persist(&guard)
        .expect("persist seeded state");
}

fn fixed_206(headers: &[(&str, &str)], body: &[u8]) -> Reply {
    let mut reply = FixedReply::new(206);
    for (name, value) in headers {
        reply = reply.header(name, *value);
    }
    Reply::Fixed(reply.body(body.to_vec()))
}

#[test]
fn dropped_connection_keeps_partial_and_retry_resumes_with_range() {
    let body = body_of(8000);
    let server = TestServer::start(body.clone());
    server.script(vec![
        Reply::resource_with(ResourceOptions {
            truncate_body: Some(3000),
            chunk_size: 1024,
            chunk_delay_ms: 5,
            ..Default::default()
        }),
        Reply::resource(),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let (task_id, target) = harness.start(&server.url("/drop.bin"), dir.path(), "drop.bin");
    let failed = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Failed);
    let error = failed.error.as_ref().unwrap();
    assert!(error.retryable);
    assert!(failed.can_retry);
    let partial = publish::partial_path_for(dir.path().canonicalize().unwrap().as_path(), &task_id);
    let partial_len = std::fs::metadata(&partial).unwrap().len();
    assert_eq!(partial_len, 3000);
    assert_eq!(std::fs::read(&partial).unwrap(), body[..3000]);
    assert!(!target.exists());
    assert_eq!(server.request_count(), 1);

    harness.manager.retry(&task_id).unwrap();
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert_eq!(
        task.actual_sha256.as_deref(),
        Some(sha256_hex(&body).as_str())
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].header("range"), Some("bytes=3000-"));
    assert_eq!(requests[1].header("if-range"), Some("\"v1\""));
    assert!(!partial.exists());
}

#[test]
fn clean_short_read_at_stream_end_is_detected_and_retry_resumes_from_actual_length() {
    let body = body_of(8000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply(Some("\"v1\"")));
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let (task_id, target) = paused_download(
        &harness,
        &server,
        dir.path(),
        &server.url("/short.bin"),
        "short.bin",
        false,
    );
    seed_partial(
        &harness,
        &task_id,
        8000,
        &body[..3000],
        None,
        Some("\"v1\""),
        Some("application/octet-stream"),
    );
    // 206 without Content-Length: the connection ends after only 500 of the
    // 5000 declared range bytes → clean short read at stream end.
    server.script(vec![fixed_206(
        &[
            ("Content-Range", "bytes 3000-7999/8000"),
            ("ETag", "\"v1\""),
            ("Content-Type", "application/octet-stream"),
        ],
        &body[3000..3500],
    )]);
    harness.manager.resume(&task_id).unwrap();
    let failed = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Failed);
    let error = failed.error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::IntegrityFailed);
    assert_eq!(error.detail_id.as_deref(), Some("short-read"));
    assert!(failed.can_retry);
    let partial = publish::partial_path_for(dir.path().canonicalize().unwrap().as_path(), &task_id);
    assert_eq!(std::fs::metadata(&partial).unwrap().len(), 3500);
    assert!(!target.exists());
    assert_eq!(server.request_count(), 2);

    // Retrying resumes from the actual 3500 bytes already on disk.
    server.script(vec![Reply::resource()]);
    harness.manager.retry(&task_id).unwrap();
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert_eq!(
        task.actual_sha256.as_deref(),
        Some(sha256_hex(&body).as_str())
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[2].header("range"), Some("bytes=3500-"));
}

#[test]
fn wrong_content_range_fields_are_rejected_without_polluting_partial_or_old_target() {
    let body = body_of(8000);
    let cases: [(&str, Vec<(&str, &str)>, &str); 6] = [
        (
            "range-start-mismatch",
            vec![
                ("Content-Range", "bytes 3001-7999/8000"),
                ("Content-Length", "4999"),
            ],
            "start",
        ),
        (
            "range-end-mismatch",
            vec![
                ("Content-Range", "bytes 3000-7000/8000"),
                ("Content-Length", "4001"),
            ],
            "end",
        ),
        (
            "range-total-mismatch",
            vec![
                ("Content-Range", "bytes 3000-8999/9000"),
                ("Content-Length", "6000"),
            ],
            "total",
        ),
        (
            "range-length-mismatch",
            vec![
                ("Content-Range", "bytes 3000-7999/8000"),
                ("Content-Length", "4000"),
            ],
            "segment",
        ),
        (
            "missing-content-range",
            vec![("Content-Length", "5000")],
            "missing",
        ),
        (
            "range-total-missing",
            vec![
                ("Content-Range", "bytes 3000-7999/*"),
                ("Content-Length", "5000"),
            ],
            "unknown-total",
        ),
    ];
    for (reason, headers, label) in cases {
        let server = TestServer::start(body.clone());
        server.set_default(slow_reply(Some("\"v1\"")));
        let dir = tempfile::tempdir().unwrap();
        let harness = Harness::new();
        let (task_id, target) = paused_download(
            &harness,
            &server,
            dir.path(),
            &server.url("/bad-range.bin"),
            "bad-range.bin",
            true,
        );
        seed_partial(
            &harness,
            &task_id,
            8000,
            &body[..3000],
            None,
            Some("\"v1\""),
            Some("application/octet-stream"),
        );
        let mut headers = headers;
        headers.push(("ETag", "\"v1\""));
        headers.push(("Content-Type", "application/octet-stream"));
        let response_body = body[..headers
            .iter()
            .find(|(name, _)| *name == "Content-Length")
            .and_then(|(_, value)| value.parse::<usize>().ok())
            .unwrap_or(0)]
            .to_vec();
        server.script(vec![fixed_206(&headers, &response_body)]);
        harness.manager.resume(&task_id).unwrap();
        let restart =
            harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::RestartRequired);
        let error = restart.error.as_ref().unwrap();
        assert_eq!(error.code, ErrorCode::SourceChanged, "case {label}");
        assert_eq!(error.detail_id.as_deref(), Some(reason), "case {label}");
        assert_eq!(
            restart.restart_reason.as_deref(),
            Some(reason),
            "case {label}"
        );
        assert!(restart.can_retry, "case {label}");
        assert!(restart.can_cleanup, "case {label}");
        let partial =
            publish::partial_path_for(dir.path().canonicalize().unwrap().as_path(), &task_id);
        assert_eq!(
            std::fs::read(&partial).unwrap(),
            body[..3000],
            "partial untouched for {label}"
        );
        assert_eq!(
            std::fs::read(&target).unwrap(),
            b"old-target",
            "old target preserved for {label}"
        );
        assert_eq!(server.request_count(), 2);
        assert_eq!(std::fs::read(&partial).unwrap().len(), 3000);
    }
}

#[test]
fn resume_206_rejects_changed_validator_encoding_and_content_type() {
    let body = body_of(8000);
    struct Case {
        label: &'static str,
        headers: Vec<(&'static str, &'static str)>,
        reason: &'static str,
    }
    let cases = [
        Case {
            label: "validator",
            headers: vec![
                ("Content-Range", "bytes 3000-7999/8000"),
                ("Content-Length", "5000"),
                ("ETag", "\"v2\""),
                ("Content-Type", "application/octet-stream"),
            ],
            reason: "validator-changed",
        },
        Case {
            label: "missing-validator",
            headers: vec![
                ("Content-Range", "bytes 3000-7999/8000"),
                ("Content-Length", "5000"),
                ("Content-Type", "application/octet-stream"),
            ],
            reason: "validator-missing",
        },
        Case {
            label: "encoding",
            headers: vec![
                ("Content-Range", "bytes 3000-7999/8000"),
                ("Content-Length", "5000"),
                ("ETag", "\"v1\""),
                ("Content-Encoding", "gzip"),
                ("Content-Type", "application/octet-stream"),
            ],
            reason: "content-encoding-changed",
        },
        Case {
            label: "content-type",
            headers: vec![
                ("Content-Range", "bytes 3000-7999/8000"),
                ("Content-Length", "5000"),
                ("ETag", "\"v1\""),
                ("Content-Type", "text/html"),
            ],
            reason: "content-type-changed",
        },
    ];
    for case in cases {
        let server = TestServer::start(body.clone());
        server.set_default(slow_reply(Some("\"v1\"")));
        let dir = tempfile::tempdir().unwrap();
        let harness = Harness::new();
        let (task_id, target) = paused_download(
            &harness,
            &server,
            dir.path(),
            &server.url("/identity.bin"),
            "identity.bin",
            true,
        );
        seed_partial(
            &harness,
            &task_id,
            8000,
            &body[..3000],
            None,
            Some("\"v1\""),
            Some("application/octet-stream"),
        );
        server.script(vec![fixed_206(&case.headers, &body[3000..])]);
        harness.manager.resume(&task_id).unwrap();
        let restart =
            harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::RestartRequired);
        assert_eq!(
            restart.restart_reason.as_deref(),
            Some(case.reason),
            "case {}",
            case.label
        );
        assert_eq!(
            restart.error.as_ref().unwrap().detail_id.as_deref(),
            Some(case.reason)
        );
        let partial =
            publish::partial_path_for(dir.path().canonicalize().unwrap().as_path(), &task_id);
        assert_eq!(
            std::fs::read(&partial).unwrap(),
            body[..3000],
            "case {}",
            case.label
        );
        assert_eq!(
            std::fs::read(&target).unwrap(),
            b"old-target",
            "case {}",
            case.label
        );
    }
}

#[test]
fn resume_200_ignoring_range_restarts_from_zero_and_marks_restarted() {
    let body = body_of(8000);
    let digest = sha256_hex(&body);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply(Some("\"v1\"")));
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let (task_id, target) = paused_download(
        &harness,
        &server,
        dir.path(),
        &server.url("/restart.bin"),
        "restart.bin",
        false,
    );
    seed_partial(
        &harness,
        &task_id,
        8000,
        &body[..3000],
        Some(&digest),
        Some("\"v1\""),
        Some("application/octet-stream"),
    );
    // Server ignores Range and answers with a full 200.
    server.set_default(Reply::resource_with(ResourceOptions {
        ignore_range: true,
        ..Default::default()
    }));
    harness.clear_events();
    harness.manager.resume(&task_id).unwrap();
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert!(
        task.restarted,
        "200 to a Range request must be reported as a restart"
    );
    assert_eq!(task.expected_sha256.as_deref(), Some(digest.as_str()));
    assert_eq!(task.actual_sha256.as_deref(), Some(digest.as_str()));
    assert_eq!(task.checksum_kind.as_deref(), Some("sha-256"));
    assert_eq!(task.total_bytes, Some(8000));
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].header("range"), Some("bytes=3000-"));
    let deltas: Vec<_> = harness
        .events()
        .into_iter()
        .filter_map(|(delta, _)| delta.task)
        .collect();
    assert!(
        deltas
            .iter()
            .any(|task| task.state == State::Downloading && task.restarted)
    );
    assert_eq!(deltas.last().unwrap().state, State::Completed);
    assert!(deltas.last().unwrap().restarted);
    let partial = publish::partial_path_for(dir.path().canonicalize().unwrap().as_path(), &task_id);
    assert!(!partial.exists());
}

#[test]
fn resume_200_with_changed_etag_restarts_and_drops_stale_digest() {
    let old_body = body_of(8000);
    let new_body = body_of(7000)
        .into_iter()
        .map(|byte| byte.wrapping_add(3))
        .collect::<Vec<_>>();
    let server = TestServer::start(old_body.clone());
    server.set_default(slow_reply(Some("\"v1\"")));
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let (task_id, target) = paused_download(
        &harness,
        &server,
        dir.path(),
        &server.url("/changed.bin"),
        "changed.bin",
        false,
    );
    let stale_digest = sha256_hex(&old_body);
    seed_partial(
        &harness,
        &task_id,
        8000,
        &old_body[..3000],
        Some(&stale_digest),
        Some("\"v1\""),
        Some("application/octet-stream"),
    );
    // The resource changed: new body/ETag. If-Range v1 no longer matches, so
    // the server answers 200 with the new representation.
    server.set_body(new_body.clone());
    server.set_default(Reply::resource_with(ResourceOptions {
        etag: Some("\"v2\"".into()),
        ..Default::default()
    }));
    harness.manager.resume(&task_id).unwrap();
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), new_body);
    assert!(task.restarted);
    assert_eq!(task.verifier.value.as_deref(), Some("\"v2\""));
    assert_eq!(
        task.expected_sha256, None,
        "stale digest of the old representation is dropped"
    );
    assert_eq!(
        task.actual_sha256.as_deref(),
        Some(sha256_hex(&new_body).as_str())
    );
    assert_eq!(task.checksum_kind.as_deref(), Some("none"));
    assert_eq!(task.total_bytes, Some(7000));
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].header("if-range"), Some("\"v1\""));
}

#[test]
fn http_416_with_complete_partial_and_matching_digest_verifies_and_publishes() {
    let body = body_of(6000);
    let digest = sha256_hex(&body);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply(Some("\"v1\"")));
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let (task_id, target) = paused_download(
        &harness,
        &server,
        dir.path(),
        &server.url("/complete.bin"),
        "complete.bin",
        false,
    );
    seed_partial(
        &harness,
        &task_id,
        6000,
        &body,
        Some(&digest),
        Some("\"v1\""),
        None,
    );
    server.set_default(Reply::resource());
    harness.clear_events();
    harness.manager.resume(&task_id).unwrap();
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert_eq!(task.actual_sha256.as_deref(), Some(digest.as_str()));
    assert_eq!(task.expected_sha256.as_deref(), Some(digest.as_str()));
    assert_eq!(task.checksum_kind.as_deref(), Some("sha-256"));
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].header("range"), Some("bytes=6000-"));
    let deltas: Vec<_> = harness
        .events()
        .into_iter()
        .filter_map(|(delta, _)| delta.task)
        .collect();
    assert!(deltas.iter().any(|task| task.state == State::Verifying));
    assert_eq!(deltas.last().unwrap().state, State::Completed);
    assert!(
        deltas.iter().all(|task| task.state != State::Downloading),
        "416 verification never streams"
    );
}

#[test]
fn http_416_with_complete_partial_and_wrong_digest_fails_without_overwriting_old_target() {
    let body = body_of(6000);
    let wrong_digest = sha256_hex(b"different-resource");
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply(Some("\"v1\"")));
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let (task_id, target) = paused_download(
        &harness,
        &server,
        dir.path(),
        &server.url("/corrupt.bin"),
        "corrupt.bin",
        true,
    );
    seed_partial(
        &harness,
        &task_id,
        6000,
        &body,
        Some(&wrong_digest),
        Some("\"v1\""),
        None,
    );
    server.set_default(Reply::resource());
    harness.manager.resume(&task_id).unwrap();
    let failed = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Failed);
    let error = failed.error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::IntegrityFailed);
    assert_eq!(error.detail_id.as_deref(), Some("checksum-mismatch"));
    assert!(failed.can_retry);
    assert!(failed.can_cleanup);
    assert_eq!(
        failed.actual_sha256.as_deref(),
        Some(sha256_hex(&body).as_str())
    );
    assert_eq!(
        failed.expected_sha256.as_deref(),
        Some(wrong_digest.as_str())
    );
    assert_eq!(
        std::fs::read(&target).unwrap(),
        b"old-target",
        "old target is never overwritten"
    );
    let partial = publish::partial_path_for(dir.path().canonicalize().unwrap().as_path(), &task_id);
    assert_eq!(
        std::fs::read(&partial).unwrap(),
        body,
        "partial kept for cleanup/retry"
    );
}

#[test]
fn http_416_without_digest_requires_restart_and_retry_redownloads_from_zero() {
    let body = body_of(6000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply(Some("\"v1\"")));
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let (task_id, target) = paused_download(
        &harness,
        &server,
        dir.path(),
        &server.url("/noverify.bin"),
        "noverify.bin",
        false,
    );
    seed_partial(&harness, &task_id, 6000, &body, None, Some("\"v1\""), None);
    server.set_default(Reply::resource());
    harness.manager.resume(&task_id).unwrap();
    let restart =
        harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::RestartRequired);
    let error = restart.error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::IntegrityFailed);
    assert_eq!(error.detail_id.as_deref(), Some("digest-unavailable"));
    assert_eq!(
        restart.restart_reason.as_deref(),
        Some("digest-unavailable")
    );
    assert!(restart.can_retry);
    assert!(restart.can_cleanup);
    assert!(!target.exists());
    assert_eq!(server.request_count(), 2);

    // Explicit retry discards the unverifiable partial and re-downloads.
    harness.clear_events();
    harness.manager.retry(&task_id).unwrap();
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert_eq!(task.expected_sha256, None);
    assert_eq!(task.checksum_kind.as_deref(), Some("none"));
    assert_eq!(
        task.actual_sha256.as_deref(),
        Some(sha256_hex(&body).as_str())
    );
    assert!(
        task.restarted,
        "an explicit whole-file retry keeps the restart hint"
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    assert!(
        requests[2].header("range").is_none(),
        "restart retry sends no Range"
    );
}

#[test]
fn http_416_after_resource_shrank_requires_restart_then_redownloads_new_length() {
    let body = body_of(8000);
    let server = TestServer::start(body.clone());
    server.set_default(slow_reply(Some("\"v1\"")));
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let (task_id, target) = paused_download(
        &harness,
        &server,
        dir.path(),
        &server.url("/shrank.bin"),
        "shrank.bin",
        true,
    );
    seed_partial(
        &harness,
        &task_id,
        8000,
        &body[..3000],
        None,
        Some("\"v1\""),
        Some("application/octet-stream"),
    );
    // The resource shrank to 2000 bytes; the recorded total is still 8000.
    let smaller = body[..2000].to_vec();
    server.set_body(smaller.clone());
    server.set_default(Reply::resource());
    harness.manager.resume(&task_id).unwrap();
    let restart =
        harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::RestartRequired);
    let error = restart.error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::SourceChanged);
    assert_eq!(error.detail_id.as_deref(), Some("range-total-mismatch"));
    assert_eq!(std::fs::read(&target).unwrap(), b"old-target");
    let partial = publish::partial_path_for(dir.path().canonicalize().unwrap().as_path(), &task_id);
    assert_eq!(std::fs::read(&partial).unwrap(), body[..3000]);

    // Explicit restart re-records the new total from the fresh 200 response.
    harness.manager.retry(&task_id).unwrap();
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), smaller);
    assert_eq!(task.total_bytes, Some(2000));
    assert_eq!(
        task.actual_sha256.as_deref(),
        Some(sha256_hex(&smaller).as_str())
    );
    assert_eq!(task.expected_sha256, None);
    assert!(task.restarted, "explicit restart re-records a new length");
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    assert!(requests[2].header("range").is_none());
}
