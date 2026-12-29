use super::super::super::tests::{Fixture, fixture};
use super::super::tests::{bound, durable, plan, public, sample, start};
use super::*;
use crate::orchestration::pr_poll::Baseline;
use reqwest::header::{CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, HeaderMap};

fn check() -> Value {
    json!({"id":100,"name":"Tests","status":"completed","head_sha":"a".repeat(40),"conclusion":"failure",
        "app":{"slug":"github-actions"},"details_url":"https://github.com/org/repo/actions/runs/204/job/305"})
}

fn job() -> Value {
    json!({"id":305,"run_id":204,"status":"completed","conclusion":"failure","head_sha":"a".repeat(40),
       "url":"https://api.github.com/repos/org/repo/actions/jobs/305",
       "check_run_url":"https://api.github.com/repos/org/repo/check-runs/100"})
}

fn setup(f: &Fixture) -> (String, Arc<Route>) {
    let (t, id, route) = plan(f);
    let work = start(f, &t, &id, &route);
    let rows = [check()];
    let mut summary =
        Summary::project(&f.watch.head, "hash".into(), &rows, &[], 0, 0, None).unwrap();
    assert!(summary.job("100").is_none());
    summary.bind_jobs(&t.repo_id, &rows);
    let data = Baseline {
        checks: Some("hash".into()),
        snapshot: Some(summary),
        ..Default::default()
    };
    let result = work
        .finish(
            &f.owner,
            route.clone(),
            PrPollSnapshot {
                checks_pending: false,
                ..sample()
            },
            data,
        )
        .unwrap();
    assert_eq!(
        result["page"]["report"]["checks"][0]["job"],
        json!({"runId":"204","jobId":"305"})
    );
    assert!(!result.to_string().contains("https://"));
    (id, route)
}

use crate::orchestration::automation_rt::PrPollSnapshot;

fn grant(f: &Fixture, id: &str) -> String {
    let response = f
        .owner
        .pr_reports
        .1
        .log_review(
            &f.owner,
            &bound(f),
            id,
            f.owner.vault_epoch(),
            "100",
            &public(),
        )
        .unwrap();
    assert_eq!(response["status"], "logReview");
    assert_eq!(response["ticket"], id);
    assert_eq!(response["maxBytes"], tail::LIMIT);
    assert_eq!(response["authenticated"], false);
    assert_eq!(response["route"], json!({"mode":"direct"}));
    assert_eq!(response.as_object().unwrap().len(), 11);
    response["review"].as_str().unwrap().into()
}

fn begin<'a>(f: &'a Fixture, id: &str, review: &str) -> Result<Reading<'a>> {
    f.owner.pr_reports.1.log_begin(
        &f.owner,
        &bound(f),
        id,
        f.owner.vault_epoch(),
        review,
        &public(),
    )
}

fn extract(s: &str) -> Value {
    let slice = tail::Slice {
        start: 0,
        size: s.len(),
        total: s.len() as u64,
    };
    tail::extract(&slice, s.as_bytes(), Some("fixture-key")).unwrap()
}

#[test]
fn r456_accept_only_exact_completed_actions_jobs_on_the_reviewed_repository() {
    assert!(descriptor("org/repo", &check()).is_some());
    assert!(descriptor("other/repo", &check()).is_none());
    for (key, value) in [
        ("app", json!({"slug":"custom-app"})),
        ("status", json!("running")),
        ("conclusion", json!("success")),
        (
            "details_url",
            json!("https://github.com/org/repo/actions/runs/204/job/305?other=1"),
        ),
        (
            "details_url",
            json!("https://github.com/org/repo/actions/runs/204/job/0305"),
        ),
        (
            "details_url",
            json!("https://github.com.example.test/org/repo/actions/runs/204/job/305"),
        ),
        (
            "details_url",
            json!("https://github.com/org/repo/actions/runs/204/job/0"),
        ),
        (
            "details_url",
            json!("https://github.com/org/repo/actions/runs/204/job/305/../400"),
        ),
    ] {
        let mut row = check();
        row[key] = value;
        assert!(descriptor("org/repo", &row).is_none());
    }
}

#[test]
fn r456_job_identifiers_and_verified_check_run_must_match_the_pr_head() {
    let f = fixture();
    let (id, _) = setup(&f);
    let review = grant(&f, &id);
    let work = begin(&f, &id, &review).unwrap();
    let matches = |object: &Value| work.approval.job_matches(&work.active.binding, object);
    assert!(matches(&job()));
    for (key, value) in [
        ("id", json!(306)),
        ("run_id", json!(205)),
        ("head_sha", json!("b".repeat(40))),
        (
            "check_run_url",
            json!("https://api.github.com/repos/org/repo/check-runs/101"),
        ),
        (
            "url",
            json!("https://api.github.com/repos/other/repo/actions/jobs/305"),
        ),
        ("status", json!("queued")),
        ("conclusion", json!("success")),
    ] {
        let mut row = job();
        row[key] = value;
        assert!(!matches(&row));
    }
}

