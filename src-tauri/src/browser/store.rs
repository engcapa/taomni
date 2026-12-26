//! Main-database tables for browser data that belongs in backups (design §8.2).
//!
//! Bookmarks and preferences live in `taomni.db`, so they follow the profile's
//! consistency snapshot. History, recently-closed entries, session checkpoints
//! and download logs live outside `taomni.db` in `browser/private` (see
//! [`super::history`]) and are excluded from backups.
//!
//! Migration is incremental and idempotent: `init_tables` only creates tables
//! and the default preferences row when missing, so old databases and restored
//! legacy backups obtain empty tables without touching existing rows.

use super::model::{
    BrowserBookmark, BrowserError, BrowserNetworkPreferences, ErrorCode, PREFERENCES_SCHEMA,
};
use super::model::{sanitize_title, title_fallback};
use super::policy::validate_web_url;
use rusqlite::{Connection, OptionalExtension, params};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PREFERENCES_ROW_ID: i64 = 1;

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn sql_literal(json: &str) -> String {
    json.replace('\'', "''")
}

/// Create browser tables and the default preferences row. Called from
/// `session::db::init_db` on every desktop start, including after restoring an
/// older backup that has no browser tables.
pub fn init_tables(conn: &Connection) -> rusqlite::Result<()> {
    let default_network = sql_literal(
        &serde_json::to_string(&BrowserNetworkPreferences::web_default()).unwrap_or_default(),
    );
    let default_local_html = sql_literal(
        &serde_json::to_string(&super::model::LocalHtmlPreferences::default()).unwrap_or_default(),
    );
    let sql = format!(
        "CREATE TABLE IF NOT EXISTS browser_bookmarks (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            url TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_browser_bookmarks_created
            ON browser_bookmarks(created_at DESC);

        CREATE TABLE IF NOT EXISTS browser_download_display (id INTEGER PRIMARY KEY CHECK(id=1),show_completed INTEGER NOT NULL DEFAULT 1 CHECK(show_completed IN(0,1)));
        INSERT OR IGNORE INTO browser_download_display(id) VALUES(1);
        CREATE TABLE IF NOT EXISTS browser_preferences (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            schema_version INTEGER NOT NULL DEFAULT {schema},
            revision INTEGER NOT NULL DEFAULT 0,
            link_target TEXT NOT NULL DEFAULT 'internal',
            search_template TEXT NOT NULL DEFAULT '{search}',
            network TEXT NOT NULL DEFAULT '{network}',
            local_html TEXT NOT NULL DEFAULT '{local_html}'
        );
        INSERT OR IGNORE INTO browser_preferences (id, network) VALUES (1, '{network}');",
        schema = PREFERENCES_SCHEMA,
        search = super::model::DEFAULT_SEARCH_TEMPLATE,
        network = default_network,
        local_html = default_local_html,
    );
    conn.execute_batch(&sql)
}

#[derive(Debug, Clone)]
pub struct StoredPreferencesRow {
    pub schema_version: u32,
    pub revision: u64,
    pub link_target: String,
    pub search_template: String,
    pub network: String,
    pub local_html: String,
}

pub fn load_preferences_row(
    conn: &Connection,
) -> Result<Option<StoredPreferencesRow>, BrowserError> {
    conn.query_row(
        "SELECT schema_version, revision, link_target, search_template, network, local_html
         FROM browser_preferences WHERE id = ?1",
        params![PREFERENCES_ROW_ID],
        |row| {
            let schema_version: i64 = row.get(0)?;
            let revision: i64 = row.get(1)?;
            Ok(StoredPreferencesRow {
                schema_version: schema_version.max(0) as u32,
                revision: revision.max(0) as u64,
                link_target: row.get(2)?,
                search_template: row.get(3)?,
                network: row.get(4)?,
                local_html: row.get(5)?,
            })
        },
    )
    .optional()
    .map_err(|_| BrowserError::storage("preferences-read"))
}

