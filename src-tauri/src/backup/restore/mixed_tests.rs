//! TASK-01D compatibility at the real archive -> intent -> journal boundary.
use super::*;
use crate::backup::{
    engine::{StagedFile, pack_staged_archive},
    manifest::{bytes_sha256, file_sha256},
};
use serde_json::{Value, json};
use std::fs;

const PORTABLE: &str = "browser/portable-v1.json";
const INBOX: &str = ".browser-restore-v1.json";
const OTHER: &str = "configs/tunnels.json";
const NEW: &[u8] = br#"{"fixture":"retained-context"}"#;

pub(super) fn portable() -> Vec<u8> {
    let id = "archived-fixture-id";
    serde_json::to_vec(&json!({
        "version": 1, "defaultId": id, "lastId": id,
        "identities": [{
            "id": id, "name": "Historical identity", "enabled": true,
            "bookmarks": [{"title":"Old", "url":"https://example.org/archive"}],
            "preferences": {
                "link":"internal", "search":"https://search.example/?q={query}",
                "network":{"mode":"direct"}, "htmlScripts":true, "htmlNetwork":"block",
                "htmlRoute":{"mode":"application"}, "showCompleted": true
            }
        }],
        "rules":[], "unavailableTargets":[], "startup":"newTab", "historyIncluded": false,
    }))
    .unwrap()
}

fn with_history() -> Vec<u8> {
    let mut profile: Value = serde_json::from_slice(&portable()).unwrap();
    profile["historyIncluded"] = json!(true);
    profile["identities"][0]["history"] = json!([]);
    serde_json::to_vec(&profile).unwrap()
}

fn pack(root: &Path, payload: &[u8], mixed: bool, password: Option<&str>) -> std::path::PathBuf {
    let path = root.join("legacy.taobak");
    let portable = root.join("portable.json");
    fs::write(&portable, payload).unwrap();
    let mut files = vec![StagedFile {
        archive_path: PORTABLE.into(),
        disk_path: portable,
    }];
    if mixed {
        let other = root.join("other.json");
        fs::write(&other, NEW).unwrap();
        files.push(StagedFile {
            archive_path: OTHER.into(),
            disk_path: other,
        });
    }
    pack_staged_archive(&files, "0.6.9", "custom", password, &path).unwrap();
    path
}

fn assert_clean(root: &Path) {
    for name in [
        INBOX,
        ".browser-restore-plan-v1.json",
        RESTORE_INTENT_FILE,
        JOURNAL_FILE,
        PENDING_RESTORE_DIR,
        "browser/identities/directory.json",
    ] {
        assert!(!root.join(name).exists(), "unexpected {name}");
    }
}

#[test]
fn restore_mixed_archives_authenticates_both_entries_and_only_applies_core_files() {
    for password in [None, Some("isolated-backup")] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let archive = pack(root, &portable(), true, password);
        let archive_hash = file_sha256(&archive).unwrap();
        fs::write(root.join("tunnels.json"), b"before").unwrap();
        let inspected = inspect_archive(&archive, password).unwrap();
        assert_eq!(inspected.files.len(), 2);
        assert!(inspected.files.iter().any(|entry| entry.path == PORTABLE));
        let staged = stage_restore_to_dir(root, &archive, password).unwrap();
        assert_eq!(
            staged.manifest, inspected,
            "do not obscure the original inventory"
        );
        assert!(staged.message.contains("not imported"));
        let intent: RestoreIntent =
            serde_json::from_slice(&fs::read(root.join(RESTORE_INTENT_FILE)).unwrap()).unwrap();
        assert_eq!(intent.manifest.files.len(), 1);
        assert_eq!(intent.manifest.files[0].path, OTHER);
        assert!(!root.join(PENDING_RESTORE_DIR).join(PORTABLE).exists());
        assert_eq!(fs::read(root.join("tunnels.json")).unwrap(), b"before");
        apply_pending_restore(root).unwrap();
        assert_clean(root);
        assert_eq!(fs::read(root.join("tunnels.json")).unwrap(), NEW);
        assert_eq!(
            fs::read(root.join("backups/pre_restore_safety_copy/tunnels.json")).unwrap(),
            b"before"
        );
        fs::write(root.join("tunnels.json"), b"later").unwrap();
        apply_pending_restore(root).unwrap();
        assert_eq!(fs::read(root.join("tunnels.json")).unwrap(), b"later");
        assert_eq!(file_sha256(&archive).unwrap(), archive_hash);
    }
}

