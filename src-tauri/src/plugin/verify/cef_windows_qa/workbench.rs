//! Exercise the complete, independently signed module, including the real
//! SDK host and renderer. The second envelope is an installer-only update.
use super::*;

fn prepare(root: &Path, name: &str, version: &str) -> (VerifiedPackage, SignatureVerifier) {
    let public = std::env::var("TAOMNI_CEF_QA_PUBLIC").unwrap();
    let path = root.join(format!("{name}.taomni-plugin"));
    let signature = root.join(format!("{name}.minisig"));
    for file in [&path, &signature] {
        require_file(&fs::symlink_metadata(file).unwrap()).unwrap();
    }
    let detached = fs::read_to_string(signature).unwrap();
    let sha = std::env::var(format!("TAOMNI_CEF_QA_{}", name.to_ascii_uppercase())).unwrap();
    let verifier = SignatureVerifier::pinned_workbench(&public, &sha).unwrap();
    assert!(
        SignatureVerifier::release_key()
            .unwrap()
            .verify_file(&mut File::open(&path).unwrap(), &detached)
            .is_err()
    );
    let package =
        VerifiedPackage::prepare(&path, &detached, host_platform(), &verifier, None).unwrap();
    assert_eq!(package.archive_sha256(), sha);
    assert_eq!(package.manifest().version, version);
    (package, verifier)
}

#[test]
#[ignore = "requires the complete signed installation and a fresh isolated Windows QA desktop"]
fn install_upgrade_and_rollback() {
    let root = run_root();
    let profile = root.join("com.taomni.app.qa");
    let (base, original_key) = prepare(&root, "workbench", "0.1.0");
    fs::create_dir(&profile).unwrap();
    let installer = ModuleInstaller::new(profile.join("plugins"));
    let first = installer.stage_verified(&base).unwrap();
    let pointer = installer.activate(SLUG, "0.1.0").unwrap();
    let data = installer.root().join(SLUG).join("data");
    fs::create_dir(&data).unwrap();
    let sentinel = data.join("qa-retained");
    fs::write(&sentinel, b"retained").unwrap();
    let verify = |path: &Path, key: &SignatureVerifier, package: &VerifiedPackage| {
        assert_eq!(
            &verify_installed_with(path, host_platform(), key).unwrap(),
            package.manifest()
        );
        assert_eq!(fs::read(&sentinel).unwrap(), b"retained");
    };
    verify(&first, &original_key, &base);
    println!("TAOMNI_WORKBENCH_INSTALLED {}", base.archive_sha256());
    let (update, update_key) = prepare(&root, "upgrade", "0.1.1-qa.1");
    let file = update.directory().join("runtime/taomni_browser.dll");
    let content = fs::read(&file).unwrap();
    fs::write(&file, b"not the verified payload").unwrap();
    assert!(installer.stage_verified(&update).is_err());
    assert_eq!(installer.active_pointer(SLUG).unwrap(), pointer);
    fs::write(&file, content).unwrap();
    let second = installer.stage_verified(&update).unwrap();
    assert!(verify_installed_with(&second, host_platform(), &original_key).is_err());
    verify(&second, &update_key, &update);
    let next = installer.activate(SLUG, "0.1.1-qa.1").unwrap();
    assert_eq!(next.previous_version.as_deref(), Some("0.1.0"));
    assert_eq!(next.active_version.as_deref(), Some("0.1.1-qa.1"));
    println!("TAOMNI_WORKBENCH_UPGRADED {}", update.archive_sha256());
    let rolled = installer.rollback(SLUG).unwrap();
    assert_eq!(rolled.active_version.as_deref(), Some("0.1.0"));
    assert_eq!(rolled.previous_version.as_deref(), Some("0.1.1-qa.1"));
    assert_eq!(installer.active_pointer(SLUG).unwrap(), rolled);
    verify(&first, &original_key, &base);
    println!("TAOMNI_WORKBENCH_RESTORED {}", base.archive_sha256());
}
