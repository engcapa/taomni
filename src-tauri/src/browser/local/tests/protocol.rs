//! Migrated viewer HTML protocol assertions plus replacement/temp-copy rules.
use super::{Fixture, OWNER, body_text, get, token_prefix};
use crate::viewer::HARD_BYTES;
use std::fs;
use tauri::http::{Request, StatusCode};

#[test]
fn html_protocol_is_get_only_token_and_owner_scoped_and_revocable() {
    let fixture = Fixture::new();
    let path = fixture.html("index.html", "<h1>hello</h1>");
    let session = fixture.open_local("test-html", &path);
    assert_eq!(session.preview.token.len(), 32);
    let response = get(&session.preview.url, OWNER);
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["Cache-Control"], "no-store");
    assert_eq!(response.headers()["Access-Control-Allow-Origin"], "null");
    assert_eq!(response.headers()["Referrer-Policy"], "no-referrer");
    assert_eq!(response.headers()["X-Content-Type-Options"], "nosniff");
    let body = body_text(&response);
    assert!(body.contains("taomni-html-preview"));
    assert_eq!(
        get(&session.preview.url, "another-webview").status(),
        StatusCode::FORBIDDEN
    );
    for method in ["POST", "PUT", "HEAD", "DELETE", "OPTIONS"] {
        let request = Request::builder()
            .method(method)
            .uri(&session.preview.url)
            .body(Vec::new())
            .unwrap();
        assert_eq!(
            crate::browser::local::protocol::serve(&request, OWNER).status(),
            StatusCode::METHOD_NOT_ALLOWED,
            "{method}"
        );
    }
    assert!(
        fixture
            .service
            .close_tab("test-html", "another-webview")
            .is_err()
    );
    assert_eq!(get(&session.preview.url, OWNER).status(), StatusCode::OK);
    fixture.service.close_tab("test-html", OWNER).unwrap();
    assert_eq!(
        get(&session.preview.url, OWNER).status(),
        StatusCode::FORBIDDEN
    );
}

#[test]
fn html_local_descendants_load_but_all_traversal_and_bad_origins_are_denied() {
    let fixture = Fixture::new();
    let path = fixture.html(
        "中 文50%.html",
        "<h1>hello</h1><link href='assets/app.css'><link href='50%25.css'>",
    );
    fixture.write("assets/app.css", "h1{color:red}");
    fixture.write("50%.css", "body{}");
    let session = fixture.open_local("test-paths", &path);
    assert_eq!(get(&session.preview.url, OWNER).status(), StatusCode::OK);
    let prefix = token_prefix(&session.preview.url);
    let style = get(&format!("{prefix}/assets/app.css?version=1"), OWNER);
    assert_eq!(style.status(), StatusCode::OK);
    assert_eq!(style.headers()["Content-Type"], "text/css");
    assert_eq!(style.body(), b"h1{color:red}");
    assert_eq!(
        get(&format!("{prefix}/50%25.css"), OWNER).status(),
        StatusCode::OK
    );
    for traversal in [
        "../secret",
        "%2e%2e/secret",
        "%252e%252e/secret",
        "assets/%2E%2E/secret",
        "%2ftmp/secret",
        "%5ctmp%5csecret",
        "C%3a/secret",
        "assets//app.css",
        "assets/./app.css",
        "assets/%00.css",
        "assets/%GG.css",
        "assets/%",
        "//etc/passwd",
        "/etc/passwd",
    ] {
        assert_eq!(
            get(&format!("{prefix}/{traversal}"), OWNER).status(),
            StatusCode::FORBIDDEN,
            "{traversal}"
        );
    }
    let origin = prefix.rsplit_once('/').unwrap().0;
    let cross_token = format!(
        "{origin}/{}/{}",
        "0".repeat(32),
        urlencoding::encode("中 文50%.html")
    );
    assert_eq!(get(&cross_token, OWNER).status(), StatusCode::FORBIDDEN);
    for url in [
        format!("taomni-preview://evil/{}/index.html", session.preview.token),
        format!(
            "taomni-preview://localhost:80/{}/index.html",
            session.preview.token
        ),
        format!("http://evil.localhost/{}/index.html", session.preview.token),
        format!(
            "http://user@taomni-preview.localhost/{}/index.html",
            session.preview.token
        ),
    ] {
        assert_eq!(get(&url, OWNER).status(), StatusCode::FORBIDDEN, "{url}");
    }
    // The localhost spelling is accepted by the handler on every platform;
    // macOS uses loopback additionally because WKWebView custom-scheme iframes
    // fail to commit, while Windows/Android already use the localhost alias.
    let windows = format!(
        "http://taomni-preview.localhost/{}/50%25.css",
        session.preview.token
    );
    assert_eq!(get(&windows, OWNER).status(), StatusCode::OK);
    fixture.service.close_tab("test-paths", OWNER).unwrap();
}

