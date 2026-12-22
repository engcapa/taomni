//! Headless tests for the TASK-P0 identity, capability and decision foundation.

use super::super::model::*;
use super::super::store::now_ms;
use super::super::tests::harness::Harness;
use super::access::SESSION_DECISION_TTL_MS;
use super::storage::{directory_path, identities_root};
use super::types::*;
use serde::Deserialize;
use std::sync::{Arc, Condvar, Mutex as StdMutex};
use std::time::Duration;

fn apply_identity(
    h: &Harness,
    request_id: &str,
    expected: u64,
    action: IdentityAction,
) -> Result<IdentityApplyResult, BrowserError> {
    h.service
        .identity_apply(None, "main", request_id, expected, action)
}

fn create_identity(
    h: &Harness,
    action_expected: u64,
    name: &str,
    request_id: &str,
) -> (String, u64) {
    let result = apply_identity(
        h,
        request_id,
        action_expected,
        IdentityAction::Create {
            name: name.into(),
            avatar_ref: None,
            color: None,
        },
    )
    .unwrap();
    assert!(result.accepted);
    let created = result
        .directory
        .identities
        .iter()
        .find(|identity| identity.name == name)
        .unwrap()
        .id
        .clone();
    (created, result.directory.revision)
}

#[test]
fn blank_profile_creates_one_default_identity_and_partition() {
    let h = Harness::new();
    let first = h.service.identity_list().unwrap();
    assert_eq!(first.identities.len(), 1);
    assert_eq!(first.revision, 1);
    let identity = &first.identities[0];
    assert_eq!(identity.id, first.default_id);
    assert_eq!(identity.name, "Default");
    assert_eq!(identity.state, IdentityState::Active);
    assert!(identity.is_default);
    assert_eq!(identity.revision, 1);
    // List returns summaries without sensitive fields.
    let json = serde_json::to_value(&first).unwrap();
    assert!(json["identities"][0].get("sites").is_none());
    assert!(json["identities"][0].get("downloadsPath").is_none());
    // Partition skeleton exists under browser/identities, not legacy roots.
    let partition = identities_root(&h.paths).join(&identity.id);
    assert!(partition.join("private").is_dir());
    assert!(partition.join("sites").is_dir());
    assert!(directory_path(&h.paths).is_file());
    let again = h.service.identity_list().unwrap();
    assert_eq!(again, first);
}

#[test]
fn legacy_profile_data_is_not_read_migrated_or_deleted() {
    let h = Harness::new();
    let legacy_private = h.paths.data.join("browser").join("private");
    let legacy_site = h
        .paths
        .data
        .join("browser")
        .join("sites")
        .join(&h.generation);
    std::fs::create_dir_all(&legacy_private).unwrap();
    std::fs::create_dir_all(&legacy_site).unwrap();
    let marker_file = legacy_private.join("legacy.marker");
    let site_file = legacy_site.join("Cookies");
    std::fs::write(&marker_file, b"legacy-private-bytes").unwrap();
    std::fs::write(&site_file, b"legacy-site-bytes").unwrap();

    let list = h.service.identity_list().unwrap();
    assert_eq!(list.identities.len(), 1);
    assert_eq!(
        std::fs::read(&marker_file).unwrap(),
        b"legacy-private-bytes"
    );
    assert_eq!(std::fs::read(&site_file).unwrap(), b"legacy-site-bytes");
    assert!(identities_root(&h.paths).is_dir());
    assert_eq!(h.service.identity_list().unwrap(), list);
    // The legacy environment stays untouched by identity creation/listing.
    let legacy_entries: Vec<String> = std::fs::read_dir(&legacy_private)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(legacy_entries, vec!["legacy.marker".to_string()]);
    assert_eq!(
        std::fs::read(&marker_file).unwrap(),
        b"legacy-private-bytes"
    );
    assert_eq!(std::fs::read(&site_file).unwrap(), b"legacy-site-bytes");
}

