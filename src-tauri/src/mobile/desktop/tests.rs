use super::*;
use crate::mobile::{Core, service_tests::Fixture};
use image::RgbaImage;

#[test]
fn desktop_policy_defaults_off_and_persists_explicitly() {
    let dir = tempfile::tempdir().unwrap();
    let policy = DesktopState::default();
    assert!(!policy.screen_allowed());
    policy.ensure_loaded(dir.path());
    assert!(!policy.screen_allowed());

    policy.set_screen_allowed(dir.path(), true).unwrap();
    assert!(policy.screen_allowed());

    let reloaded = DesktopState::default();
    reloaded.ensure_loaded(dir.path());
    assert!(reloaded.screen_allowed());

    reloaded.set_screen_allowed(dir.path(), false).unwrap();
    assert!(!reloaded.screen_allowed());
}

#[tokio::test]
async fn retired_browser_returns_gone_without_opening_even_with_screen_enabled() {
    use serde_json::{Value, json};

    let fixture = Fixture::new().await;
    let mobile = &fixture.state.legacy.mobile;
    let driver = Arc::new(MockDesktopDriver::new());
    mobile.desktop.set_test_driver(Some(driver.clone()));
    mobile.desktop_available.store(true, Ordering::Relaxed);
    let (_, token) = fixture.pair().await;
    let url = format!("{}/api/v1/desktop/browser", fixture.endpoint);
    let post = || {
        fixture
            .client
            .post(&url)
            .header("Origin", "https://mobile.example")
    };
    let anonymous = post().body("not json").send().await.unwrap();
    assert_eq!(anonymous.status(), 401);
    assert_eq!(
        anonymous.json::<Value>().await.unwrap(),
        json!({"error": "unauthorized"})
    );
    let forbidden = fixture
        .client
        .post(&url)
        .header("Origin", "https://unpaired.invalid")
        .bearer_auth(&token)
        .body("not json")
        .send()
        .await
        .unwrap();
    assert_eq!(forbidden.status(), 403);
    assert_eq!(
        forbidden.json::<Value>().await.unwrap(),
        json!({"error": "origin_denied"})
    );

    let data = mobile.profile_data.lock().unwrap().clone().unwrap();
    for allowed in [false, true, false] {
        mobile.desktop.set_screen_allowed(&data, allowed).unwrap();
        let before = fixture.get(&token, "/desktop/windows").await;
        for address in [
            "example.com/path",
            "127.0.0.1:8080/page",
            "  http://localhost:3000/a?b=1 ",
            "127.0.0.1:4321/demo",
            "http://localhost:1980/",
            "",
            "   ",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,hi",
            "tauri://localhost",
            "ftp://example.com",
            "https://user:pass@example.com",
            "http://bad url.com",
            "https://example.com/?private=sentinel",
        ] {
            let response = post()
                .bearer_auth(&token)
                .json(&json!({"url": address}))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 410, "{address:?}");
            assert_eq!(
                response.json::<Value>().await.unwrap(),
                json!({"error":"desktop_browser_unsupported"})
            );
        }
        for body in ["", "{", "oops", "{}"] {
            let response = post().bearer_auth(&token).body(body).send().await.unwrap();
            assert_eq!(response.status(), 410);
            assert_eq!(
                response.json::<Value>().await.unwrap(),
                json!({"error":"desktop_browser_unsupported"})
            );
        }
        assert_eq!(fixture.get(&token, "/desktop/windows").await, before);
        assert_eq!(mobile.desktop.screen_allowed(), allowed);
        assert!(driver.sent_inputs.lock().unwrap().is_empty());
        assert!(!data.join("browser/remote-sessions").exists());
    }
    fixture.finish().await;
}

