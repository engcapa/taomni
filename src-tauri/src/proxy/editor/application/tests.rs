use super::*;
use std::fs;

struct Fixture {
    root: tempfile::TempDir,
    db: Connection,
    vault: Vault,
    editor: BookOwner,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let db = Connection::open_in_memory().unwrap();
        let vault = Vault::open(&root.path().join("vault.db")).unwrap();
        Self {
            root,
            db,
            vault,
            editor: BookOwner::default(),
        }
    }

    fn app(&self) -> Application<'_> {
        Application {
            path: self.root.path().join("settings/proxy.json"),
            generation: "profile-one",
            book: &self.editor,
            db: &self.db,
            vault: &self.vault,
        }
    }
}

fn edit(view: &View) -> Edit {
    Edit {
        edit_id: view.edit_id.clone().unwrap(),
        enabled: true,
        mode: "manual".into(),
        kind: "socks5".into(),
        host: "proxy.example".into(),
        port: 1080,
        username_change: None,
        password_change: None,
        session_change: None,
    }
}

#[test]
fn fresh_profile_commit_and_restart_do_not_require_browser_tables_or_an_identity() {
    let fixture = Fixture::new();
    let app = fixture.app();
    let first = app.project("main").unwrap();
    assert!(!app.path.exists());
    assert!(!first.enabled && first.active_endpoint.is_none());
    assert_eq!(first.area, Area::Application);
    assert!(app.project("browser-child").is_err());
    assert!(app.project("plugin-mail").is_err());
    let draft = edit(&first);
    let approved = app.propose("main", &draft).unwrap();
    let receipt = app.commit("main", &draft, &approved).unwrap();
    assert!(receipt.changed);
    assert_ne!(receipt.view.edit_id, first.edit_id);
    assert_eq!(receipt.view.active_endpoint.unwrap().port, 1080);
    assert!(app.propose("main", &draft).is_err());
    let fresh = BookOwner::default();
    let reopened = Application {
        book: &fresh,
        ..app
    };
    let view = reopened.project("main").unwrap();
    assert!(view.enabled);
    assert_eq!(view.host, "proxy.example");
    assert_eq!(view.kind, "socks5");
    assert_ne!(view.edit_id, receipt.view.edit_id);
    let same = edit(&view);
    let approved = reopened.propose("main", &same).unwrap();
    let unchanged = reopened.commit("main", &same, &approved).unwrap();
    assert!(!unchanged.changed);
    assert_eq!(unchanged.view.edit_id, view.edit_id);
    let disable = Edit {
        enabled: false,
        ..same
    };
    let next = reopened.propose("main", &disable).unwrap();
    let saved = reopened.commit("main", &disable, &next).unwrap();
    assert!(!saved.view.enabled && saved.view.active_endpoint.is_none());
    assert_eq!(saved.view.host, "proxy.example");
    let count: i64 = fixture
        .db
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn only_the_original_main_profile_can_commit_the_exact_reviewed_candidate() {
    let fixture = Fixture::new();
    let app = fixture.app();
    let draft = edit(&app.project("main").unwrap());
    let reviewed = app.propose("main", &draft).unwrap();
    for wrong in ["", "plugin-mail", "browser-child", "html-preview-child"] {
        assert!(app.project(wrong).is_err());
        assert!(app.propose(wrong, &draft).is_err());
        assert!(app.commit(wrong, &draft, &reviewed).is_err());
    }
    let foreign = Application {
        generation: "different",
        path: app.path.clone(),
        ..app
    };
    assert!(foreign.commit("main", &draft, &reviewed).is_err());
    let altered = Edit {
        port: 9999,
        ..draft.clone()
    };
    assert_eq!(
        app.commit("main", &altered, &reviewed).err().as_deref(),
        Some("proxy-editor-stale")
    );
    assert!(!app.path.exists());
    let external = AppProxyConfig {
        port: 4321,
        ..Default::default()
    };
    external.save(&app.path).unwrap();
    let bytes = fs::read(&app.path).unwrap();
    assert!(app.commit("main", &draft, &reviewed).is_err());
    assert_eq!(fs::read(&app.path).unwrap(), bytes);
    fs::write(&app.path, b"broken").unwrap();
    assert!(app.project("main").is_err());
    assert!(app.commit("main", &draft, &reviewed).is_err());
    assert_eq!(fs::read(&app.path).unwrap(), b"broken");
}

#[test]
fn a_lock_veto_window_retirement_and_shutdown_cannot_revive_staged_credentials() {
    let fixture = Fixture::new();
    fixture.vault.init("test-proxy-master").unwrap();
    let app = fixture.app();
    for event in ["window", "veto", "vault", "shutdown"] {
        let mut draft = edit(&app.project("main").unwrap());
        draft.password_change = Some(
            app.edit("main", |book, owner, base| {
                book.stage(&owner, base, &draft.edit_id, "fixture-password".into())
            })
            .unwrap(),
        );
        let proposal = app.propose("main", &draft).unwrap();
        match event {
            "window" => fixture.editor.clear(),
            "veto" => {
                fixture.editor.lock_application();
                assert!(app.project("main").unwrap().edit_id.is_none());
                assert!(app.commit("main", &draft, &proposal).is_err());
                fixture.editor.unlock_application();
            }
            "vault" => {
                fixture.vault.lock().unwrap();
                assert!(app.project("main").unwrap().edit_id.is_none());
                fixture.vault.unlock("test-proxy-master").unwrap();
            }
            "shutdown" => {
                fixture.editor.retire_application();
                fixture.editor.lock_application();
                fixture.editor.unlock_application();
                assert!(app.project("main").is_err());
            }
            _ => unreachable!(),
        }
        assert!(app.commit("main", &draft, &proposal).is_err(), "{event}");
        assert_eq!(fixture.vault.status().unwrap().entry_count, 0);
        assert!(!app.path.exists());
    }
}

#[test]
fn committed_password_is_resolved_in_core_and_never_exposed_by_a_projection() {
    let fixture = Fixture::new();
    fixture.vault.init("test-proxy-master").unwrap();
    let app = fixture.app();
    let mut draft = edit(&app.project("main").unwrap());
    draft.username_change = Some("fixture-user".into());
    draft.password_change = Some(
        app.edit("main", |book, owner, base| {
            book.stage(&owner, base, &draft.edit_id, "fixture-password".into())
        })
        .unwrap(),
    );
    let proposal = app.propose("main", &draft).unwrap();
    assert_eq!(fixture.vault.status().unwrap().entry_count, 0);
    let result = app.commit("main", &draft, &proposal).unwrap();
    assert_eq!(fixture.vault.status().unwrap().entry_count, 1);
    fixture.editor.lock_application();
    let readonly = app.project("main").unwrap();
    assert!(readonly.edit_id.is_none());
    fixture.editor.unlock_application();
    for view in [result.view, readonly] {
        let encoded = serde_json::to_string(&view).unwrap();
        assert!(view.has_username && view.has_password);
        assert!(view.active_endpoint.unwrap().needs_password);
        for clear in ["fixture-user", "fixture-password", "vault:", &draft.edit_id] {
            assert!(!encoded.contains(clear));
        }
    }
    let persisted = AppProxyConfig::load_strict(&app.path).unwrap();
    assert!(persisted.password_ref.starts_with("vault:"));
    assert!(
        !fs::read_to_string(&app.path)
            .unwrap()
            .contains("fixture-password")
    );
    let resolved =
        crate::proxy::resolve_strict_with_db(&persisted, Some(&fixture.db), Some(&fixture.vault))
            .unwrap()
            .unwrap();
    assert_eq!(resolved.username, "fixture-user");
    assert_eq!(resolved.password, "fixture-password");
}

#[test]
fn a_saved_proxy_uses_its_actual_endpoint_without_exposing_a_session_id() {
    let f = Fixture::new();
    f.db.execute_batch(
        r#"CREATE TABLE sessions(id TEXT, session_type TEXT, host TEXT, port INTEGER, options_json TEXT);
           INSERT INTO sessions VALUES ('private-session','Proxy','proxy.example',8080,
           '{"proxyKind":"http","passwordRef":"vault:private"}');"#,
    ).unwrap();
    let app = f.app();
    let mut draft = edit(&app.project("main").unwrap());
    draft.mode = "session".into();
    let choices = app
        .edit("main", |book, owner, base| {
            book.options(
                &owner,
                base,
                &draft.edit_id,
                vec![(
                    "private-session".into(),
                    "Sample".into(),
                    "proxy.example".into(),
                    8080,
                )],
            )
        })
        .unwrap();
    draft.session_change = Some("private-session".into());
    assert!(app.propose("main", &draft).is_err());
    draft.session_change = Some(choices[0].id.clone());
    let proposal = app.propose("main", &draft).unwrap();
    let receipt = app.commit("main", &draft, &proposal).unwrap();
    assert_eq!(
        AppProxyConfig::load_strict(&app.path).unwrap().session_id,
        "private-session"
    );
    let encoded = serde_json::to_string(&receipt.view).unwrap();
    assert!(!encoded.contains("private-session") && !encoded.contains("vault:private"));
    let endpoint = receipt.view.active_endpoint.unwrap();
    assert_eq!((endpoint.kind.as_str(), endpoint.port), ("http", 8080));
    assert!(endpoint.needs_password);
}