#[test]
fn identity_apply_validates_conflicts_dedupes_and_enforces_invariants() {
    let h = Harness::new();
    let initial = h.service.identity_list().unwrap();
    let first_id = initial.default_id.clone();

    let created = apply_identity(
        &h,
        "req-create-1",
        1,
        IdentityAction::Create {
            name: "  Work  ".into(),
            avatar_ref: Some("avatar://work".into()),
            color: Some("#336699".into()),
        },
    )
    .unwrap();
    assert!(created.accepted && !created.conflict);
    assert_eq!(created.directory.revision, 2);
    let work = created
        .directory
        .identities
        .iter()
        .find(|identity| identity.name == "Work")
        .unwrap()
        .clone();
    assert_eq!(work.avatar_ref.as_deref(), Some("avatar://work"));
    assert!(!work.is_default);

    // Repeating the same request id returns the identical cached result.
    let replay = apply_identity(
        &h,
        "req-create-1",
        1,
        IdentityAction::Create {
            name: "Ignored".into(),
            avatar_ref: None,
            color: None,
        },
    )
    .unwrap();
    assert_eq!(replay, created);

    // Stale expected revision returns a conflict with the latest directory.
    let conflict = apply_identity(
        &h,
        "req-stale",
        1,
        IdentityAction::Create {
            name: "Stale".into(),
            avatar_ref: None,
            color: None,
        },
    )
    .unwrap();
    assert!(!conflict.accepted && conflict.conflict);
    assert_eq!(conflict.directory.revision, 2);

    // Validation errors include the original request id and retryability.
    let invalid = apply_identity(
        &h,
        "req-bad-name",
        2,
        IdentityAction::Create {
            name: "   ".into(),
            avatar_ref: None,
            color: None,
        },
    )
    .unwrap_err();
    assert_eq!(invalid.code, ErrorCode::PolicyDenied);
    assert_eq!(invalid.detail_id.as_deref(), Some("identity-name"));
    assert_eq!(invalid.request_id.as_deref(), Some("req-bad-name"));
    assert!(!invalid.retryable);

    let edited = apply_identity(
        &h,
        "req-edit",
        2,
        IdentityAction::Edit {
            identity_id: work.id.clone(),
            name: Some("Work 2".into()),
            avatar_ref: None,
            color: None,
        },
    )
    .unwrap();
    assert_eq!(edited.directory.revision, 3);
    let edited_work = edited
        .directory
        .identities
        .iter()
        .find(|identity| identity.id == work.id)
        .unwrap();
    assert_eq!(edited_work.name, "Work 2");
    assert_eq!(edited_work.revision, 2);

    // Default identity cannot be disabled; disabled identity cannot be default.
    let disable_default = apply_identity(
        &h,
        "req-disable-default",
        3,
        IdentityAction::Disable {
            identity_id: first_id.clone(),
        },
    )
    .unwrap_err();
    assert_eq!(
        disable_default.detail_id.as_deref(),
        Some("identity-default")
    );
    let disabled = apply_identity(
        &h,
        "req-disable",
        3,
        IdentityAction::Disable {
            identity_id: work.id.clone(),
        },
    )
    .unwrap();
    assert_eq!(disabled.directory.revision, 4);
    assert_eq!(
        disabled
            .directory
            .identities
            .iter()
            .find(|identity| identity.id == work.id)
            .unwrap()
            .state,
        IdentityState::Disabled
    );
    let set_disabled = apply_identity(
        &h,
        "req-set-disabled",
        4,
        IdentityAction::SetDefault {
            identity_id: work.id.clone(),
        },
    )
    .unwrap_err();
    assert_eq!(set_disabled.detail_id.as_deref(), Some("identity-disabled"));
    let enabled = apply_identity(
        &h,
        "req-enable",
        4,
        IdentityAction::Enable {
            identity_id: work.id.clone(),
        },
    )
    .unwrap();
    assert_eq!(enabled.directory.revision, 5);
    let set_default = apply_identity(
        &h,
        "req-set-default",
        5,
        IdentityAction::SetDefault {
            identity_id: work.id.clone(),
        },
    )
    .unwrap();
    assert_eq!(set_default.directory.default_id, work.id);
    assert_eq!(set_default.directory.revision, 6);

    // Deleting the default needs an active replacement; the last identity stays.
    let no_replacement = apply_identity(
        &h,
        "req-delete-no-replacement",
        6,
        IdentityAction::Delete {
            identity_id: work.id.clone(),
            replacement_default_id: None,
        },
    )
    .unwrap_err();
    assert_eq!(
        no_replacement.detail_id.as_deref(),
        Some("identity-replacement")
    );
    let deleted = apply_identity(
        &h,
        "req-delete",
        6,
        IdentityAction::Delete {
            identity_id: work.id.clone(),
            replacement_default_id: Some(first_id.clone()),
        },
    )
    .unwrap();
    assert_eq!(deleted.directory.identities.len(), 1);
    assert_eq!(deleted.directory.default_id, first_id);
    let last = apply_identity(
        &h,
        "req-delete-last",
        7,
        IdentityAction::Delete {
            identity_id: first_id,
            replacement_default_id: None,
        },
    )
    .unwrap_err();
    assert_eq!(last.detail_id.as_deref(), Some("identity-last"));
}

