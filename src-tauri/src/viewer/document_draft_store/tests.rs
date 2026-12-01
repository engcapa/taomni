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
        None,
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
        restarted.read(first, Some(3), None).unwrap(),
        (version, b"third".to_vec())
    );
    assert!(!restarted.remove(first, 2).unwrap());
    assert!(restarted.remove(first, 3).unwrap());
    assert_eq!(
        restarted.read(other, None, None).unwrap().1,
        b"another draft"
    );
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
    let path = store.root.path.join(store.location(id, false));
    let mut data = fs::read(&path).unwrap();
    data.truncate(data.len() - 5);
    fs::write(&path, data).unwrap();
    assert!(store.read(id, Some(1), None).is_err());
    assert!(store.remove(id, 1).unwrap());
}

#[test]
fn pdf_checkpoints_require_the_profile_vault_and_authenticate_the_document_and_revision() {
    let profile = tempfile::tempdir().unwrap();
    let vault = Vault::open(&profile.path().join("vault.db")).unwrap();
    let password = "QA fixture vault";
    vault.init(password).unwrap();
    let candidate = b"%PDF-1.7 test PDF checkpoint";
    let path = profile.path().join("Report.pdf");
    let store = DraftStore::open(profile.path(), "taoffice-pdf", 1, &path).unwrap();
    let id = Uuid::new_v4();
    let metadata = Checkpoint {
        draft_id: id,
        base_digest: &digest(b"base"),
        base_modified_at: 100,
        revision: 1,
        operations: 2,
        candidate,
    };
    let version = store.persist(metadata, Some(&vault), || true).unwrap();
    assert_eq!(version.format_version, SEALED_FORMAT_VERSION);
    assert_eq!(store.read(id, Some(1), Some(&vault)).unwrap().1, candidate);
    assert!(store.read(id, Some(1), None).is_err());

    let saved_path = store.root.path.join(store.location(id, true));
    let sealed = fs::read(&saved_path).unwrap();
    let compressed = zstd::stream::encode_all(Cursor::new(candidate), 3).unwrap();
    assert!(
        !sealed
            .windows(compressed.len())
            .any(|part| part == compressed)
    );

    // Moving the envelope to a different document in the same profile must
    // fail even though the header, Vault key and session ID still match.
    let other = DraftStore::open(
        profile.path(),
        "taoffice-pdf",
        1,
        &profile.path().join("Other.pdf"),
    )
    .unwrap();
    fs::write(other.root.path.join(other.location(id, true)), &sealed).unwrap();
    assert!(
        other
            .read(id, Some(1), Some(&vault))
            .unwrap_err()
            .contains("authentication failed")
    );
    let mut tampered = sealed.clone();
    *tampered.last_mut().unwrap() ^= 1;
    fs::write(&saved_path, tampered).unwrap();
    assert!(
        store
            .read(id, Some(1), Some(&vault))
            .unwrap_err()
            .contains("authentication failed")
    );
    fs::write(&saved_path, &sealed).unwrap();

    vault.lock().unwrap();
    assert!(
        store
            .list()
            .unwrap()
            .iter()
            .any(|entry| entry.draft_id == id)
    );
    assert!(store.read(id, Some(1), Some(&vault)).is_err());
    drop(vault);
    let vault = Vault::open(&profile.path().join("vault.db")).unwrap();
    vault.unlock(password).unwrap();
    assert_eq!(
        store.read(id, Some(1), Some(&vault)).unwrap(),
        (version, candidate.to_vec())
    );
}

#[test]
fn ordinary_pdf_checkpoints_can_be_kept_and_recovered_with_an_empty_vault() {
    let profile = tempfile::tempdir().unwrap();
    let vault = Vault::open(&profile.path().join("vault.db")).unwrap();
    let path = profile.path().join("Report.pdf");
    let store = DraftStore::open(profile.path(), "taoffice-pdf", 1, &path).unwrap();
    let id = Uuid::new_v4();
    let candidate = b"%PDF-1.7 ordinary PDF checkpoint";
    let version = store
        .persist(
            Checkpoint {
                draft_id: id,
                base_digest: &digest(b"base"),
                base_modified_at: 100,
                revision: 1,
                operations: 1,
                candidate,
            },
            None,
            || true,
        )
        .unwrap();
    assert_eq!(version.format_version, FORMAT_VERSION);
    assert_eq!(
        store.read(id, Some(1), Some(&vault)).unwrap(),
        (version, candidate.to_vec())
    );
}
