//! Matching signed artifacts and disposable account only. No desktop or
//! Worker IPC exposes this opt-in test path or its artifact environment.
use super::deactivation_tests::{client, disable};
use super::*;
use crate::{
    plugin::{LifecycleState, test_services::VaultHarness},
    runtime::profile::StartupMode,
};
use std::fs;
use taomni_profile_locks::{PluginDataLease, PluginSlug, ProfileRoot};

fn review(c: &Client) -> Value {
    let result = c.run(Action::ReviewDisable {}).unwrap();
    assert_eq!(result["result"]["status"], "reviewDisable");
    result
}

#[test]
#[ignore = "Isolated signed Image artifact, protected profile and real exclusive startup only"]
fn orchestration_native_owner_disable_requires_unused_signed_image_and_preserves_data() {
    assert_eq!(
        std::env::var("TAOMNI_OWNER_MODULE_QA").unwrap(),
        "isolated-signed-registry"
    );
    assert_eq!(std::env::var("TAOMNI_QA_EXCLUSIVE_IMAGE").unwrap(), "yes");
    let image = Target::Image;
    let package = super::hosted::artifact(image);
    for mode in [StartupMode::Desktop, StartupMode::ExclusiveModuleReview] {
        let h = VaultHarness::open_mode(tempfile::tempdir().unwrap(), mode);
        h.initialize();
        let registry = Arc::new(h.registry.clone());
        let profile = h.root.path().join("agent");
        crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
        let service =
            Arc::new(OrchestrationService::open_persistent(&profile, "hosted-disable").unwrap());
        service.attach_live_plugin_registry(registry.clone());
        registry.install_verified(&package).unwrap();
        registry.set_enabled(image.slug(), true).unwrap();
        let fresh = || client(service.clone(), registry.clone());
        let status = || registry.get(image.slug()).unwrap().state;
        let held = || {
            let root = ProfileRoot::prepare(h.root.path()).unwrap();
            PluginDataLease::try_acquire(&root, &PluginSlug::parse(image.slug()).unwrap()).unwrap()
        };
        if mode == StartupMode::Desktop {
            assert_eq!(
                fresh().run(Action::ReviewDisable {}).unwrap()["result"]["status"],
                "exclusiveRequired"
            );
            assert_eq!(status(), LifecycleState::Enabled);
            continue;
        }
        let data = registry.root().join(image.slug()).join("data");
        fs::create_dir_all(&data).unwrap();
        let marker = data.join("disposable-sentinel.txt");
        fs::write(&marker, b"preserve").unwrap();

        let c = fresh();
        let receipt = review(&c);
        assert_eq!(
            c.run(Action::CancelDisable {}).unwrap()["result"]["status"],
            "cancelledDisable"
        );
        assert!(c.run(disable(&receipt)).is_err());
        let c = fresh();
        let receipt = review(&c);
        registry.set_enabled(image.slug(), false).unwrap();
        registry.set_enabled(image.slug(), true).unwrap();
        assert!(c.run(disable(&receipt)).is_err());
        assert_eq!(status(), LifecycleState::Enabled);

        let c = fresh();
        let receipt = review(&c);
        let lease = held();
        assert_eq!(
            fresh().run(Action::ReviewDisable {}).unwrap()["result"]["status"],
            "busy"
        );
        assert!(c.run(disable(&receipt)).is_err());
        drop(lease);
        assert!(c.run(disable(&receipt)).is_err());
        assert_eq!(status(), LifecycleState::Enabled);

        let c = fresh();
        let receipt = review(&c);
        registry.scan().unwrap();
        assert!(c.run(disable(&receipt)).is_err());
        let c = fresh();
        let receipt = review(&c);
        service.on_vault_locked(now_ms()).unwrap();
        service.on_vault_unlocked();
        assert!(c.run(disable(&receipt)).is_err());
        assert_eq!(status(), LifecycleState::Enabled);

        let c = fresh();
        let receipt = review(&c);
        let script = registry
            .root()
            .join(image.slug())
            .join("versions")
            .join(image.version())
            .join("frontend/index.js");
        let original = fs::read(&script).unwrap();
        fs::write(&script, b"untrusted").unwrap();
        assert!(c.run(disable(&receipt)).is_err());
        assert_eq!(status(), LifecycleState::Enabled);
        fs::write(&script, original).unwrap();
        registry.scan().unwrap();

        let c = fresh();
        let receipt = review(&c);
        let result = c.run(disable(&receipt)).unwrap();
        assert_eq!(result["result"]["status"], "deactivated");
        assert_eq!(result["result"]["package"], receipt["result"]["package"]);
        assert!(c.run(disable(&receipt)).is_err());
        assert_eq!(status(), LifecycleState::Disabled);
        let verify = super::tests::client(service.clone(), registry.clone(), image);
        assert_eq!(
            verify.run(Action::Inspect {}).unwrap()["result"]["status"],
            "disabled"
        );
        assert_eq!(fs::read(&marker).unwrap(), b"preserve");
        let reopened = PluginRegistry::new(registry.root());
        reopened.scan().unwrap();
        assert_eq!(
            reopened.get(image.slug()).unwrap().state,
            LifecycleState::Disabled
        );
        assert!(
            registry
                .pin_frontend(image.slug(), image.version(), &["frontend/index.js"])
                .is_err()
        );
        drop(held());

        registry.set_enabled(image.slug(), true).unwrap();
        let c = fresh();
        let receipt = review(&c);
        // Resolve the actual signed package without executing scripts.
        let pin = registry
            .pin_frontend(image.slug(), image.version(), &["frontend/index.js"])
            .unwrap();
        assert!(c.run(disable(&receipt)).is_err());
        drop(pin);
        registry.scan().unwrap();
        assert_eq!(
            fresh().run(Action::ReviewDisable {}).unwrap()["result"]["status"],
            "alreadyUsed"
        );
        assert_eq!(status(), LifecycleState::Enabled);
        assert_eq!(fs::read(marker).unwrap(), b"preserve");
    }
    println!(
        "owner_module_disable signed=1 disabled=1 normal_denied=1 busy_denied=1 used_denied=1 cancelled=1 aba_denied=1 stale_denied=1 tamper_denied=1 lock_denied=1 replay_denied=1 reopened=1 retained=1"
    );
}

