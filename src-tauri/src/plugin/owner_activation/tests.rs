//! Pure metadata and state transitions. No installation, host, Vault,
//! external fixture, or production permission needs to be exercised here.
use super::*;
use crate::plugin::{LifecycleState, ModuleManifest, install::ActivePointer};
use serde_json::json;

fn manifest(t: Target) -> ModuleManifest {
    let raw = match t {
        Target::Image => include_str!("../../../plugins/taoffice-image/module.json"),
        Target::Pdf => include_str!("../../../plugins/taoffice-pdf/module.json"),
        Target::Visio => include_str!("../../../plugins/taoffice-visio/module.json"),
        Target::Word => include_str!("../../../plugins/taoffice-word/module.json"),
        Target::Ppt => include_str!("../../../plugins/taoffice-ppt/module.json"),
    };
    serde_json::from_str(raw).unwrap()
}

#[test]
fn r1326_only_actual_reviewed_renderer_manifests_are_eligible() {
    let image = manifest(Target::Image);
    let pdf = manifest(Target::Pdf);
    assert_eq!(
        Target::Image.accepts(&image),
        current_platform() != "unsupported"
    );
    assert_eq!(
        Target::Pdf.accepts(&pdf),
        current_platform() != "unsupported"
    );
    assert!(!Target::Image.accepts(&pdf));
    assert!(!Target::Pdf.accepts(&image));
}

#[test]
fn r1326_host_commands_permissions_and_unreviewed_guards_fail_closed() {
    for target in [
        Target::Image,
        Target::Pdf,
        Target::Visio,
        Target::Word,
        Target::Ppt,
    ] {
        for (key, value) in [
            ("permissions", json!([])),
            ("permissions", json!([PERMISSION, "network.egress"])),
            (
                "entry",
                json!({"host":"other","frontend":target::ENTRY,"protocol":1}),
            ),
            (
                "entry",
                json!({"frontend":"frontend/unreviewed.js","protocol":1}),
            ),
            ("entry", json!({"frontend":target::ENTRY,"protocol":2})),
            ("commands", json!(["read"])),
            ("vaultFixedKeys", json!(["secret"])),
            ("tabs", json!([{"kind":"extra","title":"Other"}])),
            ("legacyTables", json!(["credentials"])),
            ("minCoreVersion", json!("1.0.0")),
            ("coreApiVersion", json!("2")),
            ("removalCandidate", json!(true)),
            ("status", json!("provisional")),
            ("dataSchemaVersion", json!(2)),
            ("dataDir", json!("plugins/other")),
            ("kind", json!("auth")),
            ("snapshot", json!("rpc")),
            ("version", json!("9.9.9")),
            ("id", json!("taomni-plugin-unreviewed")),
            ("platforms", json!([])),
        ] {
            let mut v = serde_json::to_value(manifest(target)).unwrap();
            v[key] = value;
            let modified: ModuleManifest = serde_json::from_value(v).unwrap();
            assert!(!target.accepts(&modified), "{key}");
        }
    }
}

#[test]
fn r1326_document_types_and_backup_paths_cannot_be_expanded() {
    for target in [
        Target::Image,
        Target::Pdf,
        Target::Visio,
        Target::Word,
        Target::Ppt,
    ] {
        let mut m = manifest(target);
        m.document.as_mut().unwrap().extensions.push("zip".into());
        assert!(!target.accepts(&m));
        m.document = None;
        assert!(!target.accepts(&m));
        let mut m = manifest(target);
        m.backup_paths
            .push(format!("plugins/{}/data/extra", target.slug()));
        assert!(!target.accepts(&m));
    }
    let mut pdf = manifest(Target::Pdf);
    pdf.backup_paths.clear();
    assert!(!Target::Pdf.accepts(&pdf));
}

#[test]
fn r1326_missing_installation_bad_records_and_implicit_disabled_are_not_consent() {
    let t = Target::Image;
    let mut record = PluginRecord {
        manifest: manifest(t),
        state: LifecycleState::Disabled,
        reason: None,
        previous_version: None,
        rollback_until: None,
        data_retained: false,
    };
    assert_eq!(
        t.matches(&record, false),
        current_platform() != "unsupported"
    );
    assert!(!t.matches(&record, true));
    record.reason = Some("invalid".into());
    assert!(!t.matches(&record, false));
    record.reason = None;
    for state in [
        LifecycleState::Enabled,
        LifecycleState::Installed,
        LifecycleState::Uninstalled,
    ] {
        record.state = state;
        assert!(!t.matches(&record, false));
    }
}

#[test]
fn r1326_one_preference_transition_preserves_every_other_module() {
    let explicit = br#"{"mail":true,"taoffice-image":false,"taoffice-pdf":false}"#;
    let (before, after) = evidence::preferences(explicit, Target::Pdf).unwrap();
    assert!(!before);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&after).unwrap(),
        json!({"mail":true,"taoffice-image":false,"taoffice-pdf":true})
    );
    assert!(evidence::preferences(&after, Target::Pdf).unwrap().0);
    assert!(!evidence::preferences(&after, Target::Image).unwrap().0);
}