#[cfg(unix)]
#[test]
fn html_protocol_rejects_file_and_directory_symlink_escapes_and_pins_root() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new();
    let path = fixture.html(
        "index.html",
        "<p>root</p><link href='escape/secret.css'><link href='secret.css'>",
    );
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("secret.css"), b"secret").unwrap();
    let root = path.parent().unwrap();
    symlink(outside.path(), root.join("escape")).unwrap();
    symlink(outside.path().join("secret.css"), root.join("secret.css")).unwrap();
    let session = fixture.open_local("test-symlinks", &path);
    assert_eq!(get(&session.preview.url, OWNER).status(), StatusCode::OK);
    let prefix = token_prefix(&session.preview.url);
    for resource in ["escape/secret.css", "secret.css"] {
        assert_eq!(
            get(&format!("{prefix}/{resource}"), OWNER).status(),
            StatusCode::FORBIDDEN,
            "{resource}"
        );
    }
    let original = root.join("pinned");
    fs::create_dir(&original).unwrap();
    fs::write(original.join("index.html"), b"<p>pinned</p>").unwrap();
    let pinned = fixture.open_local("test-pinned", &original.join("index.html"));
    fs::rename(&original, root.join("moved")).unwrap();
    symlink(outside.path(), &original).unwrap();
    assert_eq!(get(&pinned.preview.url, OWNER).status(), StatusCode::OK);
    let pinned_prefix = token_prefix(&pinned.preview.url);
    assert_ne!(
        get(&format!("{pinned_prefix}/secret.css"), OWNER).status(),
        StatusCode::OK
    );
    fixture.service.close_tab("test-symlinks", OWNER).unwrap();
    fixture.service.close_tab("test-pinned", OWNER).unwrap();
}

