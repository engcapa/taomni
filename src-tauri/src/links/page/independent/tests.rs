use super::*;
use crate::proxy::editor::{Area, Book, Edit, Owner};

fn key() -> Key {
    Key {
        identity: Uuid::new_v4(),
        binding: Uuid::new_v4(),
    }
}

#[test]
fn sealed_records_are_immutable_and_survive_neither_tampering_nor_owner_substitution() {
    let tmp = tempfile::tempdir().unwrap();
    let vault = Vault::open(&tmp.path().join("vault.db")).unwrap();
    vault.init("browser-proxy-private-storage").unwrap();
    let record = Record {
        config: AppProxyConfig {
            enabled: true,
            username: "testing-user".into(),
            host: "proxy.example".into(),
            ..Default::default()
        },
        password: "synthetic-only".into(),
    };
    let a = key();
    assert_eq!(Key::parse(&a.name()), Some(a));
    assert!(Key::parse(&format!("../{}", a.name())).is_none());
    assert!(Key::parse(&format!("{}.part", a.name())).is_none());
    let folder = tmp.path();
    a.write(&vault, folder, &record).unwrap();
    let bytes = fs::read(folder.join(a.name())).unwrap();
    for term in ["testing-user", "synthetic-only", "proxy.example"] {
        assert!(!bytes.windows(term.len()).any(|v| v == term.as_bytes()));
    }
    assert!(a.write(&vault, folder, &record).is_err());
    assert_eq!(a.open(&vault, folder).unwrap().password, "synthetic-only");
    for changed in [
        Key {
            identity: Uuid::new_v4(),
            ..a
        },
        Key {
            binding: Uuid::new_v4(),
            ..a
        },
    ] {
        fs::write(folder.join(changed.name()), &bytes).unwrap();
        assert!(changed.open(&vault, folder).is_err());
    }
    fs::write(folder.join(a.name()), &bytes[2..]).unwrap();
    assert!(a.open(&vault, folder).is_err());
}

#[test]
fn shared_editor_does_not_forward_a_previous_password_to_a_new_endpoint_or_session() {
    let record = Record {
        config: AppProxyConfig {
            enabled: true,
            username: "fixture-user".into(),
            host: "proxy.example".into(),
            ..Default::default()
        },
        password: "fixture-password".into(),
    };
    let owner = Owner {
        area: Area::Browser,
        window: "instance".into(),
        generation: "generation".into(),
    };
    let mut book = Book::default();
    let base = record.editor_base();
    let view = book.view(owner.clone(), &base, true);
    let public = serde_json::to_string(&view).unwrap();
    assert!(view.has_password && view.has_username);
    assert!(!public.contains("fixture-"));
    let id = view.edit_id.unwrap();
    let mut edit: Edit = serde_json::from_value(json!({"editId":id,"enabled":true,
        "kind":"http","mode":"manual","host":"proxy.example","port":3128}))
    .unwrap();
    let apply = |book: &mut Book, edit: &Edit| {
        record
            .apply(book.plan(&owner, &base, edit).unwrap())
            .unwrap()
    };
    assert_eq!(apply(&mut book, &edit).password, record.password);
    edit.host = "other.example".into();
    let other = apply(&mut book, &edit);
    assert!(other.password.is_empty() && other.config.username.is_empty());
    edit.username_change = Some("new-name".into());
    edit.password_change = Some(
        book.stage_browser(&owner, &base, &edit, "only-new".into())
            .unwrap(),
    );
    let replaced = apply(&mut book, &edit);
    assert_eq!(replaced.password, "only-new");
    assert!(replaced.config.password_ref.is_empty());
    for retarget in ["host", "kind", "port", "user"] {
        let mut attempt = edit.clone();
        match retarget {
            "host" => attempt.host = "stale.example".into(),
            "kind" => attempt.kind = "socks5".into(),
            "port" => attempt.port = 3130,
            _ => attempt.username_change = Some("other-user".into()),
        }
        assert!(book.plan(&owner, &base, &attempt).is_err());
    }
    edit.mode = "session".into();
    edit.password_change = None;
    edit.session_change = Some("raw-database-id".into());
    assert!(book.plan(&owner, &base, &edit).is_err());
    let choices = book
        .options(
            &owner,
            &base,
            &id,
            vec![("row".into(), "test".into(), "proxy.test".into(), 8080)],
        )
        .unwrap();
    edit.session_change = Some(choices[0].id.clone());
    let session = apply(&mut book, &edit);
    assert!(session.password.is_empty() && session.config.username.is_empty());
    assert_eq!(session.config.session_id, "row");
    let wrong = Owner {
        window: "other".into(),
        ..owner.clone()
    };
    assert!(book.plan(&wrong, &base, &edit).is_err());
    book.clear();
    assert!(book.plan(&owner, &base, &edit).is_err());
}
