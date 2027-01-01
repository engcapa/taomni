//! Trusted, opt-in hosted profile only. Never reachable from desktop IPC.
//! Real signed installation, preference, Vault, rollback witnesses and
//! restarted registry. No document, remote account or host call is used.
use super::*;
use crate::plugin::{
    LifecycleState, current_platform, data_contract, test_services::VaultHarness,
    verify::VerifiedPackage,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

pub(super) fn artifact(target: Target) -> VerifiedPackage {
    let var = match target {
        Target::Image => "TAOMNI_SIGNED_IMAGE_PACKAGE_DIR",
        Target::Pdf => "TAOMNI_SIGNED_PDF_PACKAGE_DIR",
        Target::Visio => "TAOMNI_SIGNED_VISIO_PACKAGE_DIR",
        Target::Word => "TAOMNI_SIGNED_WORD_PACKAGE_DIR",
        Target::Ppt => "TAOMNI_SIGNED_PPT_PACKAGE_DIR",
    };
    let dir = PathBuf::from(env::var_os(var).expect("isolated signed package"));
    let meta = fs::symlink_metadata(&dir).unwrap();
    assert!(dir.is_absolute() && meta.is_dir() && !data_contract::is_link(&meta));
    let file = |name: &str, limit: u64| {
        assert_eq!(Path::new(name).file_name().unwrap(), name);
        let path = dir.join(name);
        let m = fs::symlink_metadata(&path).unwrap();
        assert!(m.is_file() && !data_contract::is_link(&m) && m.len() <= limit);
        path
    };
    let receipt: Value =
        serde_json::from_slice(&fs::read(file("provenance.json", 65536)).unwrap()).unwrap();
    let source = env::var("TAOMNI_SIGNED_DOCUMENT_SOURCE_SHA").unwrap();
    assert!(source.len() == 40 && source.bytes().all(|b| b.is_ascii_hexdigit()));
    for (field, expected) in [
        ("schema", "taomni.plugin-package.v1"),
        ("sourceSha", source.as_str()),
        ("trust", "plugins.updater.pubkey"),
        ("coreApiVersion", "1"),
        ("platform", current_platform()),
        ("slug", target.slug()),
        ("id", target.id()),
        ("version", target.version()),
    ] {
        assert_eq!(receipt[field], expected);
    }
    let archive = file(receipt["archive"].as_str().unwrap(), 192 * 1024 * 1024);
    assert_eq!(receipt["size"], fs::metadata(&archive).unwrap().len());
    let signature =
        fs::read_to_string(file(receipt["signature"].as_str().unwrap(), 16384)).unwrap();
    let package = VerifiedPackage::from_offline(&archive, &signature, current_platform()).unwrap();
    assert_eq!(
        package.archive_sha256(),
        receipt["sha256"].as_str().unwrap()
    );
    assert_eq!(package.manifest().slug, target.slug());
    package
}

fn review(c: &Client) -> Value {
    let view = c.run(Action::Review {}).unwrap();
    assert_eq!(view["result"]["status"], "review");
    view
}

#[test]
#[ignore = "trusted signed Image and PDF packages, isolated Vault, native profile only"]
fn orchestration_native_owner_activation_requires_original_signed_disabled_renderer() {
    verify_activations(&[Target::Image, Target::Pdf]);
    super::deactivation_hosted::verify_unused_pdf();
}

#[test]
#[ignore = "trusted signed Visio package, isolated Vault, native profile only"]
fn orchestration_native_owner_activation_requires_original_signed_visio_renderer() {
    verify_activations(&[Target::Visio]);
}

#[test]
#[ignore = "trusted signed Word package, isolated Vault, native profile only"]
fn orchestration_native_owner_activation_requires_original_signed_word_renderer() {
    verify_activations(&[Target::Word]);
}

#[test]
#[ignore = "trusted signed PowerPoint package, isolated Vault, native profile only"]
fn orchestration_native_owner_activation_requires_original_signed_ppt_renderer() {
    verify_activations(&[Target::Ppt]);
}

fn verify_activations(targets: &[Target]) {
    assert_eq!(
        env::var("TAOMNI_OWNER_MODULE_QA").unwrap(),
        "isolated-signed-registry"
    );
    let h = VaultHarness::new();
    h.initialize();
    let registry = Arc::new(h.registry.clone());
    let profile = h.root.path().join("agent");
    crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
    let service =
        Arc::new(OrchestrationService::open_persistent(&profile, "hosted-activation").unwrap());
    service.attach_live_plugin_registry(registry.clone());
    for &target in targets {
        let p = artifact(target);
        registry.install_verified(&p).unwrap();
        registry.set_enabled(target.slug(), false).unwrap();
    }
    for (position, &target) in targets.iter().enumerate() {
        let fresh = || super::tests::client(service.clone(), registry.clone(), target);
        let cancelled = fresh();
        let first = review(&cancelled);
        assert_eq!(
            cancelled.run(Action::Cancel {}).unwrap()["result"]["status"],
            "cancelled"
        );
        assert!(
            cancelled
                .run(Action::Enable {
                    approval: super::tests::approval(&first)
                })
                .is_err()
        );
        assert_eq!(
            registry.get(target.slug()).unwrap().state,
            LifecycleState::Disabled
        );

        let changed = fresh();
        let first = review(&changed);
        registry.set_enabled(target.slug(), true).unwrap();
        registry.set_enabled(target.slug(), false).unwrap();
        assert!(
            changed
                .run(Action::Enable {
                    approval: super::tests::approval(&first)
                })
                .is_err()
        );
        let moved = fresh();
        let first = review(&moved);
        registry.scan().unwrap();
        assert!(
            moved
                .run(Action::Enable {
                    approval: super::tests::approval(&first)
                })
                .is_err()
        );

        let signing = fresh();
        let first = review(&signing);
        let installed = registry
            .root()
            .join(target.slug())
            .join("versions")
            .join(target.version());
        let script = installed.join("frontend/index.js");
        let copy = fs::read(&script).unwrap();
        fs::write(&script, b"tampered").unwrap();
        assert!(
            signing
                .run(Action::Enable {
                    approval: super::tests::approval(&first)
                })
                .is_err()
        );
        assert_eq!(
            registry.get(target.slug()).unwrap().state,
            LifecycleState::Disabled
        );
        fs::write(&script, &copy).unwrap();
        registry.scan().unwrap();

        let locked = fresh();
        let first = review(&locked);
        service.on_vault_locked(now_ms()).unwrap();
        service.on_vault_unlocked();
        assert!(
            locked
                .run(Action::Enable {
                    approval: super::tests::approval(&first)
                })
                .is_err()
        );

        let c = fresh();
        let first = review(&c);
        let enabled = c
            .run(Action::Enable {
                approval: super::tests::approval(&first),
            })
            .unwrap();
        assert_eq!(enabled["result"]["status"], "activated");
        assert_eq!(enabled["result"]["package"], first["result"]["package"]);
        assert!(
            c.run(Action::Enable {
                approval: super::tests::approval(&first)
            })
            .is_err()
        );
        assert_eq!(
            c.run(Action::Inspect {}).unwrap()["result"]["status"],
            "enabled"
        );
        let reopened = PluginRegistry::new(registry.root());
        reopened.scan().unwrap();
        assert_eq!(
            reopened.get(target.slug()).unwrap().state,
            LifecycleState::Enabled
        );
        for (i, other) in targets.iter().enumerate() {
            let expected = if i <= position {
                LifecycleState::Enabled
            } else {
                LifecycleState::Disabled
            };
            assert_eq!(reopened.get(other.slug()).unwrap().state, expected);
        }
    }
    let n = targets.len();
    println!(
        "owner_module_activation signed={n} enabled={n} cancelled={n} aba_denied={n} stale_denied={n} tamper_denied={n} lock_denied={n} replay_denied={n} reopened={n}"
    );
}
