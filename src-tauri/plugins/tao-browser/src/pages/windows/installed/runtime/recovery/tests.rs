use super::*;

#[test]
fn vetoes_running_image_and_an_open_or_replaced_owner() {
    let running = std::env::current_exe().unwrap().canonicalize().unwrap();
    assert!(processes::require_absent(&running).is_err());
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let marker = root.join(MARKER);
    let id = Uuid::new_v4();
    fs::write(&marker, id.to_string()).unwrap();
    let live = File::open(&marker).unwrap();
    let original = key(&live).unwrap();
    assert!(exclusive(&marker).is_err());
    drop(live);
    let mut locked = exclusive(&marker).unwrap();
    locked.try_lock().unwrap();
    assert_eq!(read_owner(&mut locked).unwrap(), id);
    assert!(exclusive(&marker).is_err());
    drop(locked);
    fs::rename(&marker, root.join("prior")).unwrap();
    fs::write(&marker, id.to_string()).unwrap();
    assert!(key(&exclusive(&marker).unwrap()).unwrap() != original);
    fs::hard_link(&marker, root.join("link")).unwrap();
    assert!(exclusive(&marker).is_err());
    assert!(marker.is_file());
}

#[test]
fn rejects_foreign_marker_paths_and_nonempty_profiles() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let owner = Uuid::new_v4();
    let marker = root.join(MARKER);
    for invalid in [
        "../other".to_owned(),
        Uuid::nil().to_string(),
        owner.simple().to_string(),
        format!("{owner}\n"),
        format!("{{{owner}}}"),
    ] {
        fs::write(&marker, invalid.as_bytes()).unwrap();
        assert!(read_owner(&mut exclusive(&marker).unwrap()).is_err());
        assert_eq!(fs::read_to_string(&marker).unwrap(), invalid);
    }
    assert!(inspect_tree(&root, None).is_err());
    assert!(inspect_tree(&root, Some(&mut vec![])).is_err());
    assert!(marker.exists());
    let nested = root.join("empty");
    fs::create_dir(&nested).unwrap();
    let child = nested.join("test");
    fs::create_dir(&child).unwrap();
    assert_eq!(inspect_tree(&nested, None).unwrap(), [child, nested]);
    dispose(exclusive(&marker).unwrap()).unwrap();
    assert!(!marker.exists());
}

#[test]
fn orphaned_legacy_marker_is_never_disposed_replaced_or_reused() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let data = root.join("data");
    fs::create_dir(&data).unwrap();
    let marker = data.join(MARKER);
    let owner = Uuid::new_v4();
    fs::write(&marker, owner.to_string()).unwrap();
    let active = File::open(&marker).unwrap();
    let original = key(&active).unwrap();
    assert!(pin_missing(&data, &root).is_err());
    drop(active);
    let pinned = pin_missing(&data, &root).unwrap();
    assert!(key(&pinned).unwrap() == original);
    assert!(File::create_new(&marker).is_err());
    assert!(fs::remove_file(&marker).is_err());
    assert!(fs::rename(&marker, root.join("replacement")).is_err());
    assert!(exclusive(&marker).is_err());
    drop(pinned);
    assert_eq!(fs::read_to_string(&marker).unwrap(), owner.to_string());
    fs::create_dir(root.join(name(owner).unwrap())).unwrap();
    assert!(pin_missing(&data, &root).is_err());
    fs::write(&marker, "../other").unwrap();
    assert!(pin_missing(&data, &root).is_err());
    assert_eq!(fs::read_to_string(marker).unwrap(), "../other");
}
