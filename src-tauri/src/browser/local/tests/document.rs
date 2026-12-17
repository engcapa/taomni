//! HTML parse/rewrite/CSP/bridge contract (migrated behavior assertions).
use super::{Fixture, OWNER, body_text, get};
use tauri::http::StatusCode;

#[test]
fn document_rewrites_remote_resources_and_injects_bridge_placeholders() {
    let fixture = Fixture::new();
    let html = r#"<!doctype html><html><head><base href="https://evil.test/"><meta http-equiv="refresh" content="0;url=https://evil.test"><meta charset="gbk"><link rel="stylesheet" href="https://cdn.example/app.css"><link rel="stylesheet" href="relative.css"></head><body><img src="https://cdn.example/a.png" srcset="https://cdn.example/a@1x.png 1x, data:image/png;base64,AA 2x"><div style="background:url(https://cdn.example/bg.png)"></div><style>@import 'https://cdn.example/import.css'; body{background:url(https://cdn.example/bg2.png)}</style><video poster="https://cdn.example/poster.jpg" src="https://cdn.example/v.mp4"></video><object data="https://cdn.example/o"></object><svg><image href="https://cdn.example/svg.png"></image></svg><script src="https://cdn.example/app.js"></script></body></html>"#;
    let path = fixture.write("page.html", html);
    let online = fixture.open("online", &path, true, true, "none", None);
    let response = get(&online.preview.url, OWNER);
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_text(&response);
    assert!(!body.contains("https://cdn.example"), "{body}");
    assert!(body.contains("/_net/"));
    assert!(body.matches("/_net/").count() >= 8, "{body}");
    assert!(body.contains("relative.css"));
    assert!(body.contains("data:image/png;base64"));
    assert!(!body.contains("<base"));
    assert!(!body.contains("http-equiv=\"refresh\""));
    assert!(!body.contains("gbk"));
    assert!(body.contains("charset=\"utf-8\""));
    assert!(body.contains("Content-Security-Policy"));
    assert!(body.contains("sandbox allow-scripts"));
    assert!(body.contains("taomni-html-preview"));
    assert!(body.contains(&format!("const token = \"{}\"", online.preview.token)));
    assert!(body.contains("const allowNetwork = true"));
    assert!(body.contains(&format!(
        "const root = \"{}/\"",
        super::token_prefix(&online.preview.url)
    )));
    // Bridge runs before author scripts and CSP allows author inline script.
    let csp = response.headers()["Content-Security-Policy"]
        .to_str()
        .unwrap();
    assert!(csp.contains("'unsafe-inline'"));
    assert!(csp.contains("'unsafe-eval'"));
    assert!(body.find("taomni-html-preview").unwrap() < body.find("<script src=").unwrap());

    // Without network opt-in remote URLs stay literal so CSP blocks them; the
    // bridge still knows network is disabled and relative resources stay local.
    let offline = fixture.open("offline", &path, false, true, "app", None);
    let response = get(&offline.preview.url, OWNER);
    let body = body_text(&response);
    assert!(body.contains("https://cdn.example/app.css"));
    assert!(body.contains("https://cdn.example/a.png"));
    // The bridge script itself contains the literal `_net/` template, so only
    // rewritten capability URLs (`<token>/_net/...`) prove rewriting happened.
    assert!(!body.contains("/_net/"));
    assert!(body.contains("const allowNetwork = false"));
    fixture.service.close_tab("online", OWNER).unwrap();
    fixture.service.close_tab("offline", OWNER).unwrap();
}

#[test]
fn scripts_off_removes_author_code_and_keeps_nonce_host_bridge() {
    let fixture = Fixture::new();
    let path = fixture.write(
        "guarded.html",
        r#"<!doctype html><html><head><script nonce="author-nonce">authorScript()</script></head><body onload="bad()" onclick="worse()"><img src="local.png" onerror="leak()"><a href="https://example.com">link</a><script>inlineAuthor()</script></body></html>"#,
    );
    let session = fixture.open("guarded", &path, false, false, "app", None);
    let response = get(&session.preview.url, OWNER);
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_text(&response);
    for forbidden in [
        "authorScript",
        "inlineAuthor",
        "onload=",
        "onclick=",
        "onerror=",
        "author-nonce",
    ] {
        assert!(!body.contains(forbidden), "{forbidden}: {body}");
    }
    assert!(body.contains("taomni-html-preview"));
    let csp = response.headers()["Content-Security-Policy"]
        .to_str()
        .unwrap();
    let script_src = csp
        .split(';')
        .find(|directive| directive.trim_start().starts_with("script-src"))
        .unwrap();
    assert!(script_src.contains("'nonce-"), "{script_src}");
    assert!(!script_src.contains("'unsafe-inline'"), "{script_src}");
    let nonce_start = csp.find("script-src 'nonce-").unwrap() + "script-src 'nonce-".len();
    let nonce_end = nonce_start + csp[nonce_start..].find('\'').unwrap();
    let nonce = &csp[nonce_start..nonce_end];
    assert!(body.contains(&format!("nonce=\"{nonce}\"")));
    assert!(body.contains("taomni-html-preview"));
    assert!(body.contains("Link is outside the preview root"));
    assert!(body.contains("event.preventDefault()"));
    // Public links are classified as external requests only; the native side
    // never navigates or grants permission from that message.
    assert!(body.contains("send(\"external\""));
    assert!(!body.contains("__TAURI"));
    assert!(!body.contains("invoke("));
    fixture.service.close_tab("guarded", OWNER).unwrap();
}

#[test]
fn htm_extension_is_accepted_and_bridge_preserves_old_message_contract() {
    let fixture = Fixture::new();
    let path = fixture.html("notes.htm", "<p>legacy htm</p>");
    let session = fixture.open_local("htm", &path);
    let response = get(&session.preview.url, OWNER);
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_text(&response);
    assert!(body.contains("legacy htm"));
    // Same bridge contract as the retired viewer implementation:
    for marker in [
        "type: \"taomni-html-preview\"",
        "const token = ",
        "const root = ",
        "const allowNetwork = false",
        "send(\"console\"",
        "send(\"navigate\"",
        "send(\"external\"",
        "send(\"blocked\"",
        "kind, ...fields",
        "Link is outside the preview root",
        "Forms are disabled in the preview",
        "window.open = ",
        "_net/",
        "window.fetch = async",
        "XMLHttpRequest.prototype.open =",
        "Only asynchronous credentialless GET is supported",
        "taomni-preview.localhost",
        "127",
        "::1",
        "click",
        "submit",
    ] {
        assert!(body.contains(marker), "missing bridge marker: {marker}");
    }
    // Author scripts still get the same console/error listeners and token.
    assert!(body.contains("unhandledrejection"));
    assert!(body.contains("securitypolicyviolation"));
    fixture.service.close_tab("htm", OWNER).unwrap();
}
