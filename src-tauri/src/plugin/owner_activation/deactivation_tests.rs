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
    let disabled = evidence::image_disabled(&next).unwrap();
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
        assert!(evidence::image_disabled(bad.as_bytes()).is_err());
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
    assert!(!pdf.authorizes_disable(&pdf));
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
    assert_eq!(registry.image_disable_eligibility(), Eligibility::Available);
    clone.note_image_access(Target::Pdf.slug());
    assert_eq!(registry.image_disable_eligibility(), Eligibility::Available);
    clone.note_image_access(Target::Image.slug());
    assert_eq!(
        registry.image_disable_eligibility(),
        Eligibility::AlreadyUsed
    );
    drop(clone);
    assert_eq!(
        registry.image_disable_eligibility(),
        Eligibility::AlreadyUsed
    );
    assert!(IdleImage::claim(registry).is_err());
}

#[test]
fn r1476_image_decision_can_neither_bypass_a_data_lease_nor_borrow_a_headless_lock() {
    for mode in [StartupMode::Desktop, StartupMode::Headless] {
        let h = VaultHarness::open_mode(tempfile::tempdir().unwrap(), mode);
        assert_eq!(
            h.registry.image_disable_eligibility(),
            Eligibility::ExclusiveRequired
        );
    }
    let h = fixture();
    let profile = taomni_profile_locks::ProfileRoot::prepare(h.root.path()).unwrap();
    let slug = PluginSlug::parse(Target::Image.slug()).unwrap();
    let held = PluginDataLease::try_acquire(&profile, &slug).unwrap();
    assert_eq!(h.registry.image_disable_eligibility(), Eligibility::Busy);
    drop(held);
    let guard = IdleImage::claim(&h.registry).unwrap();
    assert!(PluginDataLease::try_acquire(&profile, &slug).is_err());
    h.registry.note_image_access(Target::Image.slug());
    assert!(guard.ensure_current().is_err());
    drop(guard);
    assert!(PluginDataLease::try_acquire(&profile, &slug).is_ok());
}

#[test]
fn r1476_preview_does_not_borrow_a_busy_lifecycle_or_quiescing_registry() {
    let h = fixture();
    let lock = h.registry.lifecycle.lock().unwrap();
    assert_eq!(h.registry.image_disable_eligibility(), Eligibility::Busy);
    drop(lock);
    h.registry.quiescence.store(1, Ordering::SeqCst);
    assert_eq!(h.registry.image_disable_eligibility(), Eligibility::Busy);
    h.registry.quiescence.store(0, Ordering::SeqCst);
    assert_eq!(
        h.registry.image_disable_eligibility(),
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
