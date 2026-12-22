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
