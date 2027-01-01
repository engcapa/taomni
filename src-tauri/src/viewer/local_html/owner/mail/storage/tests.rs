use super::*;
use std::fs;

#[test]
fn absence_and_discarded_writes_never_enable_a_preview_or_consult_browser_state() {
    let profile = tempfile::tempdir().unwrap();
    let root = profile.path();
    let old = root.join("browser/module-authority/private");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("module-grants-v1.sealed"), b"legacy-sentinel").unwrap();
    let store = Store::acquire(root, "generation-one").unwrap();
    assert_eq!(store.saved(), &Saved::default());
    assert!(!root.join(KEY).exists());
    drop(store.stage(true).unwrap());
    drop(store);
    assert!(!root.join(FILE).exists());
    assert_eq!(
        Store::acquire(root, "generation-one").unwrap().saved(),
        &Saved::default()
    );
    assert_eq!(
        fs::read(old.join("module-grants-v1.sealed")).unwrap(),
        b"legacy-sentinel"
    );
}

#[test]
fn only_a_committed_choice_survives_restart_and_a_restore_does_not_replay_it() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    let original = crate::runtime::generation::current(profile).unwrap();
    let before = Store::acquire(profile, original.as_str()).unwrap();
    before.stage(true).unwrap().publish().unwrap();
    drop(before);
    let reopened = Store::acquire(profile, original.as_str()).unwrap();
    let first = reopened.saved().clone();
    assert!(first.allowed);
    assert!(
        !String::from_utf8_lossy(&fs::read(profile.join(FILE)).unwrap())
            .contains(original.as_str())
    );
    drop(reopened.stage(false).unwrap());
    drop(reopened);
    let stored = Store::acquire(profile, original.as_str()).unwrap();
    assert_eq!(stored.saved(), &first);
    stored.stage(false).unwrap().publish().unwrap();
    drop(stored);
    let revoked = Store::acquire(profile, original.as_str()).unwrap();
    assert!(!revoked.saved().allowed);
    assert_ne!(revoked.saved().tag(), first.tag());
    revoked.stage(true).unwrap().publish().unwrap();
    drop(revoked);
    let restored = crate::runtime::generation::begin_restore(profile).unwrap();
    assert_eq!(
        Store::acquire(profile, restored.as_str()).unwrap().saved(),
        &Saved::default()
    );
}

#[test]
fn a_different_profiles_key_or_missing_key_cannot_reopen_or_repair_the_record() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    for profile in [a.path(), b.path()] {
        let store = Store::acquire(profile, "generation").unwrap();
        store.stage(true).unwrap().publish().unwrap();
    }
    let sealed = fs::read(a.path().join(FILE)).unwrap();
    fs::write(b.path().join(FILE), &sealed).unwrap();
    assert!(Store::acquire(b.path(), "generation").is_err());
    fs::remove_file(b.path().join(KEY)).unwrap();
    assert!(Store::acquire(b.path(), "generation").is_err());
    assert!(!b.path().join(KEY).exists());
    assert_eq!(fs::read(b.path().join(FILE)).unwrap(), sealed);
}

#[test]
fn malformed_oversized_and_non_regular_records_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join(FILE);
    let store = Store::acquire(root, "profile").unwrap();
    store.stage(true).unwrap().publish().unwrap();
    drop(store);
    let mut changed = fs::read(&path).unwrap();
    changed[NONCE_LEN] ^= 1;
    for invalid in [changed, vec![0; NONCE_LEN], vec![0; LIMIT as usize + 1]] {
        fs::write(&path, &invalid).unwrap();
        assert!(Store::acquire(root, "profile").is_err());
        assert_eq!(fs::read(&path).unwrap(), invalid);
    }
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(Store::acquire(root, "profile").is_err());
}

#[test]
fn state_lease_keeps_read_and_publish_in_one_process_order() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::acquire(root.path(), "profile").unwrap();
    assert!(ProfileStateLease::try_acquire(&store.root).is_err());
    store.stage(true).unwrap().publish().unwrap();
    assert!(ProfileStateLease::try_acquire(&store.root).is_err());
    drop(store);
    assert!(ProfileStateLease::try_acquire(&ProfileRoot::prepare(root.path()).unwrap()).is_ok());
}