#[test]
fn same_path_replacement_cannot_change_the_reviewed_browser_import_decision() {
    for (first_mixed, second_mixed) in [(true, false), (false, true), (true, true)] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = pack(root, &portable(), first_mixed, None);
        let first = serde_json::to_value(ArchiveReview::inspect(&path, None).unwrap()).unwrap();
        let reviewed = first["reviewId"].as_str().unwrap();
        assert_eq!(reviewed.len(), 64);
        assert_eq!(first["files"][0]["path"], PORTABLE);
        assert_eq!(
            first["files"].as_array().unwrap().len(),
            if first_mixed { 2 } else { 1 }
        );
        let mut changed: Value = serde_json::from_slice(&portable()).unwrap();
        changed["identities"][0]["name"] = json!("Another valid owner");
        fs::remove_file(&path).unwrap();
        let replacement = pack(
            root,
            &serde_json::to_vec(&changed).unwrap(),
            second_mixed,
            None,
        );
        assert_eq!(replacement, path);
        let latest = serde_json::to_value(ArchiveReview::inspect(&path, None).unwrap()).unwrap();
        let latest_id = latest["reviewId"].as_str().unwrap();
        assert_ne!(reviewed, latest_id);
        let digest = file_sha256(&path).unwrap();
        for id in [reviewed, "", "invalid"] {
            let error = stage_reviewed_restore_to_dir(root, &path, None, Some(id)).unwrap_err();
            assert_eq!(error, "BACKUP_REVIEW_CHANGED");
            assert_clean(root);
            assert_eq!(file_sha256(&path).unwrap(), digest);
        }
        let result = stage_reviewed_restore_to_dir(root, &path, None, Some(latest_id)).unwrap();
        assert!(result.message.contains("not imported"));
        assert_eq!(result.restart_required, second_mixed);
        apply_pending_restore(root).unwrap();
        assert_clean(root);
        assert_eq!(root.join("tunnels.json").exists(), second_mixed);
        assert_eq!(file_sha256(&path).unwrap(), digest);
    }
}

#[test]
fn identity_only_archive_is_verified_and_reported_without_a_restart_or_generation_change() {
    for (payload, password) in [
        (portable(), None),
        (with_history(), Some("fixture-password")),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let original = crate::runtime::generation::current(root).unwrap();
        let archive = pack(root, &payload, false, password);
        let hash = file_sha256(&archive).unwrap();
        let inspection = inspect_archive(&archive, password).unwrap();
        assert!(paths::destination(root, &inspection, PORTABLE).is_err());
        let staged = stage_restore_to_dir(root, &archive, password).unwrap();
        assert_eq!(staged.manifest, inspection);
        assert!(!staged.restart_required);
        assert!(staged.message.contains("not imported"));
        assert_clean(root);
        apply_pending_restore(root).unwrap();
        assert_clean(root);
        assert_eq!(crate::runtime::generation::current(root).unwrap(), original);
        assert_eq!(file_sha256(&archive).unwrap(), hash);
    }
}

#[test]
fn identity_only_intents_from_older_builds_are_rechecked_and_consumed_without_publication() {
    for kind in ["valid", "invalid", "changed", "unprotected", "duplicate"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let original = crate::runtime::generation::current(root).unwrap();
        let mut manifest = BackupManifest::new("0.6.9".into(), "custom".into(), false);
        let bytes = match kind {
            "invalid" => b"{}".to_vec(),
            "unprotected" => with_history(),
            _ => portable(),
        };
        let path = root.join(PENDING_RESTORE_DIR).join(PORTABLE);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, &bytes).unwrap();
        manifest.add_file(PORTABLE.into(), bytes_sha256(&bytes), bytes.len() as u64);
        if kind == "duplicate" {
            manifest.files.push(manifest.files[0].clone());
        }
        if kind == "changed" {
            fs::write(&path, b"changed").unwrap();
        }
        let intent = RestoreIntent {
            resumed_staging: None,
            staged_at: 1,
            manifest,
        };
        fs::write(
            root.join(RESTORE_INTENT_FILE),
            serde_json::to_vec(&intent).unwrap(),
        )
        .unwrap();
        if kind == "valid" {
            apply_pending_restore(root).unwrap();
            apply_pending_restore(root).unwrap();
            assert_clean(root);
        } else {
            let error = apply_pending_restore(root).unwrap_err();
            let expected = match kind {
                "invalid" => "browser-backup-format",
                "unprotected" => "Unprotected browser history",
                "duplicate" => "Duplicate backup entry",
                _ => "Staged restore data changed",
            };
            assert!(error.contains(expected), "{error}");
            assert!(path.exists());
            assert!(root.join(RESTORE_INTENT_FILE).exists());
            assert!(!root.join(JOURNAL_FILE).exists());
            assert!(!root.join(INBOX).exists());
        }
        assert_eq!(crate::runtime::generation::current(root).unwrap(), original);
        assert!(!root.join("backups").exists());
    }
}