#[test]
fn activation_rotates_lease_and_returns_binding_and_first_snapshot() {
    let h = Harness::new();
    let mount = h.open_main();
    let binding = mount.binding.clone().expect("binding on mount");
    assert_eq!(binding.lease_id, mount.lease_id);
    assert_eq!(binding.epoch, mount.epoch);
    assert_eq!(binding.group_id, mount.group_id);
    let first_id = binding.context.identity_id.clone().unwrap();
    let old_lease = super::super::tests::harness::LeaseRef::from_mount(&mount);
    let (second_id, _) = create_identity(&h, 1, "Work", "req-create");
    let activated = h
        .service
        .identity_activate(None, "main", "req-activate", &second_id, "mount-main")
        .unwrap();
    assert_eq!(
        activated.binding.context.identity_id.as_deref(),
        Some(second_id.as_str())
    );
    assert_eq!(activated.binding.context.kind, BrowserContextKind::Regular);
    assert_eq!(activated.binding.group_id, mount.group_id);
    assert_eq!(activated.binding.window_label, "main");
    assert_ne!(activated.binding.lease_id, old_lease.lease_id);
    assert_eq!(
        activated.snapshot.revision,
        activated.snapshot.revision.max(mount.snapshot.revision)
    );
    assert_eq!(activated.snapshot.group.id, mount.snapshot.group.id);
    assert!(!activated.snapshot.group.tabs.is_empty());
    // Old binding requests are now stale.
    let stale_snapshot = h
        .service
        .browser_snapshot("main", &old_lease.lease_id, old_lease.epoch)
        .unwrap_err();
    assert_eq!(stale_snapshot.code, ErrorCode::StaleOwner);
    let stale_apply = h
        .service
        .apply_action(
            None,
            &h.db,
            &h.vault,
            "main",
            &old_lease.lease_id,
            old_lease.epoch,
            "req-old-focus",
            0,
            BrowserAction::Focus {
                target: "chrome".into(),
                tab_id: None,
            },
        )
        .unwrap_err();
    assert_eq!(stale_apply.code, ErrorCode::StaleOwner);
    assert_eq!(
        h.service
            .lock()
            .identity
            .binding_for("main")
            .unwrap()
            .context
            .identity_id
            .as_deref(),
        Some(second_id.as_str())
    );
    // The same request id replays the identical result.
    let replay = h
        .service
        .identity_activate(None, "main", "req-activate", &second_id, "mount-main")
        .unwrap();
    assert_eq!(replay, activated);
    // Older identity id is still present in the directory.
    assert!(
        h.service
            .identity_list()
            .unwrap()
            .identities
            .iter()
            .any(|item| item.id == first_id)
    );
}

