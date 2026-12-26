use super::*;
use crate::browser::{identity::IdentityAction, store, tests::harness::Harness};
#[test]
fn real_mount_switch_preserves_source_tabs_config_and_history_without_leaking_events() {
    let h = Harness::new();
    let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    let a = rt
        .open_window(None, &h.db, &h.vault, "main", "physical", None, None, None)
        .unwrap();
    let sa = rt.service_for("main").unwrap();
    let default = a
        .binding
        .as_ref()
        .unwrap()
        .context
        .identity_id
        .clone()
        .unwrap();
    let directory = sa.identity_list().unwrap();
    let result = sa
        .identity_apply(
            None,
            "main",
            "createB",
            directory.revision,
            IdentityAction::Create {
                name: "Work".into(),
                avatar_ref: None,
                color: None,
            },
        )
        .unwrap();
    let b = result
        .directory
        .identities
        .iter()
        .find(|i| i.name == "Work")
        .unwrap()
        .id
        .clone();
    sa.apply_action(
        None,
        &h.db,
        &h.vault,
        "main",
        &a.lease_id,
        a.epoch,
        "add-tab",
        a.snapshot.revision,
        BrowserAction::Create {
            url: None,
            active: Some(true),
            pinned: None,
            background: None,
        },
    )
    .unwrap();
    sa.settings(&h.db, |db| {
        store::add_bookmark(db, "Only A", "https://a.example/")
    })
    .unwrap();
    let before = sa.browser_snapshot("main", &a.lease_id, a.epoch).unwrap();
    assert!(
        rt.activate(
            None,
            &h.db,
            &h.vault,
            "main",
            "stale",
            &b,
            "different-mount"
        )
        .is_err()
    );
    assert!(sa.owns_event_window("main"));
    let activated = rt
        .activate(None, &h.db, &h.vault, "main", "switchB", &b, "physical")
        .unwrap();
    let sb = rt.service_for("main").unwrap();
    assert!(!Arc::ptr_eq(&sa, &sb));
    assert!(sa.browser_snapshot("main", &a.lease_id, a.epoch).is_err());
    assert!(!sa.owns_event_window("main"));
    assert!(sb.owns_event_window("main"));
    assert_ne!(activated.binding.group_id, a.group_id);
    assert!(
        sb.settings(&h.db, store::list_bookmarks)
            .unwrap()
            .is_empty()
    );
    assert!(
        activated.snapshot.group.tabs.iter().all(|t| before
            .group
            .tabs
            .iter()
            .all(|u| u.id != t.id))
    );
    let replay = rt
        .activate(None, &h.db, &h.vault, "main", "switchB", &b, "physical")
        .unwrap();
    assert_eq!(replay, activated);
    let restarted = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    assert_eq!(
        restarted.service_for("main").unwrap().scoped_id(),
        Some(b.as_str())
    );
    let back = rt
        .activate(
            None, &h.db, &h.vault, "main", "switchA", &default, "physical",
        )
        .unwrap();
    assert_eq!(back.snapshot.group, before.group);
    assert_ne!(back.binding.lease_id, a.lease_id);
    assert_eq!(sa.settings(&h.db, store::list_bookmarks).unwrap().len(), 1);
    assert!(store::list_bookmarks(&h.db).unwrap().is_empty());
    assert!(rt.service_for("browser-unregistered").is_err());
}

#[test]
fn unopened_profile_vault_lock_is_inherited_without_opening_legacy_data() {
    let h = Harness::new();
    let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    rt.on_vault_locked();
    assert!(rt.all_services().is_empty());
    let s = rt.service_for("main").unwrap();
    assert!(s.lock().vault_locked);
    assert!(s.paths.browser_partition.is_some());
    assert!(!crate::browser::paths::key_path(&h.paths).exists());
}

