//! Egress routing: direct mode bypasses env proxies, explicit proxies are
//! really used, failures never fall back to direct, and route changes are
//! reported on resume.

use super::support::*;
use crate::browser::model::{BrowserError, DownloadState as State, ErrorCode};
use std::time::Duration;

fn slow_reply() -> Reply {
    Reply::resource_with(ResourceOptions {
        chunk_size: 1024,
        chunk_delay_ms: 80,
        ..Default::default()
    })
}

/// Sets system proxy env vars for the duration of one test and always restores
/// them. All managed clients disable environment proxies explicitly.
struct EnvProxyGuard {
    keys: Vec<&'static str>,
}

impl EnvProxyGuard {
    fn set(proxy_url: &str) -> Self {
        let keys = ["http_proxy", "HTTP_PROXY", "all_proxy", "ALL_PROXY"];
        for key in keys {
            // SAFETY: scoped to this single-threaded test body; the managed
            // client under test ignores environment proxies via `.no_proxy()`.
            unsafe { std::env::set_var(key, proxy_url) };
        }
        Self {
            keys: keys.to_vec(),
        }
    }
}

impl Drop for EnvProxyGuard {
    fn drop(&mut self) {
        for key in &self.keys {
            // SAFETY: restores the environment changed by `EnvProxyGuard::set`.
            unsafe { std::env::remove_var(key) };
        }
    }
}

#[test]
fn direct_route_ignores_environment_proxies() {
    let proxy = TestServer::start(b"proxy-body".to_vec());
    let origin_body = body_of(1200);
    let origin = TestServer::start(origin_body.clone());
    let _guard = EnvProxyGuard::set(&proxy.base_url());
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let (task_id, target) = harness.start(&origin.url("/direct.bin"), dir.path(), "direct.bin");
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), origin_body);
    assert_eq!(task.route, "direct");
    assert_eq!(
        task.actual_sha256.as_deref(),
        Some(sha256_hex(&origin_body).as_str())
    );
    assert_eq!(
        origin.request_count(),
        1,
        "direct mode must reach the origin"
    );
    assert_eq!(
        proxy.request_count(),
        0,
        "environment proxy must be bypassed"
    );
}

#[test]
fn explicit_proxy_is_used_and_origin_is_never_contacted() {
    let origin = TestServer::start(b"origin-body-must-not-be-used".to_vec());
    let proxy_body = body_of(1500);
    let proxy = TestServer::start(proxy_body.clone());
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let route = http_proxy_route(proxy.port());
    harness.set_route(route.clone());
    let url = origin.url("/via-proxy.bin?token=abc");
    let (task_id, target) = harness.start(&url, dir.path(), "via-proxy.bin");
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), proxy_body);
    assert_eq!(task.route, route.label);
    assert_eq!(
        origin.request_count(),
        0,
        "origin must not be contacted directly"
    );
    assert_eq!(proxy.request_count(), 1);
    let proxied = &proxy.requests()[0];
    assert_eq!(proxied.method, "GET");
    assert_eq!(
        proxied.target, url,
        "HTTP proxy receives the absolute request target"
    );
    assert_eq!(
        proxied.header("host"),
        Some(origin.base_url().trim_start_matches("http://"))
    );
}

#[test]
fn unavailable_proxy_fails_proxy_failed_without_direct_fallback_and_retry_uses_new_route() {
    let dead_port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let origin_body = body_of(2000);
    let origin = TestServer::start(origin_body.clone());
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    harness.set_route(http_proxy_route(dead_port));
    let (task_id, target) = harness.start(&origin.url("/proxied.bin"), dir.path(), "proxied.bin");
    let failed = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Failed);
    let error = failed.error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    assert!(error.retryable);
    assert!(failed.can_retry);
    assert!(!target.exists());
    assert_eq!(
        origin.request_count(),
        0,
        "no silent direct fallback on proxy failure"
    );

    harness.set_route(direct_route());
    harness.manager.retry(&task_id).unwrap();
    let change = harness
        .manager
        .snapshot()
        .2
        .into_iter()
        .find(|x| x.kind == "route")
        .expect("leaving a proxy requires explicit consent");
    assert_eq!(origin.request_count(), 0);
    harness
        .manager
        .answer(&change.decision_id, "use-route")
        .unwrap();
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), origin_body);
    assert_eq!(task.route, "direct");
    assert_eq!(origin.request_count(), 1);
}

#[test]
fn route_resolution_failure_is_proxy_failed_and_never_falls_back() {
    let origin_body = body_of(800);
    let origin = TestServer::start(origin_body.clone());
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    harness
        .set_route_error(BrowserError::new(ErrorCode::ProxyFailed, true).detail("vault-password"));
    let (task_id, target) = harness.start(&origin.url("/gated.bin"), dir.path(), "gated.bin");
    let failed = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Failed);
    let error = failed.error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    assert_eq!(error.detail_id.as_deref(), Some("vault-password"));
    assert!(failed.can_retry);
    assert!(!target.exists());
    assert_eq!(origin.request_count(), 0);

    harness.set_route(direct_route());
    harness.manager.retry(&task_id).unwrap();
    harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), origin_body);
    assert_eq!(origin.request_count(), 1);
}