#[test]
fn html_csp_blocks_network_ipc_frames_forms_and_preserves_nonce_bridge() {
    let fixture = Fixture::new();
    let path = fixture.html(
        "index.html",
        r#"<meta http-equiv="refresh" content="0;url=https://evil.test"><base href="https://evil.test"><script>authorScript()</script><body onload="bad()"><a href="https://example.com">link</a></body>"#,
    );
    let session = fixture.open("test-csp", &path, false, false, "app", None);
    let response = get(&session.preview.url, OWNER);
    assert_eq!(response.status(), StatusCode::OK);
    let policy = response.headers()["Content-Security-Policy"]
        .to_str()
        .unwrap();
    assert!(policy.contains("sandbox allow-scripts"));
    assert!(!policy.contains("allow-same-origin"));
    assert!(
        !policy
            .split([' ', ';'])
            .any(|value| matches!(value, "http:" | "https:" | "*"))
    );
    assert!(!policy.contains("ipc:"));
    assert!(policy.contains("frame-src 'none'"));
    assert!(policy.contains("form-action 'none'"));
    assert!(policy.contains("script-src 'nonce-"));
    let body = body_text(&response);
    assert!(!body.contains("authorScript"));
    assert!(!body.contains("onload="));
    assert!(!body.contains("http-equiv=\"refresh\""));
    assert!(!body.contains("<base"));
    assert!(body.contains("taomni-html-preview"));
    assert!(body.contains("event.preventDefault()"));
    assert!(body.contains("Link is outside the preview root"));
    assert!(!body.contains("__TAURI"));
    // The nonce bridge still runs when author scripts are disabled.
    let nonce_start = policy.find("script-src 'nonce-").unwrap() + "script-src 'nonce-".len();
    let nonce_end = policy[nonce_start..].find('\'').unwrap() + nonce_start;
    let nonce = &policy[nonce_start..nonce_end];
    assert_eq!(nonce.len(), 32);
    assert!(body.contains(&format!("nonce=\"{nonce}\"")));

    let enabled = fixture.open("test-csp-on", &path, true, true, "app", None);
    let response = get(&enabled.preview.url, OWNER);
    let policy = response.headers()["Content-Security-Policy"]
        .to_str()
        .unwrap();
    assert!(
        !policy
            .split([' ', ';'])
            .any(|value| matches!(value, "http:" | "https:" | "*"))
    );
    assert!(policy.contains("sandbox allow-scripts"));
    assert!(!policy.contains("allow-same-origin"));
    let body = body_text(&response);
    assert!(body.find("taomni-html-preview").unwrap() < body.find("authorScript").unwrap());

    // Shell CSP allows only the preview origins in frame-src, never the web.
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../../../tauri.conf.json")).unwrap();
    let windows: serde_json::Value =
        serde_json::from_str(include_str!("../../../../tauri.windows.conf.json")).unwrap();
    let macos: serde_json::Value =
        serde_json::from_str(include_str!("../../../../tauri.macos.conf.json")).unwrap();
    for key in ["csp", "devCsp"] {
        let csp = config["app"]["security"][key].as_str().unwrap();
        let frames = csp
            .split(';')
            .find(|directive| directive.trim().starts_with("frame-src"))
            .unwrap();
        assert!(frames.contains("taomni-preview:"));
        assert!(
            !frames
                .split_whitespace()
                .any(|value| value == "http:" || value == "https:" || value == "*")
        );
        assert_eq!(
            windows["app"]["security"][key].as_str().unwrap(),
            csp.replace(frames, &format!("{frames} http://127.0.0.1:*"))
        );
    }
    let mac_frames = macos["app"]["security"]["csp"]
        .as_str()
        .unwrap()
        .split(';')
        .find(|directive| directive.trim().starts_with("frame-src"))
        .unwrap();
    assert!(mac_frames.contains("taomni-preview:"));
    assert!(mac_frames.contains("http://127.0.0.1:*"));
    // macOS shell frame-src keeps its pre-existing `https:` allowance; it must
    // never add a plain `http:` or wildcard frame source.
    assert!(
        !mac_frames
            .split_whitespace()
            .any(|value| value == "http:" || value == "*")
    );
    fixture.service.close_tab("test-csp", OWNER).unwrap();
    fixture.service.close_tab("test-csp-on", OWNER).unwrap();
}

