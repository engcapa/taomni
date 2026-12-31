use super::*;

#[test]
fn core_book_share_preserves_one_edit_owner_and_clears_all_clones() {
    let core = BookOwner::default();
    let adapter = core.clone();
    let base = configured();
    let owner = owner(Area::Application);
    let view = core.lock().view(owner.clone(), &base, true);
    let mut edit = edit(&view);
    let staged = adapter
        .lock()
        .stage(&owner, &base, &edit.edit_id, "fixture".into())
        .unwrap();
    edit.password_change = Some(staged);
    assert!(
        core.lock()
            .plan(&owner, &base, &edit)
            .unwrap()
            .secret
            .is_some()
    );
    assert!(
        BookOwner::default()
            .lock()
            .plan(&owner, &base, &edit)
            .is_err()
    );
    core.clear();
    assert_eq!(
        adapter.lock().plan(&owner, &base, &edit).err().as_deref(),
        Some("proxy-editor-stale")
    );
    assert_ne!(
        adapter.lock().view(owner, &base, true).edit_id,
        view.edit_id
    );
}
fn owner(area: Area) -> Owner {
    Owner {
        area,
        window: "main".into(),
        generation: "version-1".into(),
    }
}
#[test]
fn application_is_the_only_native_editor_scope() {
    assert_eq!(
        serde_json::from_str::<Area>(r#""application""#).unwrap(),
        Area::Application
    );
    for retired in ["web", "local-html", "browser", ""] {
        assert!(serde_json::from_value::<Area>(serde_json::json!(retired)).is_err());
    }
}

fn configured() -> AppProxyConfig {
    AppProxyConfig {
        enabled: true,
        host: "proxy.example".into(),
        username: "synthetic-user".into(),
        password_ref: "vault:synthetic-ref".into(),
        session_id: "synthetic-row".into(),
        ..Default::default()
    }
}
fn edit(v: &View) -> Edit {
    Edit {
        edit_id: v.edit_id.clone().unwrap(),
        enabled: v.enabled,
        mode: v.mode.clone(),
        kind: v.kind.clone(),
        host: v.host.clone(),
        port: v.port,
        username_change: None,
        password_change: None,
        session_change: None,
    }
}
#[test]
fn projection_and_opaque_choices_never_contain_stored_username_ref_or_session_id() {
    let c = configured();
    let o = owner(Area::Application);
    let mut b = Book::default();
    let v = b.view(o.clone(), &c, true);
    let w = serde_json::to_string(&v).unwrap();
    for t in ["synthetic-", "password_ref", "session_id", "vault:"] {
        assert!(!w.contains(t))
    }
    assert!(v.has_username && v.has_password && v.has_session);
    assert!(b.view(o.clone(), &c, false).edit_id.is_none());
    let mut e = edit(&v);
    let rows = b
        .options(
            &o,
            &c,
            &e.edit_id,
            vec![(
                "private-row".into(),
                "QA".into(),
                "proxy.example".into(),
                3128,
            )],
        )
        .unwrap();
    assert!(
        !serde_json::to_string(&rows)
            .unwrap()
            .contains("private-row")
    );
    e.session_change = Some(rows[0].id.clone());
    assert_eq!(b.plan(&o, &c, &e).unwrap().config.session_id, "private-row");
    e.session_change = Some("private-row".into());
    assert!(b.plan(&o, &c, &e).is_err());
}
#[test]
fn edit_keeps_exact_route_credentials_only_and_binds_baseline_owner_and_stage() {
    let c = configured();
    let mut b = Book::default();
    let o = owner(Area::Application);
    let v = b.view(o.clone(), &c, true);
    let mut e = edit(&v);
    assert_eq!(b.plan(&o, &c, &e).unwrap().config, c);
    let other_profile = Owner {
        generation: "another-profile".into(),
        ..o.clone()
    };
    assert!(b.plan(&other_profile, &c, &e).is_err());
    assert!(b.plan(&o, &AppProxyConfig::default(), &e).is_err());
    e.host = "other.example".into();
    let cfg = b.plan(&o, &c, &e).unwrap().config;
    assert!(cfg.username.is_empty() && cfg.password_ref.is_empty());
    let t = b.stage(&o, &c, &e.edit_id, "synthetic-new".into()).unwrap();
    e.password_change = Some(t.clone());
    assert!(b.plan(&o, &c, &e).unwrap().secret.is_some());
    b.discard(&o, &c, &e.edit_id, &t).unwrap();
    assert!(b.plan(&o, &c, &e).is_err());
    e.password_change = None;
    e.host = "user@proxy.example".into();
    assert!(b.plan(&o, &c, &e).is_err());
}

#[test]
fn independent_temporary_stages_and_replaced_baselines_do_not_renew_old_handles() {
    let c = configured();
    let o = owner(Area::Application);
    let mut b = Book::default();
    let v = b.view(o.clone(), &c, true);
    let mut e = edit(&v);
    let one = b.stage(&o, &c, &e.edit_id, "fixture-one".into()).unwrap();
    let two = b.stage(&o, &c, &e.edit_id, "fixture-two".into()).unwrap();
    b.discard(&o, &c, &e.edit_id, &two).unwrap();
    e.password_change = Some(one);
    assert!(b.plan(&o, &c, &e).is_ok());
    for _ in 0..7 {
        b.stage(&o, &c, &e.edit_id, "fixture".into()).unwrap();
    }
    assert!(b.stage(&o, &c, &e.edit_id, "excess".into()).is_err());
    let changed = AppProxyConfig {
        host: "other.example".into(),
        ..c.clone()
    };
    b.view(o.clone(), &changed, true);
    let later = b.view(o.clone(), &c, true);
    assert_ne!(later.edit_id, v.edit_id);
    assert!(b.plan(&o, &c, &e).is_err());
}
