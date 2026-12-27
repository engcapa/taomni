//! AC-07: the partition is a storage and engine boundary, not a display name.
use super::storage::{directory_path, read_directory_file, scoped_paths};
use crate::browser::{
    crypto, download::engine, history::HistoryStore, paths, platform::site::SitePaths,
};
use crate::runtime::paths::ProfilePaths;
use std::fs;

#[test]
fn identities_keep_history_keys_engine_files_and_native_site_cache_independent() {
    let dir = tempfile::tempdir().unwrap();
    let base = ProfilePaths::isolated(dir.path());
    let old = paths::private_dir(&base);
    fs::create_dir_all(&old).unwrap();
    let legacy = old.join("sentinel");
    fs::write(&legacy, b"untouched").unwrap();
    let a = scoped_paths(&base, "idn-a").unwrap();
    let b = scoped_paths(&base, "idn-b").unwrap();
    assert_eq!(base.data, a.data);
    assert_eq!(a.config, b.config);
    assert_ne!(paths::key_path(&a), paths::key_path(&b));
    assert_ne!(
        crypto::load_or_create_key(&a).unwrap(),
        crypto::load_or_create_key(&b).unwrap()
    );
    let mut h = HistoryStore::open(&a).unwrap();
    let now = 2_000_000;
    h.add_visit(
        "https://a.example/",
        "A only",
        now,
        h.history_generation().unwrap(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        h.read_history(None, None, None, None, now)
            .unwrap()
            .entries
            .len(),
        1
    );
    assert!(
        HistoryStore::open(&b)
            .unwrap()
            .read_history(None, None, None, None, now)
            .unwrap()
            .entries
            .is_empty()
    );
    let pa = engine::prepare_engine_temp(&a, "sample-transfer").unwrap();
    let pb = engine::prepare_engine_temp(&b, "sample-transfer").unwrap();
    fs::write(&pa, b"A response").unwrap();
    assert_ne!(pa, pb);
    assert!(!pb.exists());
    let sa = SitePaths::for_profile(&a);
    let sb = SitePaths::for_profile(&b);
    sa.ensure().unwrap();
    sb.ensure().unwrap();
    assert_ne!(sa.root, sb.root);
    assert_ne!(sa.cache, sb.cache);
    fs::write(sa.data.join("fixture"), b"A").unwrap();
    fs::write(sb.cache.join("fixture"), b"B").unwrap();
    sa.remove().unwrap();
    assert!(!sa.root.exists());
    assert_eq!(fs::read(sb.cache.join("fixture")).unwrap(), b"B");
    assert_eq!(fs::read(legacy).unwrap(), b"untouched");
    assert!(!paths::key_path(&base).exists());
    assert!(!paths::browsing_db_path(&base).exists());
    assert!(!SitePaths::for_profile(&base).root.exists());
}

#[test]
#[cfg(unix)]
fn linked_directory_or_swapped_partition_cannot_alias_another_identity() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let base = ProfilePaths::isolated(dir.path());
    let a = scoped_paths(&base, "idn-a").unwrap();
    let b = scoped_paths(&base, "idn-b").unwrap();
    let site = SitePaths::for_profile(&a);
    SitePaths::for_profile(&b).ensure().unwrap();
    let aroot = paths::browser_dir(&a);
    let broot = paths::browser_dir(&b);
    fs::rename(&aroot, dir.path().join("old-a")).unwrap();
    symlink(&broot, &aroot).unwrap();
    assert!(site.ensure().is_err());
    assert!(site.remove().is_err());
    assert!(crypto::load_or_create_key(&a).is_err());
    assert!(crypto::read_existing_key(&a).is_err());
    assert!(engine::prepare_engine_temp(&a, "sample-transfer").is_err());
    assert!(HistoryStore::open(&a).is_err());
    assert!(scoped_paths(&base, "../escape").is_err());
    let fixture = dir.path().join("fixture.json");
    fs::write(&fixture, b"{}").unwrap();
    symlink(&fixture, directory_path(&base)).unwrap();
    assert!(read_directory_file::<serde_json::Value>(&base).is_err());
    assert_eq!(fs::read(&fixture).unwrap(), b"{}");
}