#[test]
fn r1326_ambiguous_malformed_or_missing_preferences_are_rejected() {
    for data in [
        "{}",
        r#"{"other":false}"#,
        r#"{"taoffice-image":null}"#,
        r#"{"taoffice-image":0}"#,
        r#"{"taoffice-image":false,"taoffice-image":true}"#,
        r#"{"taoffice-image":true,"taoffice-\u0069mage":false}"#,
        r#"{"taoffice-image":false,"../other":true}"#,
        r#"{"taoffice-image":false} []"#,
    ] {
        assert!(evidence::preferences(data.as_bytes(), Target::Image).is_err());
    }
    assert!(evidence::preferences(&vec![b' '; 256 * 1024 + 1], Target::Image).is_err());
}

#[test]
fn r1326_pointer_requires_active_version_and_exact_original_record() {
    let target = Target::Image;
    let pointer = ActivePointer {
        active_version: Some(target.version().into()),
        ..Default::default()
    };
    let valid = br#"{"activeVersion":"0.2.5","previousVersion":null}"#;
    assert!(evidence::pointer_matches(valid, &pointer, target));
    assert!(!evidence::pointer_matches(valid, &pointer, Target::Pdf));
    for data in [
        "{}",
        r#"{"activeVersion":"0.2.5","activeVersion":"0.2.5"}"#,
        r#"{"activeVersion":"0.2.5","optional":true}"#,
        r#"{"activeVersion":"0.2.5","uninstalled":false}"#,
        r#"{"activeVersion":"0.2.5","previousVersion":"0.2.3"}"#,
        r#"{"activeVersion":"0.2.5","rollbackUntil":123}"#,
        r#"{"activeVersion":"0.2.5","previousVersion":"0.2.5"}"#,
        r#"{"activeVersion":"0.2.3"}"#,
    ] {
        assert!(!evidence::pointer_matches(
            data.as_bytes(),
            &pointer,
            target
        ));
    }
}

fn proof(cache: &Arc<PackageTrust>) -> Proof {
    Proof {
        cache: Arc::downgrade(cache),
        ..Proof::detached(Target::Image)
    }
}

#[test]
fn r1326_identical_payload_from_a_new_scan_cannot_use_the_old_approval() {
    let original = Arc::new(PackageTrust::default());
    let replaced = Arc::new(PackageTrust::default());
    let initial = proof(&original);
    assert!(initial.authorizes(&proof(&original)));
    assert!(!initial.authorizes(&proof(&replaced)));
    let same = proof(&original);
    drop(original);
    assert!(!initial.authorizes(&same));
}

#[test]
fn r1326_approval_binds_every_file_and_control_identity_before_publish() {
    let original = Arc::new(PackageTrust::default());
    let initial = proof(&original);
    for changed in [
        Proof {
            enabled: true,
            ..proof(&original)
        },
        Proof {
            preference: [9; 32],
            ..proof(&original)
        },
        Proof {
            layout: [9; 32],
            ..proof(&original)
        },
        Proof {
            tree: [9; 32],
            ..proof(&original)
        },
        Proof {
            archive: "b".repeat(64),
            ..proof(&original)
        },
        Proof {
            target: Target::Pdf,
            ..proof(&original)
        },
    ] {
        assert!(!initial.authorizes(&changed));
    }
}

#[test]
fn r1326_observed_enable_needs_new_preference_and_trust_but_the_same_signed_package() {
    let original = Arc::new(PackageTrust::default());
    let active = Arc::new(PackageTrust::default());
    let initial = proof(&original);
    let mut actual = Proof {
        enabled: true,
        preference: [8; 32],
        ..proof(&active)
    };
    assert!(initial.observed_enabled(&actual));
    actual.layout[0] += 1;
    assert!(!initial.observed_enabled(&actual));
    actual.layout = initial.layout;
    actual.tree[0] += 1;
    assert!(!initial.observed_enabled(&actual));
    actual.tree = initial.tree;
    actual.preference = initial.preference;
    assert!(!initial.observed_enabled(&actual));
    actual.preference = [8; 32];
    actual.cache = Arc::downgrade(&original);
    assert!(!initial.observed_enabled(&actual));
}

#[test]
fn r1326_unproven_installation_cannot_construct_a_real_transition() {
    let registry = PluginRegistry::new("unopened");
    let record = PluginRecord {
        manifest: manifest(Target::Image),
        state: LifecycleState::Disabled,
        reason: None,
        previous_version: None,
        rollback_until: None,
        data_retained: false,
    };
    registry
        .records
        .write()
        .unwrap()
        .insert(Target::Image.slug().into(), record.clone());
    assert!(registry.enabled_transition(&record, true, None).is_err());
    let mut changed = record.clone();
    changed.manifest.version = "other".into();
    assert!(registry.enabled_transition(&changed, false, None).is_err());
    let prepared = registry.enabled_transition(&record, false, None).unwrap();
    assert!(prepared.publish(|| Err(denied())).is_err());
    assert_eq!(
        registry.records.read().unwrap().get(Target::Image.slug()),
        Some(&record)
    );
}