/// Update the singleton preferences row with optimistic concurrency. Returns
/// `Ok(false)` when the stored revision no longer matches `expected_revision`.
pub fn update_preferences_row(
    conn: &Connection,
    expected_revision: u64,
    preferences: &super::model::BrowserPreferences,
) -> Result<bool, BrowserError> {
    let network = serde_json::to_string(&preferences.network)
        .map_err(|_| BrowserError::storage("preferences-write"))?;
    let local_html = serde_json::to_string(&preferences.local_html)
        .map_err(|_| BrowserError::storage("preferences-write"))?;
    let tx = conn
        .unchecked_transaction()
        .map_err(|_| BrowserError::storage("preferences-write"))?;
    let current: Option<(i64, i64)> = tx
        .query_row(
            "SELECT schema_version, revision FROM browser_preferences WHERE id = ?1",
            params![PREFERENCES_ROW_ID],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|_| BrowserError::storage("preferences-write"))?;
    match current {
        None => {
            tx.execute(
                "INSERT INTO browser_preferences
                    (id, schema_version, revision, link_target, search_template, network, local_html)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    PREFERENCES_ROW_ID,
                    PREFERENCES_SCHEMA as i64,
                    (expected_revision.saturating_add(1)) as i64,
                    preferences.link_target,
                    preferences.search_template,
                    network,
                    local_html,
                ],
            )
            .map_err(|_| BrowserError::storage("preferences-write"))?;
        }
        Some((schema_version, revision)) => {
            if schema_version as u32 > PREFERENCES_SCHEMA {
                return Err(
                    BrowserError::new(ErrorCode::Unsupported, false).detail("preferences-schema")
                );
            }
            if revision as u64 != expected_revision {
                return Ok(false);
            }
            let changed = tx
                .execute(
                    "UPDATE browser_preferences
                     SET schema_version = ?1, revision = ?2, link_target = ?3,
                         search_template = ?4, network = ?5, local_html = ?6
                     WHERE id = ?7 AND revision = ?8",
                    params![
                        PREFERENCES_SCHEMA as i64,
                        (expected_revision.saturating_add(1)) as i64,
                        preferences.link_target,
                        preferences.search_template,
                        network,
                        local_html,
                        PREFERENCES_ROW_ID,
                        revision,
                    ],
                )
                .map_err(|_| BrowserError::storage("preferences-write"))?;
            if changed == 0 {
                return Ok(false);
            }
        }
    }
    tx.commit()
        .map_err(|_| BrowserError::storage("preferences-write"))?;
    Ok(true)
}

/// Canonical bookmark URL: validated HTTP(S), default port and host casing
/// normalized by the URL parser. Fragments are kept so single-page routes such
/// as `https://example.org/#/dashboard` remain distinct bookmarks.
pub fn canonical_bookmark_url(raw: &str) -> Result<String, BrowserError> {
    Ok(validate_web_url(raw)?.to_string())
}

fn bookmark_title(raw: &str, url: &str) -> String {
    let cleaned = sanitize_title(raw);
    if !cleaned.is_empty() {
        return cleaned;
    }
    let fallback = title_fallback(Some(url));
    if fallback.is_empty() {
        "bookmark".into()
    } else {
        fallback
    }
}

pub fn list_bookmarks(conn: &Connection) -> Result<Vec<BrowserBookmark>, BrowserError> {
    let mut statement = conn
        .prepare(
            "SELECT id, title, url, created_at FROM browser_bookmarks
             ORDER BY created_at DESC, rowid DESC",
        )
        .map_err(|_| BrowserError::storage("bookmarks-read"))?;
    let rows = statement
        .query_map([], |row| {
            Ok(BrowserBookmark {
                id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                created_at: row.get::<_, i64>(3)?.max(0) as u64,
                updated_at: None,
            })
        })
        .map_err(|_| BrowserError::storage("bookmarks-read"))?;
    let mut bookmarks = Vec::new();
    for row in rows {
        bookmarks.push(row.map_err(|_| BrowserError::storage("bookmarks-read"))?);
    }
    Ok(bookmarks)
}