#[test]
fn delayed_target_initialization_keeps_original_snapshot_visible() {
    let h = Harness::new();
    let mount = h.open_main();
    let first_id = mount
        .binding
        .as_ref()
        .unwrap()
        .context
        .identity_id
        .clone()
        .unwrap();
    let (second_id, _) = create_identity(&h, 1, "Work", "req-create");
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let gate = Arc::new((StdMutex::new(false), Condvar::new()));
    let gate_hook = gate.clone();
    h.service.test.lock().unwrap().identity_prepare = Some(Arc::new(move |_id| {
        let _ = started_tx.send(());
        let (lock, cvar) = &*gate_hook;
        let mut ready = lock.lock().unwrap();
        while !*ready {
            ready = cvar.wait(ready).unwrap();
        }
        Ok(())
    }));
    let service = h.service.clone();
    let target = second_id.clone();
    let handle = std::thread::spawn(move || {
        service.identity_activate(None, "main", "req-delayed", &target, "mount-main")
    });
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    // While target initialization is pending, the original binding/snapshot remains.
    let original = h
        .service
        .browser_snapshot("main", &mount.lease_id, mount.epoch)
        .unwrap();
    assert_eq!(original.revision, mount.snapshot.revision);
    assert_eq!(original.group.id, mount.snapshot.group.id);
    assert_eq!(
        h.service
            .lock()
            .identity
            .binding_for("main")
            .unwrap()
            .context
            .identity_id
            .as_deref(),
        Some(first_id.as_str())
    );
    let still_operable = h
        .service
        .apply_action(
            None,
            &h.db,
            &h.vault,
            "main",
            &mount.lease_id,
            mount.epoch,
            "req-during-delay",
            0,
            BrowserAction::Focus {
                target: "chrome".into(),
                tab_id: None,
            },
        )
        .unwrap();
    assert!(still_operable.accepted);
    {
        let (lock, cvar) = &*gate;
        let mut ready = lock.lock().unwrap();
        *ready = true;
        cvar.notify_all();
    }
    let activated = handle.join().unwrap().unwrap();
    assert_eq!(
        activated.binding.context.identity_id.as_deref(),
        Some(second_id.as_str())
    );
    assert_eq!(activated.snapshot.group.id, mount.snapshot.group.id);
}

#[test]
fn failed_target_initialization_preserves_original_window_and_errors_include_request() {
    let h = Harness::new();
    let mount = h.open_main();
    let first_id = mount
        .binding
        .as_ref()
        .unwrap()
        .context
        .identity_id
        .clone()
        .unwrap();
    let (second_id, _) = create_identity(&h, 1, "Work", "req-create");
    h.service.test.lock().unwrap().identity_prepare = Some(Arc::new(|_id| {
        Err(BrowserError::new(ErrorCode::Unavailable, true).detail("identity-init-failed"))
    }));
    let error = h
        .service
        .identity_activate(None, "main", "req-fail", &second_id, "mount-main")
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Unavailable);
    assert_eq!(error.detail_id.as_deref(), Some("identity-init-failed"));
    assert_eq!(error.request_id.as_deref(), Some("req-fail"));
    assert!(error.retryable);
    let binding = h
        .service
        .lock()
        .identity
        .binding_for("main")
        .cloned()
        .unwrap();
    assert_eq!(
        binding.context.identity_id.as_deref(),
        Some(first_id.as_str())
    );
    assert_eq!(binding.lease_id, mount.lease_id);
    // The original lease stays operable and the snapshot is unchanged.
    let snapshot = h
        .service
        .browser_snapshot("main", &mount.lease_id, mount.epoch)
        .unwrap();
    assert_eq!(snapshot.revision, mount.snapshot.revision);
    assert_eq!(snapshot.group.id, mount.snapshot.group.id);
    let focused = h
        .service
        .apply_action(
            None,
            &h.db,
            &h.vault,
            "main",
            &mount.lease_id,
            mount.epoch,
            "req-after-fail",
            0,
            BrowserAction::Focus {
                target: "chrome".into(),
                tab_id: None,
            },
        )
        .unwrap();
    assert!(focused.accepted);
    let after = h
        .service
        .browser_snapshot("main", &mount.lease_id, mount.epoch)
        .unwrap();
    assert!(!after.group.tabs.is_empty());
}

