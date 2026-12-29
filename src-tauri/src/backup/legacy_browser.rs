//! Compatibility boundary for the retired browser payload in Core backups.
//! Operate on acquired staging copies and validated archive bytes only.
//! Never access browser runtime, private identities, or live navigation/state.
use super::manifest::{BackupFileEntry, BackupManifest, bytes_sha256};
use rusqlite::Connection;
use std::{io::Read, path::Path};

pub(crate) const MEMBER: &str = "browser/portable-v1.json";

/// A Core restore must not silently install an unrelated Browser profile.
/// The transitional Browser-only import has no Core data to apply. Keep
/// that separate path until the old identity manager retires in 01G.
pub(crate) fn mixed_restore(manifest: &BackupManifest) -> bool {
    manifest.files.len() > 1 && manifest.files.iter().any(|file| file.path == MEMBER)
}

/// Earlier builds may have staged both parts before this application starts.
/// Check the original bytes even though they will never be published. A
/// modified or invalid staged member must fail the whole restore before the
/// journal, profile generation and live destinations change.
pub(crate) fn verify_staged(
    source: &Path,
    entry: &BackupFileEntry,
    encrypted: bool,
) -> Result<(), String> {
    const LIMIT: u64 = taomni_browser_routing::portable::MAX_BYTES as u64;
    if entry.size_bytes > LIMIT {
        return Err("browser-backup-size".into());
    }
    let mut bytes = Vec::new();
    crate::plugin::data_contract::open_regular(source)
        .map_err(|_| "Staged restore data changed")?
        .take(entry.size_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Staged restore data changed")?;
    if bytes.len() as u64 != entry.size_bytes || bytes_sha256(&bytes) != entry.sha256 {
        return Err("Staged restore data changed".into());
    }
    validate_payload(&bytes, encrypted)
}

pub(crate) fn validate_payload(bytes: &[u8], encrypted: bool) -> Result<(), String> {
    let portable = taomni_browser_routing::portable::decode(bytes).map_err(str::to_owned)?;
    if portable.history_included && !encrypted {
        return Err("Unprotected browser history is not accepted".into());
    }
    Ok(())
}

/// Only an acquired hot-backup copy or a verified disposable restore copy
/// may be passed here. Never take a live database or an original archive.
/// Legacy browser singleton rows must not travel around the typed export.
pub(crate) fn omit_legacy_snapshot_rows(snapshot: &Connection) -> Result<(), String> {
    let mut changed = false;
    snapshot
        .execute_batch("PRAGMA trusted_schema=OFF; PRAGMA main.secure_delete=ON;")
        .map_err(|_| "browser-backup-snapshot")?;
    let tx = snapshot
        .unchecked_transaction()
        .map_err(|_| "browser-backup-snapshot")?;
    for table in [
        "browser_preferences",
        "browser_bookmarks",
        "browser_download_display",
        // The queued renderer observation belongs only to the originating
        // profile generation. Explicit Core script/link choices are separate.
        "core_document_upgrade_input",
    ] {
        let kind: Option<String> = tx
            .query_row(
                "SELECT (SELECT type FROM pragma_table_list
                         WHERE schema='main' AND name=?1 COLLATE NOCASE)",
                [table],
                |r| r.get(0),
            )
            .map_err(|_| "browser-backup-snapshot")?;
        let Some(kind) = kind else { continue };
        // Historical tables were independent. Refuse unknown relationships
        // before a trigger or a cascading delete can modify unrelated data.
        let linked: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM main.sqlite_schema
                            WHERE type='trigger' AND tbl_name=?1 COLLATE NOCASE)
                 OR EXISTS(SELECT 1 FROM temp.sqlite_schema
                            WHERE type='trigger' AND tbl_name=?1 COLLATE NOCASE)
                 OR EXISTS(SELECT 1 FROM main.sqlite_schema AS s,
                                           pragma_foreign_key_list(s.name, 'main') AS fk
                            WHERE s.type='table' AND fk.[table]=?1 COLLATE NOCASE)",
                [table],
                |r| r.get(0),
            )
            .map_err(|_| "browser-backup-snapshot")?;
        if kind != "table" || linked {
            return Err("browser-backup-snapshot".into());
        }
        changed |= tx
            .execute(&format!("DELETE FROM main.{table}"), [])
            .map_err(|_| "browser-backup-snapshot")?
            > 0;
    }
    tx.commit().map_err(|_| "browser-backup-snapshot")?;
    if changed {
        snapshot
            .execute_batch("VACUUM;")
            .map_err(|_| "browser-backup-snapshot")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use taomni_browser_routing::{portable as p, startup::StartupMode};

    #[test]
    fn staging_omits_only_known_legacy_tables_and_is_repeatable() {
        let directory = tempfile::tempdir().unwrap();
        let snapshot_path = directory.path().join("staged.sqlite");
        let conn = Connection::open(&snapshot_path).unwrap();
        conn.execute_batch(
            "
            CREATE TABLE browser_preferences(value TEXT);
            INSERT INTO browser_preferences VALUES('test-private-preference-marker');
            CREATE TABLE browser_bookmarks(value TEXT);
            INSERT INTO browser_bookmarks VALUES('test-private-bookmark-marker');
            CREATE TABLE browser_download_display(value TEXT);
            INSERT INTO browser_download_display VALUES('test-private-download-marker');
            CREATE TABLE unrelated(value TEXT);
            INSERT INTO unrelated VALUES('test-unrelated-marker');
        ",
        )
        .unwrap();
        omit_legacy_snapshot_rows(&conn).unwrap();
        omit_legacy_snapshot_rows(&conn).unwrap();
        for table in [
            "browser_preferences",
            "browser_bookmarks",
            "browser_download_display",
        ] {
            let count: i64 = conn
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(count, 0);
        }
        assert_eq!(
            conn.query_row("SELECT value FROM unrelated", [], |r| r.get::<_, String>(0))
                .unwrap(),
            "test-unrelated-marker"
        );
        drop(conn);
        let bytes = std::fs::read(snapshot_path).unwrap();
        for marker in [
            "test-private-preference-marker",
            "test-private-bookmark-marker",
            "test-private-download-marker",
        ] {
            assert!(
                !bytes
                    .windows(marker.len())
                    .any(|part| part == marker.as_bytes())
            );
        }
        assert!(
            bytes
                .windows("test-unrelated-marker".len())
                .any(|part| part == b"test-unrelated-marker")
        );
    }

    #[test]
    fn hot_snapshot_identifies_legacy_tables_using_sqlite_name_rules_in_main() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE Browser_Preferences(value TEXT);
             INSERT INTO main.browser_preferences VALUES('legacy');
             CREATE TEMP TABLE browser_preferences(value TEXT);
             INSERT INTO temp.browser_preferences VALUES('temporary');",
        )
        .unwrap();
        omit_legacy_snapshot_rows(&db).unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM main.browser_preferences", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap(),
            0
        );
        assert_eq!(
            db.query_row("SELECT value FROM temp.browser_preferences", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap(),
            "temporary"
        );
    }

    #[test]
    fn unexpected_legacy_schema_cannot_redirect_or_expand_a_snapshot_delete() {
        for definition in [
            "CREATE VIEW browser_preferences AS SELECT * FROM other;",
            "CREATE TABLE browser_preferences(value TEXT);
             INSERT INTO browser_preferences VALUES('legacy');
             CREATE TRIGGER unexpected AFTER DELETE ON browser_preferences BEGIN DELETE FROM other; END;",
            "CREATE TABLE browser_preferences(id INTEGER PRIMARY KEY);
             INSERT INTO browser_preferences VALUES(1);
             CREATE TABLE child(id INTEGER REFERENCES browser_preferences(id) ON DELETE CASCADE);
             INSERT INTO child VALUES(1);",
        ] {
            let db = Connection::open_in_memory().unwrap();
            db.execute_batch(
                "CREATE TABLE browser_bookmarks(value TEXT);
                 INSERT INTO browser_bookmarks VALUES('original');
                 CREATE TABLE other(value TEXT);
                 INSERT INTO other VALUES('unrelated');",
            ).unwrap();
            db.execute_batch(definition).unwrap();
            assert_eq!(omit_legacy_snapshot_rows(&db).unwrap_err(), "browser-backup-snapshot");
            for table in ["browser_bookmarks", "other"] {
                assert_eq!(
                    db.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row.get::<_, i64>(0)).unwrap(),
                    1
                );
            }
        }
    }

    #[test]
    fn absent_legacy_tables_leave_other_rows_intact() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE unrelated(value INTEGER); INSERT INTO unrelated VALUES(9);",
        )
        .unwrap();
        omit_legacy_snapshot_rows(&conn).unwrap();
        assert_eq!(
            conn.query_row("SELECT value FROM unrelated", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            9
        );
    }

    fn profile(history: bool) -> p::Profile {
        p::Profile {
            version: 1,
            default_id: "idn-test".into(),
            last_id: None,
            startup: StartupMode::Ask,
            history_included: history,
            unavailable_targets: vec![],
            rules: vec![],
            identities: vec![p::Identity {
                id: "idn-test".into(),
                name: "Fixture".into(),
                enabled: true,
                icon: None,
                color: None,
                preferences: p::Preferences {
                    link: p::LinkTarget::Internal,
                    search: "https://search.example/?q={query}".into(),
                    network: p::Network::Direct,
                    html_scripts: false,
                    html_network: p::HtmlNetwork::Block,
                    html_route: p::Network::Direct,
                    show_completed: false,
                },
                bookmarks: vec![],
                history: history.then(Vec::new),
            }],
        }
    }

    #[test]
    fn typed_validation_preserves_history_encryption_gate_and_error_codes() {
        let safe = p::encode(&profile(false)).unwrap();
        assert_eq!(validate_payload(&safe, false), Ok(()));
        assert_eq!(validate_payload(&safe, true), Ok(()));
        let history = p::encode(&profile(true)).unwrap();
        assert_eq!(
            validate_payload(&history, false).unwrap_err(),
            "Unprotected browser history is not accepted"
        );
        assert_eq!(validate_payload(&history, true), Ok(()));
        assert_eq!(
            validate_payload(b"{}", true).unwrap_err(),
            "browser-backup-format"
        );
        let mut invalid = profile(false);
        invalid.version = 2;
        let invalid_bytes = serde_json::to_vec(&invalid).unwrap();
        assert_eq!(
            validate_payload(&invalid_bytes, true).unwrap_err(),
            "browser-backup-version"
        );
    }
}