fn find_bookmark_by_url(
    conn: &Connection,
    url: &str,
) -> Result<Option<BrowserBookmark>, BrowserError> {
    conn.query_row(
        "SELECT id, title, url, created_at FROM browser_bookmarks WHERE url = ?1
         ORDER BY created_at ASC LIMIT 1",
        params![url],
        |row| {
            Ok(BrowserBookmark {
                id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                created_at: row.get::<_, i64>(3)?.max(0) as u64,
                updated_at: None,
            })
        },
    )
    .optional()
    .map_err(|_| BrowserError::storage("bookmarks-read"))
}

fn find_bookmark_by_id(
    conn: &Connection,
    id: &str,
) -> Result<Option<BrowserBookmark>, BrowserError> {
    conn.query_row(
        "SELECT id, title, url, created_at FROM browser_bookmarks WHERE id = ?1",
        params![id],
        |row| {
            Ok(BrowserBookmark {
                id: row.get(0)?,
                title: row.get(1)?,
                url: row.get(2)?,
                created_at: row.get::<_, i64>(3)?.max(0) as u64,
                updated_at: None,
            })
        },
    )
    .optional()
    .map_err(|_| BrowserError::storage("bookmarks-read"))
}

#[derive(Debug, Clone, PartialEq)]
pub enum BookmarkMutation {
    Added {
        bookmark: BrowserBookmark,
        duplicate: bool,
    },
    Updated {
        bookmark: BrowserBookmark,
    },
    Removed {
        bookmark: BrowserBookmark,
    },
}

impl BookmarkMutation {
    pub fn bookmark(&self) -> &BrowserBookmark {
        match self {
            Self::Added { bookmark, .. }
            | Self::Updated { bookmark }
            | Self::Removed { bookmark } => bookmark,
        }
    }

    pub fn operation(&self) -> &'static str {
        match self {
            Self::Added { .. } => "add",
            Self::Updated { .. } => "update",
            Self::Removed { .. } => "remove",
        }
    }

    /// Structured `browser_apply` result payload used by the library panel for
    /// rendering and undo (the removed bookmark is returned for re-adding).
    pub fn to_result(&self) -> serde_json::Value {
        let duplicate = matches!(
            self,
            Self::Added {
                duplicate: true,
                ..
            }
        );
        serde_json::json!({
            "operation": self.operation(),
            "bookmark": self.bookmark(),
            "duplicate": duplicate,
        })
    }
}

pub fn add_bookmark(
    conn: &Connection,
    title: &str,
    url: &str,
) -> Result<BookmarkMutation, BrowserError> {
    let url = canonical_bookmark_url(url)?;
    if let Some(existing) = find_bookmark_by_url(conn, &url)? {
        return Ok(BookmarkMutation::Added {
            bookmark: existing,
            duplicate: true,
        });
    }
    let bookmark = BrowserBookmark {
        id: uuid::Uuid::new_v4().to_string(),
        title: bookmark_title(title, &url),
        url,
        created_at: now_ms(),
        updated_at: None,
    };
    conn.execute(
        "INSERT INTO browser_bookmarks (id, title, url, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![
            bookmark.id,
            bookmark.title,
            bookmark.url,
            bookmark.created_at as i64
        ],
    )
    .map_err(|_| BrowserError::storage("bookmarks-write"))?;
    Ok(BookmarkMutation::Added {
        bookmark,
        duplicate: false,
    })
}