#[test]
fn external_application_link_obeys_core_rules_and_never_falls_back_after_target_revocation() {
    use identity::{IdentityAction, routes::RouteSelector};
    let h = Harness::new();
    let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    let a = rt
        .open_window(None, &h.db, &h.vault, "main", "route", None, None, None)
        .unwrap();
    let dir = rt.service_for("main").unwrap().identity_list().unwrap();
    let b = rt
        .apply_directory(
            None,
            "main",
            "make-work",
            dir.revision,
            IdentityAction::Create {
                name: "B".into(),
                avatar_ref: None,
                color: None,
            },
        )
        .unwrap()
        .directory;
    let id = b
        .identities
        .iter()
        .find(|i| i.name == "B")
        .unwrap()
        .id
        .clone();
    let rules = rt
        .apply_directory(
            None,
            "main",
            "rule",
            b.revision,
            IdentityAction::PutRule {
                rule_id: None,
                selector: RouteSelector::ExactHost {
                    authority: "login.example:443".into(),
                },
                identity_id: id.clone(),
            },
        )
        .unwrap()
        .directory;
    let req = |n: &str| BrowserOpenRequest {
        request_id: n.into(),
        source: "markdown".into(),
        resource: OpenResource::Web {
            url: "https://login.example/fixture?private=test".into(),
        },
    };
    let first = rt
        .request_routed(None, &h.db, &h.vault, "main", req("app1"), None, None)
        .unwrap();
    assert_eq!(
        rt.service_for("main").unwrap().scoped_id(),
        Some(id.as_str())
    );
    assert_eq!(
        rt.request_routed(None, &h.db, &h.vault, "main", req("app1"), None, None)
            .unwrap(),
        first
    );
    let back = rt
        .activate(
            None,
            &h.db,
            &h.vault,
            "main",
            "back",
            &dir.default_id,
            "route",
        )
        .unwrap();
    assert_eq!(back.binding.group_id, a.group_id);
    // Persist a revoked target using the same pure catalog transition used by
    // the lifecycle coordinator; ensure the stale rule survives as a tombstone.
    rt.service_for("main")
        .unwrap()
        .identity_apply(
            None,
            "main",
            "disable",
            rules.revision,
            IdentityAction::Disable {
                identity_id: id.clone(),
            },
        )
        .unwrap();
    let before = rt
        .service_for("main")
        .unwrap()
        .browser_snapshot("main", &back.binding.lease_id, back.binding.epoch)
        .unwrap();
    let pending = rt
        .request_routed(None, &h.db, &h.vault, "main", req("app2"), None, None)
        .unwrap();
    assert_eq!(pending.disposition, OpenDisposition::Queued);
    assert_eq!(
        rt.service_for("main")
            .unwrap()
            .browser_snapshot("main", &back.binding.lease_id, back.binding.epoch)
            .unwrap()
            .group,
        before.group
    );
    let choices = rt.route_choices();
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].host, "login.example");
    assert!(!serde_json::to_string(&choices).unwrap().contains("private"));
    assert!(
        rt.answer_route(None, &h.db, &h.vault, &choices[0].token, Some(&id))
            .is_err()
    );
    assert!(
        rt.answer_route(
            None,
            &h.db,
            &h.vault,
            &choices[0].token,
            Some(&dir.default_id)
        )
        .unwrap()
        .is_some()
    );
    assert!(
        rt.answer_route(None, &h.db, &h.vault, &choices[0].token, None)
            .is_err()
    );
}