#[test]
fn identity_change_event_only_targets_bound_windows_and_carries_revision() {
    let h = Harness::new();
    let main = h.open_main();
    let detached = h.open_window("browser-1", "mount-det", None);
    h.service
        .browser_release(None, "browser-1", &detached.lease_id, detached.epoch)
        .unwrap();
    let _ = h.events();
    apply_identity(
        &h,
        "req-create",
        1,
        IdentityAction::Create {
            name: "Work".into(),
            avatar_ref: None,
            color: None,
        },
    )
    .unwrap();
    let events = h.events();
    let identity_events: Vec<_> = events
        .iter()
        .filter(|event| event.name == "browser://identity-change")
        .collect();
    assert_eq!(identity_events.len(), 1);
    assert_eq!(identity_events[0].target, "main");
    assert_eq!(
        identity_events[0].payload,
        serde_json::json!({ "revision": 2 })
    );
    // Only bound main window receives it; released detached window does not.
    assert!(events.iter().all(|event| event.target != "browser-1"));
    assert_eq!(main.binding.unwrap().window_label, "main");
}

#[test]
fn decision_resolve_only_handles_core_pending_items() {
    let h = Harness::new();
    let mount = h.open_main();
    let identity_id = mount
        .binding
        .as_ref()
        .unwrap()
        .context
        .identity_id
        .clone()
        .unwrap();
    let pending =
        |request_id: &str, window: &str, ids: Vec<String>, expires_at: u64| PendingDecision {
            request_id: request_id.into(),
            window: window.into(),
            subject: AccessSubject::site("https://example.test"),
            capability: "clipboard".into(),
            identity_ids: ids,
            expires_at,
        };

    // Unknown request id is not fabricated.
    let unknown = h
        .service
        .decision_resolve("main", "dec-unknown", DecisionChoice::Allow, None)
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    assert_eq!(unknown.request_id.as_deref(), Some("dec-unknown"));

    let now = now_ms();
    h.service.register_pending_decision(pending(
        "dec-1",
        "main",
        vec![identity_id.clone()],
        now + 60_000,
    ));
    let resolved = h
        .service
        .decision_resolve(
            "main",
            "dec-1",
            DecisionChoice::Allow,
            Some(DecisionScope::Session),
        )
        .unwrap();
    assert_eq!(resolved.status, DecisionResolveStatus::Resolved);
    let decision = resolved.decision.unwrap();
    assert_eq!(decision.request_id, "dec-1");
    assert_eq!(decision.window, "main");
    assert_eq!(decision.capability, "clipboard");
    assert_eq!(decision.identity_ids, vec![identity_id.clone()]);
    // Resolution, not issuance, starts the TTL. The pure access tests
    // also assert the exact expiry for an injected resolution timestamp.
    let expires = decision.expires_at.unwrap();
    assert!(
        (now + SESSION_DECISION_TTL_MS..=now_ms() + SESSION_DECISION_TTL_MS).contains(&expires)
    );
    // Duplicate submission is discarded with a retry entry, not re-applied.
    let duplicate = h
        .service
        .decision_resolve("main", "dec-1", DecisionChoice::Deny, None)
        .unwrap();
    assert_eq!(duplicate.status, DecisionResolveStatus::Discarded);
    assert_eq!(
        duplicate.reason.as_deref(),
        Some("decision-already-resolved")
    );
    assert_eq!(duplicate.retry_entry.as_deref(), Some("new-request"));

    h.service.register_pending_decision(pending(
        "dec-expired",
        "main",
        vec![identity_id.clone()],
        now.saturating_sub(1),
    ));
    let expired = h
        .service
        .decision_resolve("main", "dec-expired", DecisionChoice::Allow, None)
        .unwrap();
    assert_eq!(expired.status, DecisionResolveStatus::Discarded);
    assert_eq!(expired.reason.as_deref(), Some("decision-expired"));
    assert_eq!(expired.retry_entry.as_deref(), Some("new-request"));

    h.service.register_pending_decision(pending(
        "dec-other",
        "browser-1",
        vec![identity_id.clone()],
        now + 60_000,
    ));
    let wrong_window = h
        .service
        .decision_resolve("main", "dec-other", DecisionChoice::Allow, None)
        .unwrap_err();
    assert_eq!(wrong_window.code, ErrorCode::PolicyDenied);
    assert_eq!(wrong_window.detail_id.as_deref(), Some("decision-window"));

    h.service.register_pending_decision(pending(
        "dec-old-id",
        "main",
        vec!["idn-old".into()],
        now + 60_000,
    ));
    let changed = h
        .service
        .decision_resolve("main", "dec-old-id", DecisionChoice::Allow, None)
        .unwrap();
    assert_eq!(changed.status, DecisionResolveStatus::Discarded);
    assert_eq!(changed.reason.as_deref(), Some("decision-identity-changed"));
    assert_eq!(changed.retry_entry.as_deref(), Some("reopen-identity"));

    h.service.register_pending_decision(PendingDecision {
        request_id: "dec-plugin".into(),
        window: "main".into(),
        subject: AccessSubject::plugin("taomni.mail"),
        capability: "download".into(),
        identity_ids: vec![identity_id.clone()],
        expires_at: now + 60_000,
    });
    let plugin = h
        .service
        .decision_resolve(
            "main",
            "dec-plugin",
            DecisionChoice::Deny,
            Some(DecisionScope::Persistent),
        )
        .unwrap();
    let plugin_decision = plugin.decision.unwrap();
    assert_eq!(plugin_decision.subject.kind, AccessSubjectKind::Plugin);
    assert_eq!(plugin_decision.subject.id, "taomni.mail");
    assert_eq!(plugin_decision.expires_at, None);

    h.service.register_pending_decision(pending(
        "dec-closed",
        "main",
        vec![identity_id],
        now + 60_000,
    ));
    h.service
        .browser_release(None, "main", &mount.lease_id, mount.epoch)
        .unwrap();
    let closed = h
        .service
        .decision_resolve("main", "dec-closed", DecisionChoice::Allow, None)
        .unwrap();
    assert_eq!(closed.status, DecisionResolveStatus::Discarded);
    assert_eq!(closed.reason.as_deref(), Some("decision-window-closed"));
    assert_eq!(closed.retry_entry.as_deref(), Some("reopen-window"));
}