pub fn update_bookmark(
    conn: &Connection,
    id: &str,
    title: &str,
    url: &str,
) -> Result<BookmarkMutation, BrowserError> {
    let Some(existing) = find_bookmark_by_id(conn, id)? else {
        return Err(BrowserError::new(ErrorCode::NotFound, false).detail("bookmark"));
    };
    let url = canonical_bookmark_url(url)?;
    if let Some(other) = find_bookmark_by_url(conn, &url)? {
        if other.id != existing.id {
            return Err(BrowserError::new(ErrorCode::Exists, false).detail("bookmark-url"));
        }
    }
    let updated = BrowserBookmark {
        id: existing.id,
        title: bookmark_title(title, &url),
        url,
        created_at: existing.created_at,
        updated_at: Some(now_ms()),
    };
    conn.execute(
        "UPDATE browser_bookmarks SET title = ?1, url = ?2 WHERE id = ?3",
        params![updated.title, updated.url, updated.id],
    )
    .map_err(|_| BrowserError::storage("bookmarks-write"))?;
    Ok(BookmarkMutation::Updated { bookmark: updated })
}

pub fn remove_bookmark(conn: &Connection, id: &str) -> Result<BookmarkMutation, BrowserError> {
    let Some(existing) = find_bookmark_by_id(conn, id)? else {
        return Err(BrowserError::new(ErrorCode::NotFound, false).detail("bookmark"));
    };
    conn.execute("DELETE FROM browser_bookmarks WHERE id = ?1", params![id])
        .map_err(|_| BrowserError::storage("bookmarks-write"))?;
    Ok(BookmarkMutation::Removed { bookmark: existing })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::model::BrowserPreferences;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        init_tables(&conn).unwrap();
        conn
    }

    #[test]
    fn init_is_idempotent_and_old_database_upgrades_in_place() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE sessions (id TEXT PRIMARY KEY, name TEXT NOT NULL);")
            .unwrap();
        init_tables(&conn).unwrap();
        init_tables(&conn).unwrap();
        let bookmarks = list_bookmarks(&conn).unwrap();
        assert!(bookmarks.is_empty());
        let row = load_preferences_row(&conn).unwrap().unwrap();
        assert_eq!(row.schema_version, PREFERENCES_SCHEMA);
        assert_eq!(row.revision, 0);
        assert_eq!(row.link_target, "internal");
    }

    #[test]
    fn old_table_defaults_do_not_override_new_profiles_or_saved_choices() {
        let conn = db();
        let sql: String = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name = 'browser_preferences'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        conn.execute("DROP TABLE browser_preferences", []).unwrap();
        conn.execute_batch(&sql.replace(r#""mode":"none""#, r#""mode":"app""#))
            .unwrap();
        init_tables(&conn).unwrap();
        let row = load_preferences_row(&conn).unwrap().unwrap();
        let route: BrowserNetworkPreferences = serde_json::from_str(&row.network).unwrap();
        assert_eq!(route.mode, "none");
        let local: super::super::model::LocalHtmlPreferences =
            serde_json::from_str(&row.local_html).unwrap();
        assert_eq!(local.network.mode, "app");
        assert_eq!(local.network_policy, "block");
        for mode in ["app", "custom", "none"] {
            let mut route = route.clone();
            route.mode = mode.into();
            route.custom.host = "proxy.example".into();
            route.custom.password_ref = "vault:previous".into();
            let json = serde_json::to_string(&route).unwrap();
            conn.execute("UPDATE browser_preferences SET network = ?1", [&json])
                .unwrap();
            init_tables(&conn).unwrap();
            let saved = load_preferences_row(&conn).unwrap().unwrap();
            assert_eq!(saved.revision, 0);
            assert_eq!(saved.network, json);
            assert_eq!(saved.local_html, row.local_html);
        }
    }

    #[test]
    fn bookmarks_validate_dedupe_edit_and_remove_for_undo() {
        let conn = db();
        let added = add_bookmark(
            &conn,
            "  Example\u{202e}  ",
            "https://Example.ORG:443/a#frag",
        )
        .unwrap();
        let BookmarkMutation::Added {
            bookmark,
            duplicate,
        } = added.clone()
        else {
            panic!("expected add");
        };
        assert!(!duplicate);
        assert_eq!(bookmark.url, "https://example.org/a#frag");
        assert_eq!(bookmark.title, "Example");
        // Duplicate canonical URL returns the existing bookmark, no new row.
        let again = add_bookmark(&conn, "Other", "https://example.org/a#frag").unwrap();
        let BookmarkMutation::Added {
            bookmark: b2,
            duplicate,
        } = again
        else {
            panic!("expected add");
        };
        assert!(duplicate);
        assert_eq!(b2.id, bookmark.id);
        assert_eq!(list_bookmarks(&conn).unwrap().len(), 1);
        // Edit title and URL.
        let updated =
            update_bookmark(&conn, &bookmark.id, "Docs", "https://example.org/docs").unwrap();
        assert_eq!(updated.bookmark().title, "Docs");
        assert_eq!(updated.bookmark().url, "https://example.org/docs");
        // Credentials are rejected for add and update.
        assert_eq!(
            add_bookmark(&conn, "x", "https://user:pass@example.org/")
                .unwrap_err()
                .code,
            ErrorCode::InvalidUrl
        );
        assert!(update_bookmark(&conn, &bookmark.id, "x", "javascript:alert(1)").is_err());
        // Removing returns the record for undo, and undo re-adds it.
        let removed = remove_bookmark(&conn, &bookmark.id).unwrap();
        assert_eq!(removed.operation(), "remove");
        assert_eq!(removed.bookmark().title, "Docs");
        assert!(list_bookmarks(&conn).unwrap().is_empty());
        let restored =
            add_bookmark(&conn, &removed.bookmark().title, &removed.bookmark().url).unwrap();
        assert_eq!(restored.bookmark().url, "https://example.org/docs");
        assert!(remove_bookmark(&conn, &bookmark.id).is_err());
    }

    #[test]
    fn duplicate_edit_target_is_rejected() {
        let conn = db();
        let a = add_bookmark(&conn, "A", "https://example.org/a").unwrap();
        let _b = add_bookmark(&conn, "B", "https://example.org/b").unwrap();
        let error = update_bookmark(
            &conn,
            a.bookmark().id.as_str(),
            "A",
            "https://example.org/b",
        )
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::Exists);
    }

    #[test]
    fn preferences_update_enforces_revision_and_preserves_newer_schema() {
        let conn = db();
        let mut prefs = BrowserPreferences::default();
        prefs.search_template = super::super::model::GOOGLE_SEARCH_TEMPLATE.into();
        prefs.link_target = "system".into();
        assert!(update_preferences_row(&conn, 0, &prefs).unwrap());
        let row = load_preferences_row(&conn).unwrap().unwrap();
        assert_eq!(row.revision, 1);
        assert_eq!(row.link_target, "system");
        // Stale revision does not overwrite.
        let mut stale = prefs.clone();
        stale.link_target = "internal".into();
        assert!(!update_preferences_row(&conn, 0, &stale).unwrap());
        assert_eq!(
            load_preferences_row(&conn).unwrap().unwrap().link_target,
            "system"
        );
        // A newer schema version is never overwritten.
        conn.execute(
            "UPDATE browser_preferences SET schema_version = 9 WHERE id = 1",
            [],
        )
        .unwrap();
        assert_eq!(
            update_preferences_row(&conn, 1, &prefs).unwrap_err().code,
            ErrorCode::Unsupported
        );
        assert_eq!(
            load_preferences_row(&conn).unwrap().unwrap().schema_version,
            9
        );
    }

    #[test]
    fn preferences_default_row_is_recreated_when_missing() {
        let conn = db();
        conn.execute("DELETE FROM browser_preferences", []).unwrap();
        assert!(load_preferences_row(&conn).unwrap().is_none());
        assert!(update_preferences_row(&conn, 0, &BrowserPreferences::default()).unwrap());
        let row = load_preferences_row(&conn).unwrap().unwrap();
        assert_eq!(row.revision, 1);
        assert!(row.network.contains("\"mode\":\"none\""));
    }
}