#[test]
fn window_input_validation_and_resolution_enforce_bounds() {
    assert_eq!(
        validate_window_input(&WindowInputRequest::default()).unwrap_err(),
        "empty_window_input"
    );
    assert_eq!(
        validate_window_input(&WindowInputRequest {
            text: "x".repeat(4097),
            ..Default::default()
        })
        .unwrap_err(),
        "input_too_large"
    );
    assert_eq!(
        validate_window_input(&WindowInputRequest {
            key: Some("not_a_key".into()),
            ..Default::default()
        })
        .unwrap_err(),
        "invalid_window_key"
    );
    assert!(
        validate_window_input(&WindowInputRequest {
            key: Some("ctrl-c".into()),
            ..Default::default()
        })
        .unwrap()
        .is_some()
    );

    let list = vec![
        DesktopWindow {
            id: "tauri:mobile-remote-browser".into(),
            title: "Taomni Browser - https://example.com".into(),
            app_name: "Taomni".into(),
            pid: 1,
            x: 0,
            y: 0,
            width: 800,
            height: 600,
            minimized: false,
            focused: true,
            kind: "tauri".into(),
        },
        DesktopWindow {
            id: "win:42".into(),
            title: "Notes Editor".into(),
            app_name: "Notes".into(),
            pid: 2,
            x: 10,
            y: 10,
            width: 400,
            height: 300,
            minimized: false,
            focused: false,
            kind: "desktop".into(),
        },
    ];
    for selector in [
        "tauri:mobile-remote-browser",
        "mobile-remote-browser",
        "MOBILE-REMOTE-BROWSER",
    ] {
        assert_eq!(
            resolve_window(&list, selector).unwrap_err(),
            "window_not_found"
        );
    }
    let mut duplicate = list[0].clone();
    duplicate.id = "win:655".into();
    duplicate.kind = "desktop".into();
    let mut same_title = duplicate.clone();
    same_title.id = "win:656".into();
    same_title.pid += 1;
    let items = windows::ordinary_windows(vec![
        list[0].clone(),
        duplicate,
        same_title.clone(),
        list[1].clone(),
    ]);
    assert_eq!(items, [same_title, list[1].clone()]);
    let mut renamed = list[1].clone();
    renamed.title = "Old win:13 and tauri:closed".into();
    for stale in ["win:13", "tauri:closed"] {
        assert_eq!(
            resolve_window(std::slice::from_ref(&renamed), stale).unwrap_err(),
            "window_not_found"
        );
    }
    assert_eq!(resolve_window(&list, "win:42").unwrap().id, "win:42");
    assert_eq!(resolve_window(&list, "42").unwrap().id, "win:42");
    let mut ordinary = list[0].clone();
    ordinary.id = "tauri:main".into();
    ordinary.title = "Taomni QA".into();
    let visible = windows::ordinary_windows(vec![ordinary, list[1].clone()]);
    assert_eq!(resolve_window(&visible, "2").unwrap().id, "win:42");
    assert_eq!(resolve_window(&list, "1").unwrap().id, "win:42");
    assert_eq!(
        resolve_window(&list, "Taomni").unwrap_err(),
        "window_not_found"
    );
    assert_eq!(resolve_window(&list, "Notes").unwrap().id, "win:42");
    assert_eq!(
        resolve_window(&list, "missing").unwrap_err(),
        "window_not_found"
    );
}

#[test]
fn screen_png_encoder_preserves_header_and_bounds_large_captures() {
    let img = RgbaImage::from_pixel(2400, 1200, image::Rgba([20, 40, 80, 255]));
    let (png, width, height, screen_w, screen_h) = capture::encode_screen_png(img).unwrap();
    assert_eq!((screen_w, screen_h), (2400, 1200));
    assert!(width <= 1600 && height <= 1000);
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
}

#[tokio::test]
async fn headless_runtime_blocks_screen_without_opt_in_then_reports_desktop_required() {
    let f = Fixture::new().await;
    let core = Core::Headless(f.state.clone());
    assert_eq!(
        capture_screen(&core, None).await.unwrap_err(),
        "screen_capture_disabled"
    );
    f.state
        .legacy
        .mobile
        .desktop
        .set_screen_allowed(
            f.state
                .legacy
                .mobile
                .profile_data
                .lock()
                .unwrap()
                .as_ref()
                .unwrap(),
            true,
        )
        .unwrap();
    assert_eq!(
        capture_screen(&core, None).await.unwrap_err(),
        "desktop_required"
    );
    assert_eq!(list_windows(&core).await.unwrap_err(), "desktop_required");
    f.finish().await;
}

struct MockDesktopDriver {
    sent_inputs: Mutex<Vec<(String, String, Option<String>, bool)>>,
}

impl MockDesktopDriver {
    fn new() -> Self {
        Self {
            sent_inputs: Mutex::new(Vec::new()),
        }
    }
}

impl TestDesktopDriver for MockDesktopDriver {
    fn capture_screen(&self, display_id: Option<&str>) -> Result<ScreenCapture, String> {
        let img = RgbaImage::from_pixel(320, 200, image::Rgba([30, 60, 90, 255]));
        let (png, width, height, screen_width, screen_height) = capture::encode_screen_png(img)?;
        let selected = display_id.unwrap_or("display-1").to_owned();
        Ok(ScreenCapture {
            mime: "image/png".into(),
            width,
            height,
            screen_width,
            screen_height,
            display_id: selected.clone(),
            display_name: format!("Display {selected}"),
            displays: vec![DisplaySummary {
                id: "display-1".into(),
                name: "Primary".into(),
                width: 320,
                height: 200,
                primary: true,
            }],
            captured_at: 1700000000,
            png,
        })
    }

