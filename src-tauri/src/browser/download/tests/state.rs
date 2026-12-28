use super::*;

fn record() -> TaskRecord {
    let root = std::env::temp_dir();
    let target = root.join("report.pdf");
    TaskRecord {
        id: "task-1".into(),
        transport: crate::browser::model::DownloadTransport::ManagedGet,
        file_name: "report.pdf".into(),
        target_display: target.to_string_lossy().into_owned(),
        target_path: target,
        partial_path: root.join(".taomni-task-1.part"),
        tab_id: Some("tab-1".into()),
        display_host: Some("example.org".into()),
        url: "https://example.org/report.pdf?sig=secret".into(),
        anonymous_probe: true,
        expected_final_url: Some("https://example.org/report.pdf?sig=secret".into()),
        origin_method: Some("GET".into()),
        engine_transfer_id: None,
        dedupe_key: "dedupe".into(),
        etag: Some("\"v1\"".into()),
        strong_etag: Some("\"v1\"".into()),
        last_modified: None,
        content_type: Some("application/pdf".into()),
        content_encoding: None,
        expected_sha256: Some("ab".repeat(32)),
        digest_source: Some("response".into()),
        actual_sha256: None,
        checksum_kind: Some("sha-256".into()),
        expected_total: Some(100),
        offer_total: Some(100),
        received_bytes: 25,
        total_bytes: Some(100),
        bytes_per_second: Some(1024),
        eta_seconds: Some(1),
        state: DownloadState::Downloading,
        error: None,
        restart_reason: None,
        restarted: false,
        route_changed: false,
        route: "direct".into(),
        route_version: "direct".into(),
        overwrite: false,
        target_identity: None,
        dir_identity: None,
        publish_pending: false,
        retry_restarts: false,
        can_cleanup: false,
        created_at: 10,
        updated_at: 20,
        completed_at: None,
        version: 3,
    }
}

#[test]
fn projection_hides_internal_fields_and_computes_progress_flags() {
    let task = record().to_task();
    assert_eq!(task.state, DownloadState::Downloading);
    assert_eq!(task.percent, Some(25.0));
    assert_eq!(task.verifier.kind, "etag");
    assert_eq!(task.verifier.value.as_deref(), Some("\"v1\""));
    assert!(task.can_pause && task.can_cancel);
    assert!(!task.can_resume && !task.can_retry);
    let value = serde_json::to_value(&task).unwrap();
    assert!(value.get("url").is_none());
    assert!(value.get("ownerWindow").is_none());
    assert!(value.get("partialPath").is_none());
}

#[test]
fn state_flags_match_lifecycle_table() {
    let mut rec = record();
    rec.state = DownloadState::Paused;
    let task = rec.to_task();
    assert!(task.can_resume && task.can_cancel);
    assert!(!task.can_pause);
    rec.state = DownloadState::Verifying;
    let task = rec.to_task();
    assert!(!task.can_pause && !task.can_cancel && !task.can_resume);
    rec.state = DownloadState::Cancelled;
    rec.can_cleanup = true;
    let task = rec.to_task();
    assert!(task.can_retry && task.can_cleanup);
    rec.state = DownloadState::Failed;
    rec.error = Some(BrowserError::new(ErrorCode::NotFound, false).detail("http-404"));
    rec.can_cleanup = false;
    let task = rec.to_task();
    assert!(!task.can_retry);
    rec.error =
        Some(BrowserError::new(ErrorCode::IntegrityFailed, true).detail("checksum-mismatch"));
    assert!(rec.to_task().can_retry);
}

#[test]
fn persisted_roundtrip_preserves_sensitive_fields_inside_payload_only() {
    let original = record();
    let persisted = original.to_persisted("browser-1");
    assert_eq!(persisted.owner_window, "browser-1");
    assert_eq!(persisted.url, original.url);
    let json = serde_json::to_string(&persisted).unwrap();
    assert!(
        json.contains("sig=secret"),
        "payload itself is encrypted by journal"
    );
    let (restored, owner) = TaskRecord::from_persisted(persisted).unwrap();
    assert_eq!(owner, "browser-1");
    assert_eq!(restored.url, original.url);
    assert_eq!(restored.partial_path, original.partial_path);
    assert_eq!(restored.expected_total, Some(100));
    assert_eq!(restored.version, 3);
}

#[test]
fn persisted_restore_rejects_unsafe_paths_and_ids() {
    let base = record().to_persisted("main");
    let mut relative = base.clone();
    relative.target_path = "report.pdf".into();
    assert!(TaskRecord::from_persisted(relative).is_err());
    let mut traversal = base.clone();
    traversal.partial_path = std::env::temp_dir()
        .join("../etc/.taomni-task-1.part")
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        TaskRecord::from_persisted(traversal).err().as_deref(),
        Some("partial-path-mismatch")
    );
    let mut bad_id = base.clone();
    bad_id.id = "../escape".into();
    assert!(TaskRecord::from_persisted(bad_id).is_err());
    let mut wrong_partial = base;
    wrong_partial.partial_path = std::env::temp_dir()
        .join("other.part")
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        TaskRecord::from_persisted(wrong_partial).err().as_deref(),
        Some("partial-path-mismatch")
    );
}

#[test]
fn percent_handles_unknown_zero_and_clamped_totals() {
    let mut rec = record();
    rec.total_bytes = None;
    assert_eq!(rec.percent(), None);
    rec.total_bytes = Some(0);
    rec.state = DownloadState::Downloading;
    assert_eq!(rec.percent(), Some(0.0));
    rec.state = DownloadState::Completed;
    assert_eq!(rec.percent(), Some(100.0));
    rec.total_bytes = Some(100);
    rec.received_bytes = 250;
    rec.state = DownloadState::Downloading;
    assert_eq!(rec.percent(), Some(100.0));
}
