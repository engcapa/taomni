use super::*;

fn persist(
    store: &DraftStore,
    id: Uuid,
    revision: u64,
    bytes: &[u8],
    current: bool,
) -> Result<DraftVersion, String> {
    store.persist(
        Checkpoint {
            draft_id: id,
            base_digest: &digest(b"base"),
            base_modified_at: 1234,
            revision,
            operations: 1,
            candidate: bytes,
        },
        || current,
    )
}

#[test]
fn persists_multiple_same_path_drafts_and_rejects_stale_revisions() {
    let profile = tempfile::tempdir().unwrap();
    let path = profile.path().join("Report.docx");
    let store = DraftStore::open(profile.path(), "taoffice-word", 1, &path).unwrap();
    let first = Uuid::from_u128(1);
    let other = Uuid::from_u128(2);
    let version = persist(&store, first, 3, b"third", true).unwrap();
    assert_eq!(persist(&store, first, 3, b"third", true).unwrap(), version);
    assert!(persist(&store, first, 3, b"mismatch", true).is_err());
    assert!(persist(&store, first, 2, b"late", true).is_err());
    assert!(persist(&store, first, 4, b"cancelled", false).is_err());
    persist(&store, other, 1, b"another draft", true).unwrap();
    let restarted = DraftStore::open(profile.path(), "taoffice-word", 1, &path).unwrap();
    assert_eq!(restarted.list().unwrap().len(), 2);
    assert_eq!(
        restarted.read(first, Some(3)).unwrap(),
        (version, b"third".to_vec())
    );
    assert!(!restarted.remove(first, 2).unwrap());
    assert!(restarted.remove(first, 3).unwrap());
    assert_eq!(restarted.read(other, None).unwrap().1, b"another draft");
}

#[test]
fn enforces_the_profile_module_quota_without_eviction() {
    let profile = tempfile::tempdir().unwrap();
    let other_profile = tempfile::tempdir().unwrap();
    let path = profile.path().join("Model.xlsx");
    for revision in 1..=MAX_DRAFTS {
        let other_file = profile.path().join(format!("{revision}.xlsx"));
        let store = DraftStore::open(profile.path(), "taoffice-excel", 1, &other_file).unwrap();
        persist(&store, Uuid::from_u128(revision as u128), 1, b"draft", true).unwrap();
    }
    let id = Uuid::new_v4();
    let store = DraftStore::open(profile.path(), "taoffice-excel", 1, &path).unwrap();
    let other = DraftStore::open(other_profile.path(), "taoffice-excel", 1, &path).unwrap();
    assert!(persist(&store, id, 1, b"over quota", true).is_err());
    persist(&other, id, 1, b"other profile", true).unwrap();
    assert!(store.list().unwrap().is_empty());
}

#[test]
fn only_releases_bytes_from_a_complete_unchanged_checkpoint() {
    let profile = tempfile::tempdir().unwrap();
    let path = profile.path().join("Presentation.pptx");
    let store = DraftStore::open(profile.path(), "taoffice-ppt", 1, &path).unwrap();
    let id = Uuid::new_v4();
    persist(&store, id, 1, b"example checkpoint", true).unwrap();
    let path = store.root.path.join(store.location(id));
    let mut data = fs::read(&path).unwrap();
    data.truncate(data.len() - 5);
    fs::write(&path, data).unwrap();
    assert!(store.read(id, Some(1)).is_err());
    assert!(store.remove(id, 1).unwrap());
}
