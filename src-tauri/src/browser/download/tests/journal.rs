use super::*;
use crate::browser::model::DownloadState;

fn fixture(url: &str, owner: &str) -> PersistedTask {
    PersistedTask {
        id: "task-1".into(),
        transport: crate::browser::model::DownloadTransport::ManagedGet,
        url: url.into(),
        anonymous_probe: true,
        expected_final_url: None,
        origin_method: Some("GET".into()),
        engine_transfer_id: None,
        owner_window: owner.into(),
        target_path: "/tmp/private-report.pdf".into(),
        file_name: "private-report.pdf".into(),
        tab_id: Some("tab-1".into()),
        display_host: Some("example.org".into()),
        route: "direct".into(),
        route_version: "direct".into(),
        etag: Some("\"v1\"".into()),
        strong_etag: Some("\"v1\"".into()),
        last_modified: None,
        content_type: Some("application/pdf".into()),
        content_encoding: None,
        received_bytes: 4,
        total_bytes: Some(8),
        expected_total: Some(8),
        offer_total: Some(8),
        expected_sha256: None,
        digest_source: None,
        actual_sha256: None,
        checksum_kind: None,
        state: DownloadState::Paused,
        error: None,
        restart_reason: None,
        restarted: false,
        route_changed: false,
        overwrite: false,
        partial_path: "/tmp/.taomni-task-1.part".into(),
        target_identity: None,
        dir_identity: None,
        publish_pending: false,
        retry_restarts: false,
        can_cleanup: false,
        task_version: 2,
        created_at: 1,
        updated_at: 2,
        completed_at: None,
        dedupe_key: "dedupe".into(),
    }
}

fn paths() -> (tempfile::TempDir, ProfilePaths) {
    let dir = tempfile::tempdir().unwrap();
    let paths = ProfilePaths::isolated(dir.path());
    (dir, paths)
}

#[test]
fn journal_roundtrip_encrypts_and_never_leaks_url_or_owner() {
    let (_dir, paths) = paths();
    let journal = Journal::new(&paths);
    assert!(matches!(journal.load(&paths), LoadOutcome::Missing));
    let tasks = vec![fixture(
        "https://example.org/secret?token=TOPSECRET",
        "browser-window-1",
    )];
    journal.save(&paths, &tasks).unwrap();
    let raw = std::fs::read_to_string(journal_file(&paths)).unwrap();
    assert!(!raw.contains("TOPSECRET"), "URL query must be encrypted");
    assert!(
        !raw.contains("example.org"),
        "host must not be plaintext either"
    );
    assert!(!raw.contains("browser-window-1"));
    assert!(!raw.contains("private-report.pdf"));
    assert!(!raw.contains("/tmp/"));
    let envelope: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(envelope["schema"], 1);
    assert!(
        envelope["ciphertext"]
            .as_str()
            .is_some_and(|text| text.len() > 32)
    );
    match journal.load(&paths) {
        LoadOutcome::Loaded(restored) => {
            assert_eq!(restored.len(), 1);
            assert_eq!(restored[0].url, tasks[0].url);
            assert!(restored[0].anonymous_probe);
            assert_eq!(restored[0].owner_window, "browser-window-1");
            assert_eq!(restored[0].state, DownloadState::Paused);
        }
        other => panic!("unexpected {}", describe(&other)),
    }
}

#[test]
fn journal_rejects_symlink_damage_and_future_schemas_without_overwriting() {
    let (dir, paths) = paths();
    let journal = Journal::new(&paths);
    let root = dir.path().join("browser/private/downloads");
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("tasks.json");
    std::fs::write(&file, b"not-json").unwrap();
    assert!(matches!(journal.load(&paths), LoadOutcome::Corrupt(_)));
    // Quarantine preserves the damaged bytes and frees the active name.
    let quarantined = journal.quarantine().unwrap();
    assert!(!file.exists());
    assert_eq!(std::fs::read(root.join(quarantined)).unwrap(), b"not-json");
    assert!(matches!(journal.load(&paths), LoadOutcome::Missing));

    std::fs::write(&file, r#"{"schema":99,"updatedAt":1,"ciphertext":"x"}"#).unwrap();
    assert!(matches!(journal.load(&paths), LoadOutcome::Unsupported(_)));

    #[cfg(unix)]
    {
        let target = dir.path().join("elsewhere.json");
        std::fs::write(&target, b"{}").unwrap();
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(&target, &file).unwrap();
        assert!(matches!(journal.load(&paths), LoadOutcome::Unsupported(_)));
    }
}

fn describe(outcome: &LoadOutcome) -> &'static str {
    match outcome {
        LoadOutcome::Missing => "missing",
        LoadOutcome::Loaded(_) => "loaded",
        LoadOutcome::KeyUnavailable(_) => "key-unavailable",
        LoadOutcome::Unsupported(_) => "unsupported",
        LoadOutcome::Corrupt(_) => "corrupt",
    }
}