#[test]
fn rejected_mixed_payloads_never_prepare_a_core_replacement() {
    let unprotected = with_history();
    for (payload, expected) in [
        (&b"{}"[..], "browser-backup-format"),
        (unprotected.as_slice(), "Unprotected browser history"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let archive = pack(root, payload, true, None);
        let digest = file_sha256(&archive).unwrap();
        fs::write(root.join("tunnels.json"), b"untouched").unwrap();
        let error = stage_restore_to_dir(root, &archive, None).unwrap_err();
        assert!(error.contains(expected), "{error}");
        assert_clean(root);
        assert_eq!(file_sha256(&archive).unwrap(), digest);
        assert_eq!(fs::read(root.join("tunnels.json")).unwrap(), b"untouched");
    }
}

#[test]
fn mixed_session_database_keeps_core_policy_and_unrelated_data_but_no_raw_browser_rows() {
    use rusqlite::Connection;
    for previously_staged in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let core = root.join("session-source.db");
        let browser = root.join("browser-source.json");
        let pending = root.join(PENDING_RESTORE_DIR);
        fs::write(&browser, portable()).unwrap();
        Connection::open(&core)
            .unwrap()
            .execute_batch(
                "CREATE TABLE Browser_Preferences(value TEXT);
             INSERT INTO Browser_Preferences VALUES('old-network-choice');
             CREATE TABLE browser_bookmarks(value TEXT);
             INSERT INTO browser_bookmarks VALUES('historical-bookmark');
             CREATE TABLE browser_download_display(value INTEGER);
             INSERT INTO browser_download_display VALUES(1);
             CREATE TABLE core_document_preferences(id INTEGER PRIMARY KEY,
               schema_version INTEGER NOT NULL, revision INTEGER NOT NULL, scripts INTEGER NOT NULL,
               link_target TEXT NOT NULL, migration TEXT NOT NULL, link_warning INTEGER NOT NULL);
             INSERT INTO core_document_preferences VALUES(1,1,23,0,'system','migrated',0);
             CREATE TABLE retained(value TEXT);
             INSERT INTO retained VALUES('preserved');",
            )
            .unwrap();
        let source_hash = file_sha256(&core).unwrap();
        let files = [
            StagedFile {
                archive_path: PORTABLE.into(),
                disk_path: browser,
            },
            StagedFile {
                archive_path: "databases/taomni.db".into(),
                disk_path: core.clone(),
            },
        ];
        let archive = root.join("session.taobak");
        pack_staged_archive(&files, "0.6.9", "custom", None, &archive).unwrap();
        let archived_hash = file_sha256(&archive).unwrap();
        let original = inspect_archive(&archive, None).unwrap();
        if previously_staged {
            for file in &files {
                let path = pending.join(&file.archive_path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::copy(&file.disk_path, path).unwrap();
            }
            fs::write(
                root.join(RESTORE_INTENT_FILE),
                serde_json::to_vec(&RestoreIntent {
                    resumed_staging: None,
                    staged_at: 1,
                    manifest: original,
                })
                .unwrap(),
            )
            .unwrap();
        } else {
            let staged = stage_restore_to_dir(root, &archive, None).unwrap();
            assert_eq!(staged.manifest, original);
            assert!(!pending.join(PORTABLE).exists());
            let sanitized = pending.join("databases/taomni.db");
            assert_ne!(file_sha256(&sanitized).unwrap(), source_hash);
            assert!(
                !fs::read(sanitized)
                    .unwrap()
                    .windows(18)
                    .any(|part| part == b"old-network-choice")
            );
        }
        apply_pending_restore(root).unwrap();
        assert_clean(root);
        let db = Connection::open(root.join("taomni.db")).unwrap();
        for table in [
            "browser_preferences",
            "browser_bookmarks",
            "browser_download_display",
        ] {
            let count: i64 = db
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(count, 0);
        }
        assert_eq!(
            db.query_row(
                "SELECT revision, scripts, link_target FROM core_document_preferences",
                [],
                |r| Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, bool>(1)?,
                    r.get::<_, String>(2)?
                ))
            )
            .unwrap(),
            (23, false, "system".into())
        );
        assert_eq!(
            db.query_row("SELECT value FROM retained", [], |r| r.get::<_, String>(0))
                .unwrap(),
            "preserved"
        );
        assert_eq!(file_sha256(&core).unwrap(), source_hash);
        assert_eq!(file_sha256(&archive).unwrap(), archived_hash);
    }
}

