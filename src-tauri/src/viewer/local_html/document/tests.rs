//! Retain the shell, parsing and bridge guarantees from the retired local
//! adapter. No network or author-script permission is needed for these tests.
use super::*;
use crate::viewer::local_html::associated::Associated;
use std::sync::Arc;

fn context() -> PreviewContext {
    PreviewContext::for_origin(
        "http://taomni-preview.localhost",
        "0123456789abcdef0123456789abcdef",
        "abcdef0123456789abcdef0123456789",
        false,
    )
}

#[test]
fn author_code_refresh_and_base_are_removed_but_the_nonce_bridge_remains() {
    let ctx = context();
    let html = br#"<!doctype html><html><head><base href="https://example.test/">
        <meta http-equiv="refresh" content="0;url=https://example.test">
        <meta charset="gbk"><script nonce="author-nonce">authorScript()</script></head>
        <body onload="bad()" onclick="worse()"><img src="local.png" onerror="leak()">
        <a href="https://example.org">link</a><script>inlineAuthor()</script></body></html>"#;
    let body = String::from_utf8(document(html, &ctx).unwrap()).unwrap();
    for forbidden in [
        "authorScript",
        "inlineAuthor",
        "onload=",
        "onclick=",
        "onerror=",
        "author-nonce",
        "<base",
        "http-equiv=\"refresh\"",
        "gbk",
        "Connecting resource ${sequence}: ${href}",
        "Completed resource: ${target.getAttribute",
        "Resource ${sequence} failed: ${String(error)}",
        "__VIEWER_",
        "__TAURI",
        "invoke(",
        "_net/",
    ] {
        assert!(!body.contains(forbidden), "{forbidden}");
    }
    assert_eq!(body.matches("<script").count(), 1);
    assert!(body.contains("charset=\"utf-8\""));
    assert!(body.contains("Content-Security-Policy"));
    assert!(body.contains("sandbox allow-scripts"));
    assert!(body.contains(&format!("nonce=\"{}\"", ctx.nonce)));
    assert!(body.contains(&format!("const token = \"{}\"", ctx.token)));
    assert!(body.contains(&format!("const root = \"{}\"", ctx.url_root())));
    for marker in [
        "type: \"taomni-html-preview\"",
        "kind, ...fields",
        "message: diagnostic(fields.message)",
        "href: diagnostic(fields.href)",
        "else original(safe)",
        "Completed resource: ${target.tagName}",
        "send(\"console\"",
        "send(\"navigate\"",
        "send(\"external\"",
        "send(\"blocked\"",
        "Link is outside the preview root",
        "Forms are disabled in the preview",
        "window.open = ",
        "window.fetch = async",
        "XMLHttpRequest.prototype.open =",
        "Only asynchronous credentialless GET is supported",
        "Network is disabled",
        "taomni-preview.localhost",
        "127",
        "::1",
        "click",
        "submit",
        "event.preventDefault()",
        "unhandledrejection",
        "securitypolicyviolation",
    ] {
        assert!(body.contains(marker), "{marker}");
    }
    let policy = csp(&ctx);
    let scripts = policy
        .split(';')
        .find(|item| item.trim().starts_with("script-src"))
        .unwrap();
    assert_eq!(scripts.trim(), format!("script-src 'nonce-{}'", ctx.nonce));
    assert!(
        !policy
            .split([' ', ';'])
            .any(|item| matches!(item, "http:" | "https:" | "*"))
    );
    assert!(!policy.contains("allow-same-origin"));
}

#[test]
fn only_declared_local_assets_receive_read_authority_and_external_urls_remain_literal() {
    let mut ctx = context();
    let assets = Arc::new(Associated::default());
    ctx.associated = Some((assets.clone(), "docs/report.htm".into()));
    let html = br#"<link rel="stylesheet" href="https://cdn.example/app.css">
        <link rel="stylesheet" href="relative.css"><a href="section.html">section</a>
        <img src="https://cdn.example/a.png" srcset="a.png 1x, ../double.png 2x">
        <div style="background:url(../bg.png)"></div><style>@import 'theme.css';</style>
        <video poster="poster.jpg" src="movie.mp4"></video>
        <script src="remote.js"></script>"#;
    let body = String::from_utf8(document(html, &ctx).unwrap()).unwrap();
    assert!(body.contains("https://cdn.example/app.css"));
    assert!(body.contains("https://cdn.example/a.png"));
    assert!(!body.contains("_net/"));
    for expected in [
        "docs/relative.css",
        "docs/section.html",
        "docs/a.png",
        "double.png",
        "bg.png",
        "docs/theme.css",
        "docs/poster.jpg",
        "docs/movie.mp4",
    ] {
        assert!(assets.allows(expected), "{expected}");
    }
    for denied in [
        "docs/app.css",
        "docs/remote.js",
        "docs/unrelated.png",
        "a.png",
    ] {
        assert!(!assets.allows(denied), "{denied}");
    }
}

#[test]
fn shell_frame_sources_retain_their_platform_preview_constraints() {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../../../tauri.conf.json")).unwrap();
    let windows: serde_json::Value =
        serde_json::from_str(include_str!("../../../../tauri.windows.conf.json")).unwrap();
    let macos: serde_json::Value =
        serde_json::from_str(include_str!("../../../../tauri.macos.conf.json")).unwrap();
    for key in ["csp", "devCsp"] {
        let policy = config["app"]["security"][key].as_str().unwrap();
        let frames = policy
            .split(';')
            .find(|item| item.trim().starts_with("frame-src"))
            .unwrap();
        assert!(frames.contains("taomni-preview:"));
        assert!(
            !frames
                .split_whitespace()
                .any(|v| matches!(v, "http:" | "https:" | "*"))
        );
        assert_eq!(
            windows["app"]["security"][key].as_str().unwrap(),
            policy.replace(frames, &format!("{frames} http://127.0.0.1:*"))
        );
    }
    let frames = macos["app"]["security"]["csp"]
        .as_str()
        .unwrap()
        .split(';')
        .find(|item| item.trim().starts_with("frame-src"))
        .unwrap();
    assert!(frames.contains("taomni-preview:"));
    assert!(frames.contains("http://127.0.0.1:*"));
    assert!(
        !frames
            .split_whitespace()
            .any(|v| matches!(v, "http:" | "*"))
    );
}