/// The signed PDF activation job supplies its own verified artifact. Use
/// a new profile each time so the editor has no open document sessions.
pub(super) fn verify_unused_pdf() {
    assert_eq!(
        std::env::var("TAOMNI_OWNER_MODULE_QA").as_deref(),
        Ok("isolated-signed-registry")
    );
    let target = Target::Pdf;
    let package = super::hosted::artifact(target);
    for mode in [StartupMode::Desktop, StartupMode::ExclusiveModuleReview] {
        let h = VaultHarness::open_mode(tempfile::tempdir().unwrap(), mode);
        h.initialize();
        let registry = Arc::new(h.registry.clone());
        let profile = h.root.path().join("agent");
        crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
        let service =
            Arc::new(OrchestrationService::open_persistent(&profile, "pdf-disable").unwrap());
        service.attach_live_plugin_registry(registry.clone());
        registry.install_verified(&package).unwrap();
        registry.set_enabled(target.slug(), true).unwrap();
        let fresh = || {
            let mut c = super::tests::client(service.clone(), registry.clone(), target);
            c.owner.intent = Intent::DisablePdf;
            c
        };
        let check = |c: &Client| c.run(Action::ReviewDisablePdf {}).unwrap();
        let submit = |c: &Client, v: &Value| {
            let mut command = super::deactivation_tests::command(v);
            command["type"] = json!("disablePdf");
            c.run(serde_json::from_value(command).unwrap())
        };
        let c = fresh();
        let ticket = check(&c);
        if mode == StartupMode::Desktop {
            assert_eq!(ticket["result"]["status"], "exclusiveRequired");
            assert_eq!(
                registry.get(target.slug()).unwrap().state,
                LifecycleState::Enabled
            );
            continue;
        }
        assert_eq!(ticket["result"]["status"], "reviewDisablePdf");
        let revoked = c.run(Action::CancelDisablePdf {}).unwrap();
        assert_eq!(revoked["result"]["status"], "cancelledDisablePdf");
        assert!(submit(&c, &ticket).is_err());
        let data = registry.root().join(target.slug()).join("data");
        fs::create_dir_all(&data).unwrap();
        let marker = data.join("disposable-sentinel.txt");
        fs::write(&marker, b"preserve").unwrap();
        let c = fresh();
        let ticket = check(&c);
        let root = ProfileRoot::prepare(h.root.path()).unwrap();
        let lease = PluginDataLease::try_acquire(&root, &PluginSlug::parse(target.slug()).unwrap())
            .unwrap();
        assert!(submit(&c, &ticket).is_err());
        drop(lease);
        assert!(submit(&c, &ticket).is_err());
        let c = fresh();
        let ticket = check(&c);
        let result = submit(&c, &ticket).unwrap();
        assert_eq!(result["result"]["status"], "deactivatedPdf");
        assert_eq!(result["result"]["package"], ticket["result"]["package"]);
        assert!(submit(&c, &ticket).is_err());
        let reopened = PluginRegistry::new(registry.root());
        reopened.scan().unwrap();
        assert_eq!(
            reopened.get(target.slug()).unwrap().state,
            LifecycleState::Disabled
        );
        assert_eq!(fs::read(&marker).unwrap(), b"preserve");
    }
}
