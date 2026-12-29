use super::*;

#[test]
fn shell_routes_are_exact_and_preview_documents_have_no_module_or_settings_authority() {
    let root = "http://tauri.localhost/index.html";
    for (label, route, allowed) in [
        ("main", "", true),
        ("terminal-one", "#terminal=one", true),
        ("notes-a-b", "#notes=a_b", true),
        ("plugin-mail", "#plugin=mail", true),
        ("html-preview-abc", "#html-preview=abc", true),
        ("browser-foo", "#browser=foo", true),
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
    assert!(permitted("terminal-one", "terminal", None));
    assert!(permitted("notes-one", "notepad", None));
    assert!(permitted("html-preview-abc", "browser-local", None));
    assert!(!permitted("html-preview-abc", "terminal", None));
    assert!(!permitted("plugin-mail", "mail", None));
    assert!(!permitted("main", "signed-module", None));
}

#[test]
fn a_module_source_cannot_claim_another_plugin_or_detached_owner() {
    let mail = Some("taomni-plugin-mail");
    assert!(permitted("main", "mail", mail));
    assert!(permitted("plugin-mail", "mail", mail));
    assert!(permitted(
        "main",
        "signed-module",
        Some("taomni-plugin-taoffice-word")
    ));
    for (label, source, module_id) in [
        ("plugin-other", "mail", mail),
        ("browser-main", "mail", mail),
        ("terminal-1", "signed-module", mail),
        ("main", "mail", Some("taomni-plugin-not-mail")),
        ("main", "signed-module", Some("taomni-plugin-../other")),
        ("main", "terminal", mail),
    ] {
        assert!(!permitted(label, source, module_id));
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
        json!({"op":"save","expected":"1","target":"plugin"}),
        json!({"op":"decide","token":"t","action":"system","href":"https://different.test/"}),
        json!({"op":"read","moduleId":"taomni-plugin-mail"}),
    ] {
        assert!(serde_json::from_value::<Request>(invalid).is_err());
    }
}
