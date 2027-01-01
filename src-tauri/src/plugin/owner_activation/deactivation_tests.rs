use super::*;
use crate::{
    plugin::{LifecycleState, test_services::VaultHarness},
    runtime::profile::StartupMode,
};
use serde_json::json;

fn fixture() -> VaultHarness {
    let profile = VaultHarness::open_mode(
        tempfile::tempdir().unwrap(),
        StartupMode::ExclusiveModuleReview,
    );
    std::fs::create_dir_all(profile.registry.root()).unwrap();
    profile
}

fn original(cache: &Arc<PackageTrust>) -> Proof {
    Proof {
        cache: Arc::downgrade(cache),
        ..Proof::detached_verified(Target::Image)
    }
}

#[test]
fn r1476_image_deactivation_changes_only_the_original_explicit_true_preference() {
    let original = br#"{"calculator":false,"taoffice-pdf":true,"taoffice-image":true}"#;
    let (enabled, next) = evidence::preferences(original, Target::Image).unwrap();
    assert!(enabled);
    let disabled = evidence::disabled(&next, Target::Image).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&disabled).unwrap(),
        json!({
            "calculator":false,"taoffice-pdf":true,"taoffice-image":false
        })
    );
    let (now, reconstructed) = evidence::preferences(&disabled, Target::Image).unwrap();
    assert!(!now);
    assert_eq!(next, reconstructed);
    for bad in [
        "{}",
        r#"{"taoffice-image":false}"#,
        r#"{"taoffice-image":true,"taoffice-image":true}"#,
        r#"{"taoffice-image":true,"taoffice-\u0069mage":true}"#,
        r#"{"taoffice-image":1}"#,
        r#"{"taoffice-pdf":true}"#,
        r#"{"taoffice-image":true,"../other":false}"#,
    ] {
        assert!(evidence::disabled(bad.as_bytes(), Target::Image).is_err());
    }
}

#[test]
fn r1476_image_deactivation_rechecks_enabled_cache_signed_archive_pointer_tree_and_preference() {
    let cache = Arc::new(PackageTrust::default());
    let fresh = Arc::new(PackageTrust::default());
    let proof = original(&cache);
    assert!(proof.authorizes_disable(&original(&cache)));
    assert!(!proof.authorizes(&original(&cache)));
    for invalid in [
        original(&fresh),
        Proof {
            target: Target::Pdf,
            ..original(&cache)
        },
        Proof {
            enabled: false,
            ..original(&cache)
        },
        Proof {
            preference: [1; 32],
            ..original(&cache)
        },
        Proof {
            layout: [7; 32],
            ..original(&cache)
        },
        Proof {
            tree: [5; 32],
            ..original(&cache)
        },
        Proof {
            archive: "b".repeat(64),
            ..original(&cache)
        },
    ] {
        assert!(!proof.authorizes_disable(&invalid));
    }
    let pdf = Proof {
        target: Target::Pdf,
        ..original(&cache)
    };
    assert!(!pdf.authorizes_disable(&proof));
    assert!(pdf.authorizes_disable(&pdf));
    let same = original(&cache);
    drop(cache);
    assert!(!proof.authorizes_disable(&same));
}

#[test]
fn r1476_disabled_readback_rejects_a_new_scan_or_reenabled_then_disabled_copy() {
    let cache = Arc::new(PackageTrust::default());
    let fresh = Arc::new(PackageTrust::default());
    let proof = original(&cache);
    let mut end = original(&cache);
    end.enabled = false;
    assert!(!proof.observed_disabled(&end));
    end.preference = [8; 32];
    assert!(proof.observed_disabled(&end));
    assert!(!proof.observed_enabled(&end));
    end.cache = Arc::downgrade(&fresh);
    assert!(!proof.observed_disabled(&end));
    end.cache = Arc::downgrade(&cache);
    end.tree = [0; 32];
    assert!(!proof.observed_disabled(&end));
}

#[test]
fn r1476_registered_image_access_is_sticky_across_registry_clones_and_does_not_block_other_slugs() {
    let h = fixture();
    let registry = &h.registry;
    let clone = registry.clone();
    assert_eq!(
        registry.disable_eligibility(Target::Image),
        Eligibility::Available
    );
    clone.note_renderer_access(Target::Pdf.slug());
    assert_eq!(
        registry.disable_eligibility(Target::Image),
        Eligibility::Available
    );
    clone.note_renderer_access(Target::Image.slug());
    assert_eq!(
        registry.disable_eligibility(Target::Image),
        Eligibility::AlreadyUsed
    );
    drop(clone);
    assert_eq!(
        registry.disable_eligibility(Target::Image),
        Eligibility::AlreadyUsed
    );
    assert!(IdleRenderer::claim(registry, Target::Image).is_err());
}

