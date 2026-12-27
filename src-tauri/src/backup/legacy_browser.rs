//! Compatibility boundary for the retired browser payload in Core backups.
//! Operate on acquired staging copies and validated archive bytes only.
//! Never access browser runtime, private identities, or live navigation/state.
use rusqlite::Connection;

pub(crate) fn validate_payload(bytes: &[u8], encrypted: bool) -> Result<(), String> {
    let portable = taomni_browser_routing::portable::decode(bytes).map_err(str::to_owned)?;
    if portable.history_included && !encrypted {
        return Err("Unprotected browser history is not accepted".into());
    }
    Ok(())
}

/// Called only on the acquired hot-backup copy, never on the live app DB.
/// Legacy browser singleton rows must not travel around the typed export.
pub(crate) fn omit_legacy_snapshot_rows(snapshot: &Connection) -> Result<(), String> {
    let mut changed = false;
    snapshot
        .execute_batch("PRAGMA secure_delete=ON;")
        .map_err(|_| "browser-backup-snapshot")?;
    let tx = snapshot
        .unchecked_transaction()
        .map_err(|_| "browser-backup-snapshot")?;
    for table in [
        "browser_preferences",
        "browser_bookmarks",
        "browser_download_display",
    ] {
        let exists: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
                [table],
                |r| r.get(0),
            )
            .map_err(|_| "browser-backup-snapshot")?;
        if exists {
            changed |= tx
                .execute(&format!("DELETE FROM {table}"), [])
                .map_err(|_| "browser-backup-snapshot")?
                > 0;
        }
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
