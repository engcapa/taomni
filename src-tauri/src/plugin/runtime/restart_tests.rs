//! Test the real restart admission boundary without launching an executable.

use super::*;
use tempfile::{TempDir, tempdir};
use verify::test_support::{manifest, verified_package, verified_package_with_files};

fn fixture() -> (TempDir, PluginRegistry, Arc<RuntimeHost>) {
    let root = tempdir().unwrap();
    let registry = PluginRegistry::new(root.path().join("plugins"));
    let mut module = manifest();
    module.platforms.insert(current_platform().into());
    registry
        .install_verified(&verified_package(&module))
        .unwrap();
    registry.set_enabled("mfa", true).unwrap();
    let runtime = attach(&registry);
    (root, registry, runtime)
}

fn attach(registry: &PluginRegistry) -> Arc<RuntimeHost> {
    let (directory, _, trust) = registry.host_location("mfa", "host").unwrap();
    let mut host = RuntimeHost::stopped_for_test(trust.manifest().clone());
    host.directory = directory;
    host.restart_trust = Some(trust);
    let runtime = Arc::new(host);
    registry
        .hosts
        .lock()
        .unwrap()
        .insert("mfa".into(), runtime.clone());
    runtime
}

#[test]
fn each_restart_authenticates_the_archive_signature_and_every_installed_byte() {
    let (_root, registry, runtime) = fixture();
    let check = || registry.guard_restart(&runtime).map(drop);
    check().unwrap();
    let (archive, signature) = verify::installed_proof_paths(&runtime.directory);
    for file in [
        archive,
        signature,
        runtime.directory.join("host"),
        runtime.directory.join("frontend/index.js"),
        runtime.directory.join("module.json"),
        runtime.directory.join("SHA256SUMS"),
    ] {
        let bytes = fs::read(&file).unwrap();
        let mut changed = bytes.clone();
        changed[0] ^= 1;
        fs::write(&file, changed).unwrap();
        assert!(check().is_err(), "modified {file:?}");
        fs::remove_file(&file).unwrap();
        assert!(check().is_err(), "missing {file:?}");
        fs::write(&file, bytes).unwrap();
        check().unwrap();
    }
    let extra = runtime.directory.join("unexpected.dll");
    fs::write(&extra, b"unsigned").unwrap();
    assert!(check().is_err());
    fs::remove_file(extra).unwrap();
    check().unwrap();
}

#[test]
fn even_a_signed_same_version_replacement_requires_fresh_activation() {
    let (root, registry, runtime) = fixture();
    let replacement =
        verified_package_with_files(&runtime.manifest, &[("host", b"replacement executable")]);
    fs::rename(&runtime.directory, root.path().join("original")).unwrap();
    let destination = install::ModuleInstaller::new(&registry.root)
        .stage_verified(&replacement)
        .unwrap();
    assert_eq!(destination, runtime.directory);
    assert_eq!(
        verify::verify_installed(&destination, current_platform()).unwrap(),
        runtime.manifest,
    );
    assert!(registry.current_runtime(&runtime));
    assert!(registry.guard_restart(&runtime).is_err());
    let replacement = attach(&registry);
    assert!(!registry.current_runtime(&runtime));
    assert!(registry.guard_restart(&replacement).is_ok());
}

#[test]
fn restart_rejects_a_different_valid_envelope_even_for_the_original_archive() {
    let (_root, registry, runtime) = fixture();
    let (_, signature) = verify::installed_proof_paths(&runtime.directory);
    let text = fs::read_to_string(&signature).unwrap();
    fs::write(&signature, text.replace('\n', "\r\n")).unwrap();
    assert!(registry.guard_restart(&runtime).is_ok());
    // Minisign leaves this label outside the signed bytes. A normal install
    // can validate the detached signature, but activation pins the envelope.
    let alternate = text.replace(
        "untrusted comment: unit fixture",
        "untrusted comment: replaced",
    );
    assert_ne!(text, alternate);
    fs::write(signature, alternate).unwrap();
    assert!(verify::verify_installed(&runtime.directory, current_platform()).is_ok());
    assert!(registry.guard_restart(&runtime).is_err());
}

#[test]
fn restart_rechecks_the_active_pointer_even_with_an_intact_old_version() {
    let (_root, registry, runtime) = fixture();
    let installer = install::ModuleInstaller::new(&registry.root);
    let mut next = runtime.manifest.clone();
    next.version = "1.1.0".into();
    installer.stage_verified(&verified_package(&next)).unwrap();
    installer.activate(&next.slug, &next.version).unwrap();
    assert!(verify::verify_installed(&runtime.directory, current_platform()).is_ok());
    assert!(registry.guard_restart(&runtime).is_err());
}

#[test]
fn restart_capability_does_not_survive_disable_reenable_uninstall_or_reinstall() {
    let (_root, registry, runtime) = fixture();
    assert!(registry.guard_restart(&runtime).is_ok());
    registry.set_enabled("mfa", false).unwrap();
    assert!(registry.guard_restart(&runtime).is_err());
    registry.set_enabled("mfa", true).unwrap();
    let restored = attach(&registry);
    assert!(registry.guard_restart(&runtime).is_err());
    assert!(registry.guard_restart(&restored).is_ok());
    registry.uninstall("mfa", false).unwrap();
    assert!(registry.guard_restart(&restored).is_err());
    registry
        .install_verified(&verified_package(&runtime.manifest))
        .unwrap();
    registry.set_enabled("mfa", true).unwrap();
    let reinstalled = attach(&registry);
    assert!(registry.guard_restart(&restored).is_err());
    assert!(registry.guard_restart(&reinstalled).is_ok());
}

#[cfg(unix)]
#[test]
fn a_symlink_to_an_identical_archive_cannot_authorize_restart() {
    let (root, registry, runtime) = fixture();
    let (archive, _) = verify::installed_proof_paths(&runtime.directory);
    let outside = root.path().join("saved");
    fs::rename(&archive, &outside).unwrap();
    std::os::unix::fs::symlink(outside, archive).unwrap();
    assert!(registry.guard_restart(&runtime).is_err());
}
