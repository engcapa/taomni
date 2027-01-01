//! Separately signed replacement with a different supervisor and CEF client.
//! The installer does not launch either runtime. Retain the same vendor SDK, roles and policy.

use super::*;

const PRIOR: &str = "9fa8e5e97375553df83adfd17d22faf9aeaa9831bc941cfc682ef828c74138ac";
const CURRENT: &str = "89761770e67b21434dab4083ace1c2303416355bb432470ec93dfa1e1ef3ff13";

fn reread(run: &Run, version: &str, inventory: &str) -> TreeDigests {
    let path = run.installer.version_dir(SLUG, version).unwrap();
    let package = inspect_installed_with(&path, PLATFORM, &run.verifier).unwrap();
    assert_eq!(package.manifest, expected(version));
    check_inventory(&path, &package.checksums, inventory);
    package.checksums
}

fn distinct_entries(old: &TreeDigests, new: &TreeDigests) -> bool {
    old.len() == new.len()
        && [HOST, CLIENT, INVENTORY, "module.json"]
            .iter()
            .all(|name| old.contains_key(*name))
        && old.iter().all(|(name, digest)| {
            let changed = matches!(
                name.as_str(),
                HOST | CLIENT | INVENTORY | "module.json" | "SHA256SUMS"
            );
            new.get(name)
                .is_some_and(|other| (other != digest) == changed)
        })
}

fn activate(prior: &str, target: &str, old_hash: &str, new_hash: &str) {
    let run = open_run(false);
    let active = run.installer.active_pointer(SLUG).unwrap();
    assert_eq!(active.active_version.as_deref(), Some(prior));
    assert_eq!(active.previous_version, None);
    assert!(active.rollback_until.is_none());
    check_retained(&run);
    let original = reread(&run, prior, old_hash);
    let next = package(&run, target);
    assert_eq!(next.checksums[INVENTORY], new_hash);
    assert!(distinct_entries(&original, &next.checksums));
    let path = run.installer.version_dir(SLUG, target).unwrap();
    assert!(!path.exists());
    assert_eq!(run.installer.stage_verified(&next).unwrap(), path);
    assert_eq!(run.installer.active_pointer(SLUG).unwrap(), active);
    assert_eq!(reread(&run, target, new_hash), next.checksums);
    let upgraded = run.installer.activate(SLUG, target).unwrap();
    assert_eq!(upgraded.active_version.as_deref(), Some(target));
    assert_eq!(upgraded.previous_version.as_deref(), Some(prior));
    assert_eq!(run.installer.active_pointer(SLUG).unwrap(), upgraded);
    assert!(upgraded.rollback_until.is_some());
    check_retained(&run);
    println!("TAOMNI_CEF_QA_REPLACED {}", next.archive_sha256());
}

fn restore(prior: &str, target: &str, old_hash: &str, new_hash: &str) {
    // Reopen through a different process. Stop if either signed tree changed.
    let run = open_run(false);
    let active = run.installer.active_pointer(SLUG).unwrap();
    assert_eq!(active.active_version.as_deref(), Some(target));
    assert_eq!(active.previous_version.as_deref(), Some(prior));
    let previous = reread(&run, prior, old_hash);
    let current = reread(&run, target, new_hash);
    assert!(distinct_entries(&previous, &current));
    check_retained(&run);
    let restored = run.installer.rollback(SLUG).unwrap();
    assert_eq!(restored.active_version.as_deref(), Some(prior));
    assert_eq!(restored.previous_version.as_deref(), Some(target));
    assert_eq!(run.installer.active_pointer(SLUG).unwrap(), restored);
    assert!(active.rollback_until.is_some());
    assert_eq!(restored.rollback_until, active.rollback_until);
    assert_eq!(reread(&run, prior, old_hash), previous);
    check_retained(&run);
    println!("TAOMNI_CEF_QA_RESTORED {old_hash}");
}

#[test]
#[ignore = "requires both pinned Linux QA runtimes under one ephemeral signer"]
fn activate_replacement() {
    activate(VERSION, NEXT, PRIOR, CURRENT);
}

#[test]
#[ignore = "requires a verified Linux QA replacement and its installed predecessor"]
fn rollback_replacement() {
    restore(VERSION, NEXT, PRIOR, CURRENT);
}

// Both digests come from the independent SDK runner's reviewed pins.
// Only this pair of signed two-command modules may use these test entries.
fn sdk_pair() -> (String, String) {
    assert_eq!(sdk_version(), CPU_VIEW);
    let original = std::env::var("TAOMNI_CEF_QA_SDK_PRIOR").unwrap();
    let new = std::env::var("TAOMNI_CEF_QA_INVENTORY").unwrap();
    assert_ne!(original, new);
    for hash in [&original, &new] {
        assert_eq!(hash.len(), 64);
        assert!(
            hash.bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
        );
    }
    (original, new)
}

#[test]
#[ignore = "requires both signed Linux SDK packages and a stopped desktop"]
fn activate_sdk_upgrade() {
    let (old, new) = sdk_pair();
    activate(SDK, CPU_VIEW, &old, &new);
}

#[test]
#[ignore = "requires the signed Linux SDK upgrade and a stopped desktop"]
fn rollback_sdk_upgrade() {
    let (old, new) = sdk_pair();
    restore(SDK, CPU_VIEW, &old, &new);
}

#[test]
fn both_entry_binaries_must_change_and_vendor_content_must_stay_identical() {
    let mut old = TreeDigests::default();
    for name in [
        HOST,
        CLIENT,
        INVENTORY,
        "module.json",
        "SHA256SUMS",
        IMAGES[2],
    ] {
        old.insert(name.into(), "prior".into());
    }
    let mut next = old.clone();
    for name in [HOST, CLIENT, INVENTORY, "module.json", "SHA256SUMS"] {
        assert!(!distinct_entries(&old, &next));
        next.insert(name.into(), "current".into());
    }
    assert!(distinct_entries(&old, &next));
    next.insert(IMAGES[2].into(), "unexpected".into());
    assert!(!distinct_entries(&old, &next));
    next.remove(IMAGES[2]);
    next.insert("unknown".into(), "prior".into());
    assert!(!distinct_entries(&old, &next));
}