#[test]
fn r1476_image_decision_can_neither_bypass_a_data_lease_nor_borrow_a_headless_lock() {
    for mode in [StartupMode::Desktop, StartupMode::Headless] {
        let h = VaultHarness::open_mode(tempfile::tempdir().unwrap(), mode);
        assert_eq!(
            h.registry.disable_eligibility(Target::Image),
            Eligibility::ExclusiveRequired
        );
    }
    let h = fixture();
    let profile = taomni_profile_locks::ProfileRoot::prepare(h.root.path()).unwrap();
    let slug = PluginSlug::parse(Target::Image.slug()).unwrap();
    let held = PluginDataLease::try_acquire(&profile, &slug).unwrap();
    assert_eq!(
        h.registry.disable_eligibility(Target::Image),
        Eligibility::Busy
    );
    drop(held);
    let guard = IdleRenderer::claim(&h.registry, Target::Image).unwrap();
    assert!(PluginDataLease::try_acquire(&profile, &slug).is_err());
    h.registry.note_renderer_access(Target::Image.slug());
    assert!(guard.ensure_current().is_err());
    drop(guard);
    assert!(PluginDataLease::try_acquire(&profile, &slug).is_ok());
}

#[test]
fn r1476_preview_does_not_borrow_a_busy_lifecycle_or_quiescing_registry() {
    let h = fixture();
    let lock = h.registry.lifecycle.lock().unwrap();
    assert_eq!(
        h.registry.disable_eligibility(Target::Image),
        Eligibility::Busy
    );
    drop(lock);
    h.registry.quiescence.store(1, Ordering::SeqCst);
    assert_eq!(
        h.registry.disable_eligibility(Target::Image),
        Eligibility::Busy
    );
    h.registry.quiescence.store(0, Ordering::SeqCst);
    assert_eq!(
        h.registry.disable_eligibility(Target::Image),
        Eligibility::Available
    );
}

#[test]
fn r1476_failed_state_publication_leaves_the_enabled_record_and_data_flags_unchanged() {
    let root = tempfile::tempdir().unwrap();
    let registry = PluginRegistry::new(root.path());
    let original = PluginRecord {
        manifest: serde_json::from_str(include_str!("../../../plugins/taoffice-image/module.json"))
            .unwrap(),
        state: LifecycleState::Enabled,
        reason: None,
        previous_version: None,
        rollback_until: None,
        data_retained: true,
    };
    let slug = Target::Image.slug();
    registry
        .records
        .write()
        .unwrap()
        .insert(slug.to_owned(), original.clone());
    let transition = registry.enabled_transition(&original, false, None).unwrap();
    assert!(transition.publish(|| Err(denied())).is_err());
    assert_eq!(registry.get(slug).unwrap(), original);
    let updated = registry
        .enabled_transition(&original, false, None)
        .unwrap()
        .publish(|| Ok(()))
        .unwrap();
    assert!(updated.data_retained);
    assert_eq!(updated.state, LifecycleState::Disabled);
    assert_eq!(updated.manifest, original.manifest);
    assert_eq!(registry.get(slug).unwrap(), updated);
}

const EDITORS: [Target; 4] = [Target::Word, Target::Ppt, Target::Visio, Target::Pdf];

#[test]
fn r2346_only_an_explicit_editor_preference_changes_and_its_installed_identity_must_match() {
    let enabled = json!({"taoffice-image":true, "taoffice-word":true, "taoffice-ppt":true,
                         "taoffice-visio":true, "taoffice-pdf":true, "other":false});
    let source = serde_json::to_vec(&enabled).unwrap();
    assert!(!Target::Pdf.editor_disable());
    for target in EDITORS {
        let disabled = evidence::disabled(&source, target).unwrap();
        let mut expected = enabled.clone();
        expected[target.slug()] = json!(false);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&disabled).unwrap(),
            expected
        );
        assert!(evidence::disabled(&disabled, target).is_err());
        assert!(evidence::disabled(br#"{"taoffice-image":true}"#, target).is_err());
        let cache = Arc::new(PackageTrust::default());
        let proof = |target| Proof {
            target,
            ..original(&cache)
        };
        let first = proof(target);
        assert!(first.authorizes_disable(&proof(target)));
        for other in RENDERERS.into_iter().filter(|v| *v != target) {
            assert!(!first.authorizes_disable(&proof(other)));
        }
        let mut after = proof(target);
        after.enabled = false;
        after.preference = [1; 32];
        assert!(first.observed_disabled(&after));
        after.archive = "b".repeat(64);
        assert!(!first.observed_disabled(&after));
    }
}