#[test]
fn a_corrupt_digest_in_either_member_prevents_inspection_and_staging() {
    use std::io::Write;
    for bad_member in [PORTABLE, OTHER] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let archive = root.join("bad-digest.taobak");
        let mut manifest = BackupManifest::new("0.6.9".into(), "custom".into(), false);
        let mut zip = zip::ZipWriter::new(File::create(&archive).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for (name, data) in [(PORTABLE, portable().as_slice()), (OTHER, NEW)] {
            let digest = if name == bad_member {
                "0".repeat(64)
            } else {
                bytes_sha256(data)
            };
            manifest.add_file(name.into(), digest, data.len() as u64);
            zip.start_file(name, options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.start_file("manifest.json", options).unwrap();
        zip.write_all(&manifest.to_json_bytes().unwrap()).unwrap();
        zip.finish().unwrap();
        let before = file_sha256(&archive).unwrap();
        let reason = format!("Checksum mismatch for {bad_member}");
        assert_eq!(inspect_archive(&archive, None).unwrap_err(), reason);
        assert_eq!(
            stage_restore_to_dir(root, &archive, None).unwrap_err(),
            reason
        );
        assert_clean(root);
        assert_eq!(file_sha256(&archive).unwrap(), before);
        assert!(!root.join("tunnels.json").exists());
    }
}

#[test]
fn a_mixed_intent_left_by_an_older_build_is_rechecked_and_never_replays_its_browser_segment() {
    for kind in ["valid", "changed", "invalid", "unprotected"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let pending = root.join(PENDING_RESTORE_DIR);
        let mut manifest = BackupManifest::new("0.6.9".into(), "custom".into(), false);
        let payload = match kind {
            "invalid" => b"{}".to_vec(),
            "unprotected" => with_history(),
            _ => portable(),
        };
        for (name, bytes) in [(PORTABLE, payload.as_slice()), (OTHER, NEW)] {
            let path = pending.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, bytes).unwrap();
            manifest.add_file(name.to_owned(), bytes_sha256(bytes), bytes.len() as u64);
        }
        if kind == "changed" {
            fs::write(pending.join(PORTABLE), b"changed").unwrap();
        }
        let intent = RestoreIntent {
            resumed_staging: None,
            staged_at: 1,
            manifest,
        };
        fs::write(
            root.join(RESTORE_INTENT_FILE),
            serde_json::to_vec(&intent).unwrap(),
        )
        .unwrap();
        fs::write(root.join("tunnels.json"), b"untouched").unwrap();
        if kind == "valid" {
            apply_pending_restore(root).unwrap();
            assert_clean(root);
            assert_eq!(fs::read(root.join("tunnels.json")).unwrap(), NEW);
        } else {
            let error = apply_pending_restore(root).unwrap_err();
            let expected = match kind {
                "changed" => "Staged restore data changed",
                "unprotected" => "Unprotected browser history",
                _ => "browser-backup-format",
            };
            assert!(error.contains(expected), "{error}");
            assert!(root.join(RESTORE_INTENT_FILE).exists());
            assert!(!root.join(JOURNAL_FILE).exists());
            assert!(!root.join(INBOX).exists());
            assert_eq!(fs::read(root.join("tunnels.json")).unwrap(), b"untouched");
        }
    }
}