    fn list_windows(&self) -> Result<Vec<DesktopWindow>, String> {
        Ok(vec![DesktopWindow {
            id: "tauri:main".into(),
            title: "Taomni QA Editor".into(),
            app_name: "Taomni".into(),
            pid: 99,
            x: 0,
            y: 0,
            width: 1120,
            height: 760,
            minimized: false,
            focused: true,
            kind: "tauri".into(),
        }])
    }

    fn send_window_input(
        &self,
        window_id: &str,
        input: &WindowInputRequest,
    ) -> Result<WindowInputResult, String> {
        let _ = validate_window_input(input)?;
        if window_id != "tauri:main" {
            return Err("window_not_found".into());
        }
        self.sent_inputs.lock().unwrap().push((
            window_id.to_owned(),
            input.text.clone(),
            input.key.clone(),
            input.submit,
        ));
        Ok(WindowInputResult {
            ok: true,
            window_id: window_id.into(),
            title: "Taomni QA Editor".into(),
        })
    }
}

#[tokio::test]
async fn http_desktop_endpoints_enforce_screen_opt_in_and_proxy_controls() {
    use base64::{Engine, engine::general_purpose::STANDARD as B64};
    use serde_json::{Value, json};
    use std::sync::Arc;

    let origin = "https://mobile.example";
    let f = Fixture::new().await;
    let driver = Arc::new(MockDesktopDriver::new());
    f.state
        .legacy
        .mobile
        .desktop
        .set_test_driver(Some(driver.clone()));
    f.state
        .legacy
        .mobile
        .desktop_available
        .store(true, Ordering::Relaxed);
    let (_, token) = f.pair().await;

    let sessions_before = f.get(&token, "/sessions").await;
    assert_eq!(sessions_before["capabilities"]["screen_capture"], false);
    assert_eq!(sessions_before["capabilities"]["desktop_control"], true);

    let denied = f
        .client
        .get(format!("{}/api/v1/desktop/screen", f.endpoint))
        .header("Origin", origin)
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 403);
    assert_eq!(
        denied.json::<Value>().await.unwrap()["error"],
        "screen_capture_disabled"
    );

    let data_dir = f
        .state
        .legacy
        .mobile
        .profile_data
        .lock()
        .unwrap()
        .clone()
        .unwrap();
    f.state
        .legacy
        .mobile
        .desktop
        .set_screen_allowed(&data_dir, true)
        .unwrap();

    let sessions_after = f.get(&token, "/sessions").await;
    assert_eq!(sessions_after["capabilities"]["screen_capture"], true);

    let screen = f.get(&token, "/desktop/screen").await;
    assert_eq!(screen["mime"], "image/png");
    let decoded = B64.decode(screen["image_b64"].as_str().unwrap()).unwrap();
    assert_eq!(&decoded[..8], b"\x89PNG\r\n\x1a\n");

    let windows = f.get(&token, "/desktop/windows").await;
    assert_eq!(windows["screen_capture_enabled"], true);
    assert_eq!(windows["windows"][0]["id"], "tauri:main");

    let old = f
        .client
        .post(format!(
            "{}/api/v1/desktop/windows/tauri%3Amobile-remote-browser/input",
            f.endpoint
        ))
        .header("Origin", origin)
        .bearer_auth(&token)
        .json(&json!({"text":"must not be redirected"}))
        .send()
        .await
        .unwrap();
    assert_eq!(old.status(), 404);
    assert_eq!(
        old.json::<Value>().await.unwrap(),
        json!({"error":"window_not_found"})
    );
    assert!(driver.sent_inputs.lock().unwrap().is_empty());

    let input_ok = f
        .client
        .post(format!(
            "{}/api/v1/desktop/windows/tauri%3Amain/input",
            f.endpoint
        ))
        .header("Origin", origin)
        .bearer_auth(&token)
        .json(&json!({ "text": "hello window", "submit": true }))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(input_ok["ok"], true);
    assert_eq!(
        driver.sent_inputs.lock().unwrap().as_slice(),
        &[("tauri:main".into(), "hello window".into(), None, true)]
    );
    f.finish().await;
}
