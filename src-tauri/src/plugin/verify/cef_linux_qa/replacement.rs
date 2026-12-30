//! Separately signed replacement with a different supervisor and CEF client.
//! Never start the predecessor. Retain the same vendor SDK, roles and policy.

use super::*;

const PRIOR: &str = "8ecbedfdabd1e296e8e1155a297293cf527a5962b61affa5a39fd20625bc9f2d";
const CURRENT: &str = "ffbe56073bc6634e994de371433b843f977588e92ab6996d27fac3c28983150c";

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

#[test]
#[ignore = "requires both pinned Linux QA runtimes under one ephemeral signer"]
fn activate_replacement() {
    let run = open_run(false);
    let active = run.installer.active_pointer(SLUG).unwrap();
    assert_eq!(active.active_version.as_deref(), Some(VERSION));
    assert_eq!(active.previous_version, None);
    check_retained(&run);
    let original = reread(&run, VERSION, PRIOR);
    let next = package(&run, NEXT);
    assert_eq!(next.checksums[INVENTORY], CURRENT);
    assert!(distinct_entries(&original, &next.checksums));
    let path = run.installer.version_dir(SLUG, NEXT).unwrap();
    assert!(!path.exists());
    assert_eq!(run.installer.stage_verified(&next).unwrap(), path);
    assert_eq!(run.installer.active_pointer(SLUG).unwrap(), active);
    assert_eq!(reread(&run, NEXT, CURRENT), next.checksums);
    let upgraded = run.installer.activate(SLUG, NEXT).unwrap();
    assert_eq!(upgraded.active_version.as_deref(), Some(NEXT));
    assert_eq!(upgraded.previous_version.as_deref(), Some(VERSION));
    assert_eq!(run.installer.active_pointer(SLUG).unwrap(), upgraded);
    check_retained(&run);
    println!("TAOMNI_CEF_QA_REPLACED {}", next.archive_sha256());
}

#[test]
#[ignore = "requires a verified Linux QA replacement and its installed predecessor"]
fn rollback_replacement() {
    // Reopen through a different process. Stop if either signed tree changed.
    let run = open_run(false);
    let active = run.installer.active_pointer(SLUG).unwrap();
    assert_eq!(active.active_version.as_deref(), Some(NEXT));
    assert_eq!(active.previous_version.as_deref(), Some(VERSION));
    let previous = reread(&run, VERSION, PRIOR);
    let current = reread(&run, NEXT, CURRENT);
    assert!(distinct_entries(&previous, &current));
    check_retained(&run);
    let restored = run.installer.rollback(SLUG).unwrap();
    assert_eq!(restored.active_version.as_deref(), Some(VERSION));
    assert_eq!(restored.previous_version.as_deref(), Some(NEXT));
    assert_eq!(run.installer.active_pointer(SLUG).unwrap(), restored);
    assert_eq!(reread(&run, VERSION, PRIOR), previous);
    check_retained(&run);
    println!("TAOMNI_CEF_QA_RESTORED {PRIOR}");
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