#[test]
fn r456_log_storage_uses_only_bound_https_destinations_without_credentials_or_redirect_chains() {
    for safe in [
        "https://fixture.blob.core.windows.net/archive/log?sig=public",
        "https://results-receiver.actions.githubusercontent.com/path?lease=fixture",
    ] {
        assert!(source::link(safe, None).is_ok());
    }
    for bad in [
        "http://fixture.blob.core.windows.net/log?s=x",
        "https://example.invalid/log?s=x",
        "https://fixture.blob.core.windows.net.proxy.invalid/log?s=x",
        "https://fixture.blob.core.windows.net:4443/log?s=x",
        "https://nested.x.blob.core.windows.net/log?s=x",
        "https://127.0.0.1/log?s=x",
        "https://fixture.blob.core.windows.net/log?s=x#fragment",
        "https://user@fixture.blob.core.windows.net/log?s=x",
        "https://fixture.blob.core.windows.net/log",
        "https://fixture.blob.core.windows.net/log?copy=private-value",
    ] {
        assert!(source::link(bad, Some("private-value")).is_err());
    }
}

#[test]
fn r456_tail_requires_exact_final_range_identity_and_lengths() {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_RANGE, "bytes 2-131073/131074".parse().unwrap());
    let valid = tail::span(206, &headers).unwrap();
    assert_eq!((valid.start, valid.size, valid.total), (2, 131072, 131074));
    for range in [
        "bytes 2-131072/131074",
        "bytes 0-131073/131074",
        "bytes 3-131073/131074",
        "bytes 0-7/*",
        "bytes 0-1/02",
        "items 0-1/2",
    ] {
        headers.insert(CONTENT_RANGE, range.parse().unwrap());
        assert!(tail::span(206, &headers).is_err());
    }
    headers.insert(CONTENT_RANGE, "bytes 0-1/2".parse().unwrap());
    headers.insert(CONTENT_LENGTH, "3".parse().unwrap());
    assert!(tail::span(206, &headers).is_err());
    headers.insert(CONTENT_LENGTH, "2".parse().unwrap());
    assert!(tail::span(206, &headers).is_ok());
    assert!(tail::span(200, &headers).is_err());
    headers.append(CONTENT_RANGE, "bytes 0-1/2".parse().unwrap());
    assert!(tail::span(206, &headers).is_err());
    headers.remove(CONTENT_RANGE);
    assert!(tail::span(200, &headers).is_ok());
    for code in [206, 302, 416, 403] {
        assert!(tail::span(code, &headers).is_err());
    }
    headers.insert(CONTENT_ENCODING, "gzip".parse().unwrap());
    assert!(tail::span(200, &headers).is_err());
    headers.remove(CONTENT_ENCODING);
    headers.insert(CONTENT_TYPE, "text/html".parse().unwrap());
    assert!(tail::span(200, &headers).is_err());
    headers.remove(CONTENT_TYPE);
    headers.insert(CONTENT_LENGTH, "131073".parse().unwrap());
    assert!(tail::span(200, &headers).is_err());
    headers.remove(CONTENT_LENGTH);
    assert!(tail::span(200, &headers).is_err());
}

#[test]
fn r456_partial_line_binary_short_reads_and_hidden_material_never_enter_the_diagnostic_view() {
    let bytes = b"\xff##[error]discarded\nerror: safe line\r\n";
    let slice = tail::Slice {
        start: 301,
        size: bytes.len(),
        total: 301 + bytes.len() as u64,
    };
    let output = tail::extract(&slice, bytes, None).unwrap();
    assert_eq!(
        output["rows"],
        json!([{"fromEnd":1,"level":"error","text":"safe line"}])
    );
    assert!(!output.to_string().contains("discarded"));
    assert!(tail::extract(&slice, &bytes[1..], None).is_err());
    for raw in [b"\xff\n".as_slice(), b"a\0b".as_slice()] {
        let full = tail::Slice {
            start: 0,
            size: raw.len(),
            total: raw.len() as u64,
        };
        assert!(tail::extract(&full, raw, None).is_err());
    }
    let s = extract(
        "normal log\nerror: fixture-key\nerror: token=secret\nerror: https://unsafe\nwarning: <html>\n##[error]C:\\private\nerror: @person\n##[error]Build failed",
    );
    assert_eq!(s["withheld"], 6);
    assert_eq!(
        s["rows"],
        json!([{"fromEnd":1,"level":"error","text":"Build failed"}])
    );
}

