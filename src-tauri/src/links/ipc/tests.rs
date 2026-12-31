use super::*;

#[test]
fn bare_webkit_root_is_only_the_packaged_main_shell() {
    let root = url::Url::parse("tauri://localhost").unwrap();
    assert_eq!(root.path(), "");
    assert!(crate::windowing::origin::application_origin_allowed(
        &root, None
    ));
    assert_eq!(
        shell_route("main", &root),
        cfg!(any(target_os = "linux", target_os = "macos"))
    );
    for label in [
        "Main",
        "terminal-one",
        "plugin-mail",
        "html-preview-abc",
        "",
    ] {
        assert!(!shell_route(label, &root), "{label}");
    }
    for address in [
        "tauri://localhost?",
        "tauri://localhost?file=1",
        "tauri://localhost#",
        "tauri://localhost#terminal=one",
        "tauri://localhost#html-preview=abc",
        "tauri://localhost#plugin=mail",
        "tauri://localhost#notes=one",
        "tauri://localhost?terminal=one",
        "tauri://user@localhost",
        "tauri://localhost:1980",
        "tauri://localhost.invalid",
        "tauri://127.0.0.1",
        "other://localhost",
        "tauri://localhost/other.html",
        "tauri://localhost/index.html?file=1",
    ] {
        let url = url::Url::parse(address).unwrap();
        assert!(!shell_route("main", &url), "{address}");
        assert!(!shell_route("terminal-one", &url), "{address}");
        assert!(!shell_route("html-preview-abc", &url), "{address}");
    }
    for address in ["tauri://localhost/", "tauri://localhost/index.html"] {
        assert!(shell_route("main", &url::Url::parse(address).unwrap()));
    }
}

#[test]
fn shell_routes_are_exact_and_preview_documents_have_no_module_or_settings_authority() {
    let root = "http://tauri.localhost/index.html";
    for (label, route, allowed) in [
        ("main", "", true),
        ("terminal-one", "#terminal=one", true),
        ("notes-a-b", "#notes=a_b", true),
        ("plugin-mail", "#plugin=mail", true),
        ("html-preview-abc", "#html-preview=abc", true),
        ("browser-foo", "#browser=foo", false),
        ("html-preview-foo", "#browser=foo", false),
        ("browser-foo", "#html-preview=foo", false),
        ("plugin-other", "#plugin=mail", false),
        ("terminal-one", "#notes=one", false),
        ("plugin-mail", "", false),
        ("live-one", "#live=one", false),
        ("html-preview-abc", "?anything#html-preview=abc", false),
    ] {
        assert_eq!(
            shell_route(label, &url::Url::parse(&format!("{root}{route}")).unwrap()),
            allowed
        );
    }
    assert!(permitted("terminal-one", "terminal", None, None));
    assert!(permitted("notes-one", "notepad", None, None));
    assert!(permitted("html-preview-abc", "browser-local", None, None));
    assert!(!permitted("browser-foo", "browser-local", None, None));
    assert!(!permitted("html-preview-abc", "terminal", None, None));
    assert!(!permitted("plugin-mail", "mail", None, None));
    assert!(!permitted("main", "signed-module", None, None));
}

#[test]
fn a_module_source_cannot_claim_another_plugin_or_detached_owner() {
    let mail = Some("taomni-plugin-mail");
    assert!(permitted("main", "mail", mail, None));
    assert!(!permitted("plugin-mail", "mail", mail, None));
    let hello = Some("taomni-plugin-hello-plugin");
    assert!(permitted(
        "plugin-plugin-abc",
        "signed-module",
        hello,
        Some("hello-plugin")
    ));
    assert!(!permitted(
        "plugin-plugin-abc",
        "signed-module",
        hello,
        Some("other")
    ));
    assert!(!permitted(
        "plugin-plugin-abc",
        "signed-module",
        hello,
        None
    ));
    assert!(!permitted(
        "plugin-plugin-abc",
        "terminal",
        None,
        Some("hello-plugin")
    ));
    assert!(permitted(
        "main",
        "signed-module",
        Some("taomni-plugin-taoffice-word"),
        None
    ));
    for (label, source, module_id) in [
        ("plugin-other", "mail", mail),
        ("browser-main", "mail", mail),
        ("terminal-1", "signed-module", mail),
        ("main", "mail", Some("taomni-plugin-not-mail")),
        ("main", "signed-module", Some("taomni-plugin-../other")),
        ("main", "terminal", mail),
    ] {
        assert!(!permitted(label, source, module_id, None));
    }
}

#[test]
fn no_extra_payload_or_renderer_supplied_owner_is_deserialized() {
    let prepare = serde_json::json!({
        "op":"prepare", "requestId":"gesture", "source":"markdown",
        "href":"https://example.test/", "target":"internal"
    });
    let Request::Prepare { target, .. } = serde_json::from_value(prepare.clone()).unwrap() else {
        panic!("ordinary web request required")
    };
    assert_eq!(target, Target::Plugin);
    for key in [
        "label",
        "origin",
        "cookies",
        "headers",
        "method",
        "body",
        "identityId",
        "activation",
    ] {
        let mut invalid = prepare.clone();
        invalid[key] = json!("unexpected");
        assert!(serde_json::from_value::<Request>(invalid).is_err(), "{key}");
    }
    for invalid in [
        json!({"op":"decide","token":"t","action":"plugin"}),
        json!({"op":"openBrowser","token":"t","href":"https://different.test/"}),
        json!({"op":"claimBrowser","operationId":"t","identityId":"a"}),
        json!({"op":"save","expected":"1","target":"plugin"}),
        json!({"op":"decide","token":"t","action":"system","href":"https://different.test/"}),
        json!({"op":"read","moduleId":"taomni-plugin-mail"}),
    ] {
        assert!(serde_json::from_value::<Request>(invalid).is_err());
    }
}