#[test]
fn retirement_ticket_binds_resource_revision_and_keeps_user_files() {
    let h = Harness::new();
    let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    rt.open_window(
        None,
        &h.db,
        &h.vault,
        "main",
        "impact-mount",
        None,
        None,
        None,
    )
    .unwrap();
    let dir = rt.service_for("main").unwrap().identity_list().unwrap();
    let res = rt
        .apply_directory(
            None,
            "main",
            "new-impact",
            dir.revision,
            IdentityAction::Create {
                name: "Retire".into(),
                avatar_ref: None,
                color: None,
            },
        )
        .unwrap();
    let rev = res.directory.revision;
    let id = res
        .directory
        .identities
        .iter()
        .find(|x| x.name == "Retire")
        .unwrap()
        .id
        .clone();
    let disable = || IdentityAction::Disable {
        identity_id: id.clone(),
    };
    assert!(
        rt.apply_authorized(None, "main", "unapproved", rev, disable(), None)
            .is_err()
    );
    let initial = rt.impact("main", &id, "disable").unwrap();
    assert!(initial.can_commit);
    assert!(
        rt.apply_authorized(
            None,
            "main",
            "wrong-op",
            rev,
            IdentityAction::Delete {
                identity_id: id.clone(),
                replacement_default_id: None
            },
            Some(&initial.token)
        )
        .is_err()
    );
    let staged = rt
        .activate(
            None,
            &h.db,
            &h.vault,
            "main",
            "retire-open",
            &id,
            "impact-mount",
        )
        .unwrap();
    let target = rt.service_for("main").unwrap();
    target
        .apply_action(
            None,
            &h.db,
            &h.vault,
            "main",
            &staged.binding.lease_id,
            staged.binding.epoch,
            "new-stale-tab",
            staged.snapshot.revision,
            BrowserAction::Create {
                url: None,
                active: Some(true),
                pinned: None,
                background: None,
            },
        )
        .unwrap();
    assert!(!rt.impact("main", &id, "disable").unwrap().can_commit);
    rt.activate(
        None,
        &h.db,
        &h.vault,
        "main",
        "retire-back",
        &dir.default_id,
        "impact-mount",
    )
    .unwrap();
    assert!(
        rt.apply_authorized(None, "main", "stale", rev, disable(), Some(&initial.token))
            .is_err()
    );
    let ticket = rt.impact("main", &id, "disable").unwrap();
    assert!(ticket.can_commit);
    assert!(ticket.tabs > 0);
    let res = rt
        .apply_authorized(
            None,
            "main",
            "confirmed-disable",
            rev,
            disable(),
            Some(&ticket.token),
        )
        .unwrap();
    assert!(res.accepted);
    assert!(
        rt.activate(
            None,
            &h.db,
            &h.vault,
            "main",
            "blocked",
            &id,
            "impact-mount"
        )
        .is_err()
    );
    let res = rt
        .apply_directory(
            None,
            "main",
            "reenable",
            res.directory.revision,
            IdentityAction::Enable {
                identity_id: id.clone(),
            },
        )
        .unwrap();
    let p = identity::storage::identities_root(&h.paths).join(&id);
    let outside = h.paths.data.join("saved-user-document.txt");
    std::fs::write(&outside, b"finished user file").unwrap();
    std::fs::write(p.join("unowned-file.txt"), b"must not delete").unwrap();
    let ticket = rt.impact("main", &id, "delete").unwrap();
    let deleted = rt
        .apply_authorized(
            None,
            "main",
            "confirmed-delete",
            res.directory.revision,
            IdentityAction::Delete {
                identity_id: id.clone(),
                replacement_default_id: None,
            },
            Some(&ticket.token),
        )
        .unwrap();
    assert!(deleted.directory.cleanup_pending.contains(&id));
    assert!(rt.retry_cleanup(None, "main", &id).is_err());
    assert!(p.join("unowned-file.txt").is_file());
    std::fs::remove_file(p.join("unowned-file.txt")).unwrap();
    let cleaned = rt.retry_cleanup(None, "main", &id).unwrap();
    assert!(!cleaned.cleanup_pending.contains(&id));
    assert!(!p.exists());
    assert_eq!(std::fs::read(outside).unwrap(), b"finished user file");
}

#[test]
fn global_proxy_review_changes_if_a_second_identity_opens_before_save() {
    use crate::proxy::AppProxyConfig;
    let h = Harness::new();
    let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    let path = h.paths.data.join("proxy-settings-fixture.json");
    let old = AppProxyConfig::default();
    old.save(&path).unwrap();
    let mut new = old.clone();
    new.enabled = true;
    new.mode = "manual".into();
    new.host = "fixture.example".into();
    new.port = 8844;
    rt.open_window(
        None,
        &h.db,
        &h.vault,
        "main",
        "global-guard",
        None,
        None,
        None,
    )
    .unwrap();
    let a = rt
        .proxy_preflight_all("main", &h.db, Some(&new), Some(&old), &path)
        .unwrap()
        .unwrap();
    assert_eq!(
        rt.proxy_preflight_all("main", &h.db, Some(&new), Some(&old), &path)
            .unwrap()
            .unwrap()
            .token,
        a.token
    );
    assert!(
        rt.proxy_preflight_all(
            "browser-detached-fixture",
            &h.db,
            Some(&new),
            Some(&old),
            &path
        )
        .is_err()
    );
    let directory = rt.service_for("main").unwrap().identity_list().unwrap();
    let res = rt
        .apply_directory(
            None,
            "main",
            "new-global",
            directory.revision,
            IdentityAction::Create {
                name: "Later".into(),
                avatar_ref: None,
                color: None,
            },
        )
        .unwrap();
    let id = &res
        .directory
        .identities
        .iter()
        .find(|x| x.name == "Later")
        .unwrap()
        .id;
    rt.activate(
        None,
        &h.db,
        &h.vault,
        "main",
        "switch-global",
        id,
        "global-guard",
    )
    .unwrap();
    assert!(
        rt.save_proxy_all("main", &h.db, &new, &path, Some(&a.token))
            .is_err()
    );
    assert_eq!(AppProxyConfig::load_strict(&path).unwrap(), old);
    let rechecked = rt
        .proxy_preflight_all("main", &h.db, Some(&new), Some(&old), &path)
        .unwrap()
        .unwrap();
    assert_ne!(a.token, rechecked.token);
    assert!(
        rt.save_proxy_all("main", &h.db, &new, &path, Some(&rechecked.token))
            .unwrap()
    );
    assert_eq!(AppProxyConfig::load_strict(&path).unwrap(), new);
}