#[test]
fn directory_persists_and_new_windows_bind_the_selected_default() {
    let mut h = Harness::new();
    let (work_id, _) = create_identity(&h, 1, "Work", "req-create");
    let selected = apply_identity(
        &h,
        "req-default",
        2,
        IdentityAction::SetDefault {
            identity_id: work_id.clone(),
        },
    )
    .unwrap();
    assert_eq!(selected.directory.revision, 3);
    h.restart();
    let loaded = h.service.identity_list().unwrap();
    assert_eq!(loaded, selected.directory);
    let mount = h.open_main();
    let binding = mount.binding.unwrap();
    assert_eq!(
        binding.context.identity_id.as_deref(),
        Some(work_id.as_str())
    );
}

#[test]
fn wire_contracts_keep_old_payloads_parseable() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct LegacyMount {
        lease_id: String,
        epoch: u64,
        group_id: String,
        _caps: Caps,
        _snapshot: BrowserSnapshot,
    }
    let h = Harness::new();
    let mount = h.open_main();
    let json = serde_json::to_value(&mount).unwrap();
    assert_eq!(json["binding"]["context"]["kind"], "regular");
    assert!(json["binding"]["context"]["identityId"].is_string());
    assert!(json["binding"]["mountId"].is_string());
    assert!(
        json["caps"]["capabilities"]
            .as_array()
            .is_some_and(|items| !items.is_empty())
    );
    let legacy: LegacyMount = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(legacy.lease_id, mount.lease_id);
    assert_eq!(legacy.epoch, mount.epoch);
    assert_eq!(legacy.group_id, mount.group_id);
    // Serialized summaries use camelCase and omit absent optional fields.
    let list = h.service.identity_list().unwrap();
    let summary = serde_json::to_value(&list.identities[0]).unwrap();
    assert!(summary.get("isDefault").is_some());
    assert!(summary.get("avatarRef").is_none());
    assert!(summary.get("color").is_none());
    // Legacy mount JSON without `binding` still parses into the current model.
    let mut without_binding = json;
    without_binding.as_object_mut().unwrap().remove("binding");
    let parsed: BrowserMount = serde_json::from_value(without_binding).unwrap();
    assert!(parsed.binding.is_none());
}