#[test]
fn resume_after_route_change_uses_the_current_route_and_marks_route_changed() {
    let body = body_of(12_000);
    let origin = TestServer::start(body.clone());
    origin.set_default(slow_reply());
    let proxy = TestServer::start(body.clone());
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let (task_id, target) = harness.start(&origin.url("/switch.bin"), dir.path(), "switch.bin");
    harness.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 2048
    });
    harness.manager.pause(&task_id).unwrap();
    let paused = harness.task(&task_id).unwrap();
    assert!(!paused.route_changed);
    let paused_len = paused.received_bytes;
    assert_eq!(origin.request_count(), 1);
    assert_eq!(proxy.request_count(), 0);

    harness.clear_events();
    let route = http_proxy_route(proxy.port());
    harness.set_route(route.clone());
    harness.manager.resume(&task_id).unwrap();
    let decision = harness
        .manager
        .snapshot()
        .2
        .into_iter()
        .find(|d| d.kind == "route")
        .expect("route approval");
    assert_eq!(decision.task_id.as_deref(), Some(task_id.as_str()));
    assert_eq!(
        proxy.request_count(),
        0,
        "no bytes are requested on an unapproved route"
    );
    harness
        .manager
        .answer(&decision.decision_id, "use-route")
        .unwrap();
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert!(task.route_changed, "route version changed across resume");
    assert_eq!(task.route, route.label);
    assert_eq!(
        origin.request_count(),
        1,
        "old route not reused for the resume"
    );
    assert_eq!(
        proxy.request_count(),
        1,
        "resume uses the current explicit proxy"
    );
    let proxied = &proxy.requests()[0];
    assert_eq!(
        proxied.header("range"),
        Some(format!("bytes={paused_len}-").as_str())
    );
    assert_eq!(proxied.header("if-range"), Some("\"v1\""));
    assert!(
        harness
            .events()
            .iter()
            .filter_map(|(delta, _)| delta.task.clone())
            .any(|task| task.route_changed && task.route == route.label)
    );
}

#[test]
fn on_network_changed_pauses_active_tasks_marks_route_changed_and_never_auto_resumes() {
    let body = body_of(12_000);
    let origin = TestServer::start(body.clone());
    origin.set_default(slow_reply());
    let proxy = TestServer::start(body.clone());
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let (task_id, target) = harness.start(&origin.url("/network.bin"), dir.path(), "network.bin");
    harness.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 2048
    });
    harness.clear_events();
    harness.manager.on_network_changed().unwrap();
    let paused = harness.task(&task_id).unwrap();
    assert_eq!(paused.state, State::Paused);
    assert!(paused.route_changed, "network change marks paused tasks");
    assert!(paused.can_resume);
    let paused_len = paused.received_bytes;
    let requests_after_pause = origin.request_count();
    std::thread::sleep(Duration::from_millis(150));
    let still = harness.task(&task_id).unwrap();
    assert_eq!(
        still.state,
        State::Paused,
        "network change never auto-resumes"
    );
    assert_eq!(origin.request_count(), requests_after_pause);
    assert_eq!(proxy.request_count(), 0);
    assert!(
        harness
            .events()
            .iter()
            .filter_map(|(delta, _)| delta.task.clone())
            .any(|task| task.route_changed)
    );

    harness.set_route(http_proxy_route(proxy.port()));
    harness.manager.resume(&task_id).unwrap();
    let decision = harness
        .manager
        .snapshot()
        .2
        .into_iter()
        .find(|d| d.kind == "route")
        .expect("route approval");
    assert_eq!(decision.task_id.as_deref(), Some(task_id.as_str()));
    assert_eq!(
        proxy.request_count(),
        0,
        "no bytes are requested on an unapproved route"
    );
    harness
        .manager
        .answer(&decision.decision_id, "use-route")
        .unwrap();
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(std::fs::read(&target).unwrap(), body);
    assert!(task.route_changed);
    assert_eq!(proxy.request_count(), 1);
    assert_eq!(origin.request_count(), requests_after_pause);
    assert_eq!(
        proxy.requests()[0].header("range"),
        Some(format!("bytes={paused_len}-").as_str())
    );
}

#[test]
fn on_network_changed_marks_already_paused_tasks_route_changed() {
    let body = body_of(12_000);
    let origin = TestServer::start(body.clone());
    origin.set_default(slow_reply());
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let (task_id, _) = harness.start(&origin.url("/paused.bin"), dir.path(), "paused.bin");
    harness.wait_for_sync(&task_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 2048
    });
    harness.manager.pause(&task_id).unwrap();
    assert!(!harness.task(&task_id).unwrap().route_changed);
    harness.clear_events();
    harness.manager.on_network_changed().unwrap();
    let paused = harness.task(&task_id).unwrap();
    assert_eq!(paused.state, State::Paused);
    assert!(paused.route_changed);
    assert!(
        harness
            .events()
            .iter()
            .filter_map(|(delta, _)| delta.task.clone())
            .any(|task| task.state == State::Paused && task.route_changed)
    );
    assert_eq!(origin.request_count(), 1);
}