#[test]
fn r2346_each_editor_requires_its_own_unused_exclusive_data_lease_through_publication() {
    for mode in [StartupMode::Desktop, StartupMode::Headless] {
        let h = VaultHarness::open_mode(tempfile::tempdir().unwrap(), mode);
        for target in EDITORS {
            assert_eq!(
                h.registry.disable_eligibility(target),
                Eligibility::ExclusiveRequired
            );
        }
    }
    let h = fixture();
    let root = taomni_profile_locks::ProfileRoot::prepare(h.root.path()).unwrap();
    assert!(!Target::Image.editor_disable());
    for target in EDITORS {
        let slug = PluginSlug::parse(target.slug()).unwrap();
        let lease = PluginDataLease::try_acquire(&root, &slug).unwrap();
        assert_eq!(h.registry.disable_eligibility(target), Eligibility::Busy);
        drop(lease);
        assert_eq!(
            h.registry.disable_eligibility(target),
            Eligibility::Available
        );
        let idle = IdleRenderer::claim(&h.registry, target).unwrap();
        assert!(PluginDataLease::try_acquire(&root, &slug).is_err());
        h.registry.clone().note_renderer_access(target.slug());
        assert!(idle.ensure_current().is_err());
        drop(idle);
        assert_eq!(
            h.registry.disable_eligibility(target),
            Eligibility::AlreadyUsed
        );
    }
    assert_eq!(
        h.registry.disable_eligibility(Target::Image),
        Eligibility::Available
    );
}

#[test]
fn r2346_loading_reading_editing_or_starting_a_transfer_marks_only_that_editor_in_all_windows() {
    for (target, raw, ext) in [
        (
            Target::Pdf,
            include_str!("../../../plugins/taoffice-pdf/module.json"),
            "pdf",
        ),
        (
            Target::Word,
            include_str!("../../../plugins/taoffice-word/module.json"),
            "docx",
        ),
        (
            Target::Ppt,
            include_str!("../../../plugins/taoffice-ppt/module.json"),
            "pptx",
        ),
        (
            Target::Visio,
            include_str!("../../../plugins/taoffice-visio/module.json"),
            "drawio",
        ),
    ] {
        for probe in ["renderer", "read", "edit", "transfer"] {
            let h = fixture();
            let registry = h.registry.clone();
            let slug = target.slug();
            let version = target.version();
            registry.records.write().unwrap().insert(
                slug.to_owned(),
                PluginRecord {
                    manifest: serde_json::from_str(raw).unwrap(),
                    state: LifecycleState::Enabled,
                    reason: None,
                    previous_version: None,
                    rollback_until: None,
                    data_retained: true,
                },
            );
            assert_eq!(
                h.registry.disable_eligibility(target),
                Eligibility::Available
            );
            match probe {
                "renderer" => {
                    // No signed assembly is installed. Even this failed attempt sticks.
                    assert!(
                        registry
                            .frontend_asset(slug, version, "frontend/index.js")
                            .is_err()
                    );
                }
                "read" => {
                    let file = h.root.path().join(format!("example.{ext}"));
                    std::fs::write(&file, b"local fixture").unwrap();
                    crate::viewer::document_access::approved_path(
                        &registry,
                        &[],
                        file.to_str().unwrap(),
                        slug,
                        version,
                    )
                    .unwrap();
                }
                "edit" => {
                    let access = registry.with_document_access(slug, version, Ok).unwrap();
                    assert!(access.original && access.drafts);
                }
                _ => {
                    // Reach the transfer check but do not register or write a token.
                    assert!(
                        crate::plugin::transfer::write_chunk(&registry, slug, None, 1, b"x", None)
                            .is_err()
                    );
                }
            }
            drop(registry);
            assert_eq!(
                h.registry.disable_eligibility(target),
                Eligibility::AlreadyUsed,
                "{slug} {probe}"
            );
            for other in RENDERERS.into_iter().filter(|v| *v != target) {
                assert_eq!(
                    h.registry.disable_eligibility(other),
                    Eligibility::Available
                );
            }
        }
    }
}