#[test]
fn r456_only_the_last_eight_safe_error_or_warning_lines_are_returned() {
    let mut log = String::new();
    for i in 1..=10 {
        log.push_str(&format!("2025-02-01T12:12:12Z ##[error]Build failed {i}\n"));
    }
    log.push_str("##[warning]Repair the test\nordinary output");
    let result = extract(&log);
    assert_eq!(result["rows"].as_array().unwrap().len(), 8);
    assert_eq!(
        result["rows"][0],
        json!({"level":"warning","text":"Repair the test","fromEnd":2})
    );
    assert_eq!(result["rows"][1]["text"], "Build failed 10");
    assert_eq!(result["omitted"], 3);
    assert_eq!(result["received"], log.len());
    assert_eq!(result["partial"], false);
    assert_eq!(extract("normal output")["rows"], json!([]));
}

#[test]
fn r456_cancelled_replaced_and_cross_task_approvals_cannot_read_the_job() {
    let f = fixture();
    let (id, _) = setup(&f);
    let engine = &f.owner.pr_reports.1;
    let mut other = bound(&f);
    other.task_id = "other".into();
    let epoch = f.owner.vault_epoch();
    assert!(
        engine
            .log_review(&f.owner, &other, &id, epoch, "100", &public())
            .is_err()
    );
    assert!(
        engine
            .log_review(&f.owner, &bound(&f), &id, epoch, "101", &public())
            .is_err()
    );
    let old = grant(&f, &id);
    let current = grant(&f, &id);
    assert!(begin(&f, &id, &old).is_err());
    assert!(
        engine
            .log_dismiss(&f.owner, &other, &id, epoch, &current)
            .is_err()
    );
    engine
        .log_dismiss(&f.owner, &bound(&f), &id, epoch, &current)
        .unwrap();
    assert!(begin(&f, &id, &current).is_err());
    let changed = grant(&f, &id);
    f.sql("UPDATE pr_watches SET updated_at_ms=updated_at_ms+1");
    assert!(begin(&f, &id, &changed).is_err());
}

#[test]
fn r456_progress_is_owner_bound_monotonic_and_stop_fences_late_bytes() {
    let f = fixture();
    let (id, route) = setup(&f);
    let engine = &f.owner.pr_reports.1;
    let review = grant(&f, &id);
    let epoch = f.owner.vault_epoch();
    let mut work = begin(&f, &id, &review).unwrap();
    assert!(begin(&f, &id, &review).is_err());
    let read = |s: &str| engine.log_progress(&f.owner, &bound(&f), &id, epoch, s);
    assert_eq!(read(&review).unwrap()["received"], 0);
    assert!(read("stale").is_err());
    work.progress.change("receiving", 5, Some(10)).unwrap();
    assert_eq!(read(&review).unwrap()["total"], 10);
    assert!(work.progress.change("receiving", 4, Some(10)).is_err());
    assert!(work.progress.change("receiving", 6, Some(11)).is_err());
    work.progress.change("verifying", 10, Some(10)).unwrap();
    engine.stop(&f.owner, &bound(&f), &id, epoch).unwrap();
    assert!(matches!(
        work.active.stop.try_recv(),
        Err(oneshot::error::TryRecvError::Closed)
    ));
    assert!(
        work.publish(&f.owner, &route, extract("FAIL error"))
            .is_err()
    );
    assert!(read(&review).is_err());
}

#[test]
fn r456_log_projection_never_replaces_a_watch_or_enters_the_shared_pr_observation() {
    let f = fixture();
    f.publish(1);
    let original = f.read();
    let state = durable(&f);
    let (id, route) = setup(&f);
    let review = grant(&f, &id);
    let mut work = begin(&f, &id, &review).unwrap();
    let text = "error: sample failure";
    work.progress
        .change("verifying", text.len(), Some(text.len()))
        .unwrap();
    let value = work.publish(&f.owner, &route, extract(text)).unwrap();
    assert_eq!(value["tail"]["rows"][0]["text"], "sample failure");
    assert_eq!(value["ticket"], id);
    assert_eq!(value["review"], review);
    assert!(begin(&f, &id, &review).is_err());
    assert_eq!(f.read(), original);
    assert_eq!(durable(&f), state);
    assert_ne!(grant(&f, &id), review);
}