#[test]
fn html_and_resource_read_limits_are_bounded() {
    let fixture = Fixture::new();
    let path = fixture.html("index.html", "<p>small</p><link href='large.css'>");
    let resource = fixture.write("large.css", "");
    fs::File::create(&resource)
        .unwrap()
        .set_len(HARD_BYTES + 1)
        .unwrap();
    let session = fixture.open_local("test-limits", &path);
    assert_eq!(get(&session.preview.url, OWNER).status(), StatusCode::OK);
    let prefix = token_prefix(&session.preview.url);
    assert_eq!(
        get(&format!("{prefix}/large.css"), OWNER).status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
    fixture.service.close_tab("test-limits", OWNER).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(crate::viewer::HARD_TEXT_BYTES + 1)
        .unwrap();
    let error = fixture
        .service
        .grant(
            path.to_str().unwrap(),
            "local",
            None,
            OWNER,
            "gen-limits",
            None,
        )
        .unwrap_err();
    assert_eq!(error.code, crate::browser::model::ErrorCode::TooLarge);
    assert_eq!(error.detail_id.as_deref(), Some("html-too-large"));
}

#[test]
fn entry_replacement_is_rejected_until_an_explicit_reload() {
    let fixture = Fixture::new();
    let path = fixture.html(
        "index.html",
        "<p>original version</p><link href='assets/app.css'>",
    );
    fixture.write("assets/app.css", "body{color:blue}");
    let opened = fixture.open_local("tab", &path);
    let old_url = opened.preview.url.clone();
    let prefix = token_prefix(&old_url);
    assert_eq!(get(&old_url, OWNER).status(), StatusCode::OK);

    // Replace the entry file on disk; the old authorisation must not serve it.
    fs::write(
        &path,
        b"<!doctype html><p>replaced externally with new bytes</p>",
    )
    .unwrap();
    let rejected = get(&old_url, OWNER);
    assert_eq!(rejected.status(), StatusCode::FORBIDDEN);
    assert!(body_text(&rejected).contains("HTML source changed"));
    // Sibling resources remain readable under the still-current root.
    // (They are outside the entry identity check.)
    assert_eq!(
        get(&format!("{prefix}/assets/app.css"), OWNER).status(),
        StatusCode::OK
    );

    // Reload adopts the saved version, rotates the token and increments the
    // document generation; the replaced bytes only load under the new token.
    let reloaded = fixture
        .service
        .reload("tab", OWNER, false, true, "app", None)
        .unwrap();
    assert_eq!(reloaded.document_generation, opened.document_generation + 1);
    assert_eq!(get(&old_url, OWNER).status(), StatusCode::FORBIDDEN);
    let fresh = get(&reloaded.preview.url, OWNER);
    assert_eq!(fresh.status(), StatusCode::OK);
    assert!(body_text(&fresh).contains("replaced externally with new bytes"));
    fixture.service.close_tab("tab", OWNER).unwrap();
}

#[test]
fn temporary_copies_expose_only_the_owned_file_itself() {
    let fixture = Fixture::new();
    let temp = crate::viewer::create_temp("mail.html", b"<h1>mail attachment</h1>").unwrap();
    let parent = std::path::Path::new(&temp.path)
        .parent()
        .unwrap()
        .to_path_buf();
    fs::write(parent.join("sibling.txt"), b"secret sibling").unwrap();
    let opened = fixture.open_as(
        "temp-tab",
        std::path::Path::new(&temp.path),
        OWNER,
        super::GENERATION,
        "mail-attachment",
        false,
        true,
        "app",
        None,
    );
    assert_eq!(opened.source, "mail-attachment");
    assert_eq!(get(&opened.preview.url, OWNER).status(), StatusCode::OK);
    let prefix = token_prefix(&opened.preview.url);
    let sibling = get(&format!("{prefix}/sibling.txt"), OWNER);
    assert_eq!(sibling.status(), StatusCode::FORBIDDEN);
    assert!(body_text(&sibling).contains("Only the previewed file itself"));
    let escape = get(&format!("{prefix}/%2e%2e/sibling.txt"), OWNER);
    assert_eq!(escape.status(), StatusCode::FORBIDDEN);

    // Releasing the temp copy immediately revokes its preview content.
    crate::viewer::release_temp(&temp.path).unwrap();
    let gone = get(&opened.preview.url, OWNER);
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);
    let reload_error = fixture
        .service
        .reload("temp-tab", OWNER, false, true, "app", None)
        .unwrap_err();
    assert_eq!(
        reload_error.code,
        crate::browser::model::ErrorCode::NotFound
    );
    fixture.service.close_tab("temp-tab", OWNER).unwrap();
}

#[test]
fn associated_scope_follows_declared_styles_and_never_grants_unlisted_files() {
    let f = Fixture::new();
    let html = f.html(
        "report.html",
        "<link href='styles/top.css'><script src='report.js'></script>",
    );
    f.write("styles/top.css", "body{background:url(../image.png)}");
    f.write("image.png", "image");
    f.write("report.js", "// benign script");
    f.write("styles/other.css", "unused");
    f.write("notes.txt", "not a document asset");
    let opened = f.open_local("associated-report", &html);
    let prefix = token_prefix(&opened.preview.url);
    assert_eq!(get(&opened.preview.url, OWNER).status(), StatusCode::OK);
    for (r, status) in [
        ("notes.txt", StatusCode::FORBIDDEN),
        ("styles/other.css", StatusCode::FORBIDDEN),
        ("image.png", StatusCode::FORBIDDEN),
        ("report.js", StatusCode::OK),
        ("styles/top.css", StatusCode::OK),
        ("image.png", StatusCode::OK),
    ] {
        assert_eq!(get(&format!("{prefix}/{r}"), OWNER).status(), status, "{r}");
    }
    let next = f
        .service
        .reload("associated-report", OWNER, false, true, "app", None)
        .unwrap();
    assert_eq!(
        get(&format!("{prefix}/styles/top.css"), OWNER).status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        get(
            &format!("{}/image.png", token_prefix(&next.preview.url)),
            OWNER
        )
        .status(),
        StatusCode::FORBIDDEN
    );
}
