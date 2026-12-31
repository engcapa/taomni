//! Local single-process fixtures. Real competing desktop starts, permission
//! failures and recovery handoff belong in the hosted profile matrix.
use super::{StartupMode, desktop_mode};
use crate::runtime::profile::{ModeLease, ProfileRuntimeLeases};
use taomni_profile_locks::{PluginDataLease, PluginSlug, ProfileRoot};

#[test]
fn r1476_module_maintenance_requires_a_sole_explicit_desktop_switch() {
    let flag = "--exclusive-module-review";
    let parse = |items: &[&str]| desktop_mode(items.iter().copied().map(std::ffi::OsString::from));
    assert_eq!(parse(&[flag]), StartupMode::ExclusiveModuleReview);
    for args in [
        &[][..],
        &["--headless"],
        &["--exclusive-module-review=1"],
        &[flag, flag],
        &[flag, "x"],
        &["x", flag],
        &["--", flag],
        &["--exclusive-module-review "],
    ] {
        assert_eq!(parse(args), StartupMode::Desktop);
    }
}

#[test]
fn r1476_exclusive_desktop_never_converts_or_weakens_live_mode_leases() {
    use StartupMode::*;
    let temp = tempfile::tempdir().unwrap();
    let lock = |mode| ModeLease::acquire(temp.path(), mode);
    let first = lock(Desktop).unwrap();
    let second = lock(Desktop).unwrap();
    assert!(lock(ExclusiveModuleReview).is_err());
    drop(first);
    assert!(lock(ExclusiveModuleReview).is_err());
    drop(second);
    let exclusive = lock(ExclusiveModuleReview).unwrap();
    for mode in [Desktop, Headless, ExclusiveModuleReview] {
        assert!(lock(mode).is_err());
    }
    drop(exclusive);
    let headless = lock(Headless).unwrap();
    assert!(lock(ExclusiveModuleReview).is_err());
    drop(headless);
    assert!(lock(Desktop).is_ok());
}

#[test]
fn r1476_observed_final_lease_distinguishes_headless_wrong_profile_and_ordinary_desktop() {
    use StartupMode::*;
    let other = tempfile::tempdir().unwrap();
    let other = ProfileRoot::prepare(other.path()).unwrap();
    for mode in [Desktop, Headless, ExclusiveModuleReview] {
        let temp = tempfile::tempdir().unwrap();
        let root = ProfileRoot::prepare(temp.path()).unwrap();
        let lease = ProfileRuntimeLeases::acquire(temp.path(), mode).unwrap();
        assert_eq!(
            lease.exclusive_module_review(&root),
            mode == ExclusiveModuleReview
        );
        assert!(!lease.exclusive_module_review(&other));
        assert!(!other.path().join(".mobile-mode.lock").exists());
    }
}

#[test]
fn r1476_module_lock_identity_requires_the_original_owner_without_creating_a_missing_path() {
    let temp = tempfile::tempdir().unwrap();
    let root = ProfileRoot::prepare(temp.path()).unwrap();
    let image = PluginSlug::parse("taoffice-image").unwrap();
    let pdf = PluginSlug::parse("taoffice-pdf").unwrap();
    let token = PluginDataLease::try_acquire(&root, &image).unwrap();
    assert!(token.is_current_for(&root, &image));
    assert!(!token.is_current_for(&root, &pdf));
    assert!(
        !temp
            .path()
            .join(".profile-locks/plugins/taoffice-pdf.lock")
            .exists()
    );
    assert!(PluginDataLease::try_acquire(&root, &image).is_err());
    drop(token);
    assert!(PluginDataLease::try_acquire(&root, &image).is_ok());
}

#[cfg(unix)]
#[test]
fn r1476_replaced_mode_and_data_lock_objects_fail_closed_without_repair() {
    let temp = tempfile::tempdir().unwrap();
    let root = ProfileRoot::prepare(temp.path()).unwrap();
    let mode =
        ProfileRuntimeLeases::acquire(temp.path(), StartupMode::ExclusiveModuleReview).unwrap();
    let image = PluginSlug::parse("taoffice-image").unwrap();
    let token = PluginDataLease::try_acquire(&root, &image).unwrap();
    for name in [
        ".mobile-mode.lock",
        ".profile-locks/plugins/taoffice-image.lock",
    ] {
        let path = temp.path().join(name);
        std::fs::rename(&path, path.with_extension("first")).unwrap();
        std::fs::write(&path, b"new").unwrap();
    }
    assert!(!mode.exclusive_module_review(&root));
    assert!(!token.is_current_for(&root, &image));
    assert_eq!(
        std::fs::read(temp.path().join(".mobile-mode.lock")).unwrap(),
        b"new"
    );
}