#[test]
fn r456_vault_transition_revokes_the_exact_in_flight_log_and_all_content() {
    let f = fixture();
    let (id, route) = setup(&f);
    let review = grant(&f, &id);
    let mut work = begin(&f, &id, &review).unwrap();
    f.owner.on_vault_locked(now_ms()).unwrap();
    f.owner.on_vault_unlocked();
    assert!(matches!(
        work.active.stop.try_recv(),
        Err(oneshot::error::TryRecvError::Closed)
    ));
    assert!(
        work.publish(&f.owner, &route, extract("FAIL never"))
            .is_err()
    );
    assert!(f.owner.pr_reports.1.session.lock().unwrap().is_none());
}

#[tokio::test]
#[ignore = "Hosted HTTP range, redirect target, stale job and in-flight cancellation"]
async fn orchestration_native_actions_tail_requires_matching_job_before_and_after_a_bounded_read() {
    use axum::{Json, Router, http::StatusCode, routing::get};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let f = fixture();
    f.publish(1);
    let before = durable(&f);
    let hits = Arc::new(AtomicUsize::new(0));
    let phase = Arc::new(AtomicUsize::new(0));
    let jobs = Arc::new(AtomicUsize::new(0));
    let attempts = hits.clone();
    let slow = phase.clone();
    let replaced = phase.clone();
    let observations = jobs.clone();
    let app = Router::new()
        .route(
            "/repos/org/repo/pulls/9",
            get(|| async {
                Json(
                    json!({"number":9,"state":"open","merged":false,"head":{"sha":"a".repeat(40)}}),
                )
            }),
        )
        .route(
            "/repos/org/repo/actions/jobs/305",
            get(move || {
                let changed = replaced.load(Ordering::SeqCst) == 1
                    && observations.fetch_add(1, Ordering::SeqCst) > 0;
                async move {
                    let mut result = job();
                    if changed {
                        result["head_sha"] = json!("b".repeat(40));
                    }
                    Json(result)
                }
            }),
        )
        .route(
            "/repos/org/repo/actions/jobs/305/logs",
            get(|| async {
                (
                    StatusCode::FOUND,
                    [(
                        "location",
                        "https://fixture.blob.core.windows.net/log?signed=fixture",
                    )],
                )
            }),
        )
        .route(
            "/fixture-log",
            get(move |headers: axum::http::HeaderMap| {
                let wait = slow.load(Ordering::SeqCst) == 2;
                let valid = headers.get("range").is_some_and(|v| v == "bytes=-131072")
                    && headers
                        .get("accept-encoding")
                        .is_some_and(|v| v == "identity")
                    && !headers.contains_key("authorization")
                    && !headers.contains_key("cookie");
                attempts.fetch_add(1, Ordering::SeqCst);
                async move {
                    if wait {
                        tokio::time::sleep(Duration::from_secs(8)).await;
                    }
                    let s = "unrelated text\nerror: token=abc\n##[error]Compile failed\n";
                    (
                        if valid {
                            StatusCode::PARTIAL_CONTENT
                        } else {
                            StatusCode::FORBIDDEN
                        },
                        [(
                            "content-range",
                            format!("bytes 0-{}/{}", s.len() - 1, s.len()),
                        )],
                        s,
                    )
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    for n in 0..=2 {
        phase.store(n, Ordering::SeqCst);
        let (id, route) = setup(&f);
        let review = grant(&f, &id);
        let mut work = begin(&f, &id, &review).unwrap();
        let read = work.receive(&f.owner, &route, public(), Some((&client, &base)));
        if n == 0 {
            let body = read.await.unwrap();
            assert_eq!(body["tail"]["rows"][0]["text"], "Compile failed");
            assert_eq!(body["tail"]["withheld"], 1);
            assert!(!body.to_string().contains("unrelated"));
            assert!(!body.to_string().contains("signed=fixture"));
        } else if n == 1 {
            assert!(read.await.is_err());
            assert_eq!(jobs.load(Ordering::SeqCst), 2);
        } else {
            let cancel = async {
                while hits.load(Ordering::SeqCst) < 3 {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                f.owner
                    .pr_reports
                    .1
                    .stop(&f.owner, &bound(&f), &id, f.owner.vault_epoch())
                    .unwrap();
            };
            tokio::time::timeout(Duration::from_secs(3), async {
                let (result, ()) = tokio::join!(read, cancel);
                assert!(result.is_err());
            })
            .await
            .unwrap();
        }
        assert_eq!(hits.load(Ordering::SeqCst), n + 1);
        assert_eq!(before, durable(&f));
    }
    server.abort();
    let _ = server.await;
}
