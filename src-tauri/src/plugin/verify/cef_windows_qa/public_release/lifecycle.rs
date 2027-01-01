//! Opt-in, offline Windows rehearsal. Exercise two independently built hosts
//! through the real installer and profile handshake without opening a page.
use super::*;
use crate::plugin::verify::{compare_versions, validate_candidate_version};
use serde_json::{Value, json};
use std::cmp::Ordering;
use std::time::{Duration, Instant};

fn check_host(
    profile: &ProfileRoot,
    expected: &ModuleManifest,
    verifier: &SignatureVerifier,
    previous: Option<&str>,
    settings: Option<&Value>,
) -> Value {
    // Reopen the pointer from disk for every launch, including after rollback.
    let installer = ModuleInstaller::new(profile.path().join("plugins"));
    let pointer = installer.active_pointer(SLUG).unwrap();
    assert_eq!(pointer.previous_version.as_deref(), previous);
    let version = pointer.active_version.as_deref().unwrap();
    assert_eq!(version, expected.version);
    let directory = installer.version_dir(SLUG, version).unwrap();
    let manifest = verify_installed_with(&directory, host_platform(), verifier).unwrap();
    assert_eq!(&manifest, expected);
    let config = HostProfileConfig::new(
        profile.clone(),
        PluginSlug::parse(SLUG).unwrap(),
        crate::runtime::generation::current(profile.path()).unwrap(),
    );
    let mut host = start_host(config, &manifest, &directory);
    let mut state = host.invoke("browser/state", Some(json!({}))).unwrap();
    assert_eq!(state["version"], version);
    assert_eq!(state["engine"], "ready");
    if let Some(saved) = settings {
        assert_eq!(&state["settings"], saved);
    } else {
        let change = json!({
            "identityId": state["settings"]["profile"]["defaultId"],
            "hostInstance": state["hostInstance"], "revision": state["revision"],
            "edit": {"action":"create", "name":"Upgrade rehearsal"}
        });
        state = host.invoke("browser/edit", Some(change)).unwrap();
        assert_eq!(
            state["settings"]["profile"]["identities"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }
    host.stop_confirmed(Instant::now() + Duration::from_secs(8))
        .unwrap();
    println!("Confirmed browser host {version}, prior {previous:?}");
    state["settings"].take()
}

#[test]
#[ignore = "requires paired browser_upgrade_rehearsal archives and pinned Windows hosts"]
fn browser_release_upgrade_rollback() {
    let root = rehearsal_root();
    let initial = root.join("initial");
    let upgrade = root.join("upgrade");
    assert_eq!(
        fs::read(initial.join("test-only/browser.pub")).unwrap(),
        fs::read(upgrade.join("test-only/browser.pub")).unwrap()
    );
    let (first, verifier) = verified_at(&initial);
    let (second, _) = verified_at(&upgrade);
    for (package, variable) in [
        (&first, "TAOMNI_BROWSER_RELEASE_HOST_SHA256"),
        (&second, "TAOMNI_BROWSER_UPGRADE_HOST_SHA256"),
    ] {
        assert_eq!(
            package.checksums[windows_release::HOST],
            std::env::var(variable).unwrap()
        );
        println!(
            "{} {}",
            package.manifest().version,
            package.archive_sha256()
        );
    }
    assert_ne!(
        first.checksums[windows_release::HOST],
        second.checksums[windows_release::HOST]
    );
    let old = first.manifest().version.as_str();
    let new = second.manifest().version.as_str();
    assert_eq!(compare_versions(old, new).unwrap(), Ordering::Less);

    let temp = tempfile::tempdir_in(&root).unwrap();
    let profile = ProfileRoot::prepare(&temp.path().join("com.taomni.app.qa")).unwrap();
    let installer = ModuleInstaller::new(profile.path().join("plugins"));
    let base = installer.stage_verified(&first).unwrap();
    installer.activate(SLUG, old).unwrap();
    let settings = check_host(&profile, first.manifest(), &verifier, None, None);
    let preferences = installer.root().join(SLUG).join("data/preferences.json");
    let saved = fs::read(&preferences).unwrap();
    assert!(!saved.is_empty());
    validate_candidate_version(Some(old), new, false).unwrap();
    let next = installer.stage_verified(&second).unwrap();
    assert_eq!(
        &verify_installed_with(&next, host_platform(), &verifier).unwrap(),
        second.manifest()
    );
    let upgraded = installer.activate(SLUG, new).unwrap();
    check_host(
        &profile,
        second.manifest(),
        &verifier,
        Some(old),
        Some(&settings),
    );
    assert_eq!(fs::read(&preferences).unwrap(), saved);
    assert!(validate_candidate_version(Some(new), old, false).is_err());
    assert_eq!(installer.active_pointer(SLUG).unwrap(), upgraded);

    // Check a corrupt rollback target before authorizing the pointer switch.
    let index = base.join(windows_release::INDEX);
    let original = fs::read(&index).unwrap();
    fs::write(&index, b"{}").unwrap();
    assert!(verify_installed_with(&base, host_platform(), &verifier).is_err());
    assert_eq!(installer.active_pointer(SLUG).unwrap(), upgraded);
    fs::write(index, original).unwrap();
    assert_eq!(upgraded.rollback_version(SLUG).unwrap(), old);
    validate_candidate_version(Some(new), old, true).unwrap();
    assert_eq!(
        &verify_installed_with(&base, host_platform(), &verifier).unwrap(),
        first.manifest()
    );
    installer.rollback(SLUG).unwrap();
    check_host(
        &profile,
        first.manifest(),
        &verifier,
        Some(new),
        Some(&settings),
    );
    assert_eq!(fs::read(&preferences).unwrap(), saved);
    temp.close().unwrap();
}
