//! Private browsing database: history, recently closed pages and session
//! checkpoints (design §8.2).
//!
//! Everything here lives in `<data>/browser/private/browsing.sqlite`, outside
//! `taomni.db`, so it never enters backups. URLs and titles are sealed with the
//! per-profile key from [`super::crypto`]; only timestamps and a salted site
//! hash remain in clear for 30-day pruning and site filters. A clear generation
//! makes late visit callbacks harmless after the user clears history.

use super::crypto::{LocalCipher, read_existing_key};
use super::model::{BrowserError, HistoryEntry, HistoryPage, MAX_HISTORY_LIMIT, MAX_RECENT_CLOSED};
use super::model::{sanitize_title, title_fallback};
use super::paths;
use super::policy::validate_web_url;
use super::store::now_ms;
use crate::runtime::paths::ProfilePaths;
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};

pub const HISTORY_RETENTION_DAYS: i64 = 30;
pub const HISTORY_RETENTION_MS: u64 = (HISTORY_RETENTION_DAYS as u64) * 24 * 60 * 60 * 1000;
/// Reloading the same URL within this window refreshes the existing entry
/// instead of creating a new history row.
pub const VISIT_DEDUPE_WINDOW_MS: u64 = 5 * 60 * 1000;

const CTX_URL: &str = "browsing.url";
const CTX_TITLE: &str = "browsing.title";
const CTX_CLOSED_URL: &str = "closed.url";
const CTX_CLOSED_TITLE: &str = "closed.title";

pub struct HistoryStore {
    pub(crate) conn: Connection,
    pub(crate) paths: ProfilePaths,
    pub(crate) cipher: Option<LocalCipher>,
    last_day: Option<u64>,
}

/// A page that can be re-opened from the recently-closed stack.
#[derive(Debug, Clone, PartialEq)]
pub struct ClosedEntry {
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub zoom: f64,
}

fn open_private_db(path: &std::path::Path) -> rusqlite::Result<Connection> {
    use rusqlite::OpenFlags;
    Connection::open_with_flags(path, OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW)
}

fn storage(detail: &str) -> BrowserError {
    BrowserError::storage(detail)
}

fn day_of(now: u64) -> u64 {
    now / 86_400_000
}

pub fn site_hash_of(url: &str) -> String {
    let host = url::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(|host| host.to_ascii_lowercase()))
        .unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(host.as_bytes());
    hex::encode(hasher.finalize())
}

fn normalize_site_filter(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let host = if trimmed.contains("://") {
        url::Url::parse(trimmed)
            .ok()
            .and_then(|parsed| parsed.host_str().map(|host| host.to_ascii_lowercase()))
    } else {
        Some(
            trimmed
                .trim_end_matches('/')
                .trim_start_matches("www.")
                .to_ascii_lowercase(),
        )
    }?;
    if host.is_empty() {
        return None;
    }
    let mut hasher = Sha256::new();
    hasher.update(host.as_bytes());
    Some(hex::encode(hasher.finalize()))
}

impl HistoryStore {
    pub(super) fn open_for_clear(paths: &ProfilePaths) -> Result<Self, BrowserError> {
        use rusqlite::OpenFlags;
        let conn = Connection::open_with_flags(
            paths::browsing_db_path(paths),
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|_| storage("history-open"))?;
        conn.execute_batch("PRAGMA trusted_schema=OFF")
            .map_err(|_| storage("history-open"))?;
        conn.busy_timeout(std::time::Duration::from_millis(2000))
            .map_err(|_| storage("history-open"))?;
        Ok(Self {
            conn,
            paths: paths.clone(),
            cipher: None,
            last_day: None,
        })
    }
    pub fn open(paths: &ProfilePaths) -> Result<Self, BrowserError> {
        paths::ensure_private_dir(paths, None)?;
        let db_path = paths::browsing_db_path(paths);
        let existed = db_path.exists();
        let conn = open_private_db(&db_path).map_err(|_| storage("history-open"))?;
        #[cfg(unix)]
        if !existed {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&db_path, std::fs::Permissions::from_mode(0o600));
        }
        let _ = conn.busy_timeout(std::time::Duration::from_millis(2000));
        init_schema(&conn)?;
        let cipher = LocalCipher::open(paths).ok();
        Ok(Self {
            conn,
            paths: paths.clone(),
            cipher,
            last_day: None,
        })
    }

    /// Run schema creation immediately (used by tests and startup).
    /// Export already-retained visits only. No schema initialization, checkpoint,
    /// pruning, key creation or corruption bookkeeping is performed.
    pub(crate) fn backup_visits(
        paths: &ProfilePaths,
        limit: usize,
        now: u64,
    ) -> Result<Vec<HistoryEntry>, BrowserError> {
        use rusqlite::OpenFlags;
        let conn = Connection::open_with_flags(
            paths::browsing_db_path(paths),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|_| storage("browser-backup-history"))?;
        conn.execute_batch("PRAGMA trusted_schema=OFF;BEGIN;")
            .map_err(|_| storage("browser-backup-history"))?;
        let cutoff = now.saturating_sub(HISTORY_RETENTION_MS) as i64;
        let mut stmt=conn.prepare("SELECT id,url_enc,title_enc,visited_at FROM history WHERE visited_at >= ?1 ORDER BY visited_at DESC, seq DESC LIMIT ?2").map_err(|_|storage("browser-backup-history"))?;
        let it = stmt
            .query_map(params![cutoff, limit.saturating_add(1) as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .map_err(|_| storage("browser-backup-history"))?;
        let mut results = Vec::new();
        let mut reader = None;
        let mut bytes = 0usize;
        for row in it {
            if results.len() >= limit {
                return Err(storage("browser-backup-size"));
            }
            let (id, u, t, at) = row.map_err(|_| storage("browser-backup-history"))?;
            if reader.is_none() {
                reader = Some(LocalCipher::existing(paths)?);
            }
            let c = reader.as_ref().ok_or_else(|| storage("key-unavailable"))?;
            let url = c.open_text(CTX_URL, &u)?;
            let title = c.open_text(CTX_TITLE, &t)?;
            bytes = bytes.saturating_add(url.len() + title.len());
            if bytes > taomni_browser_routing::portable::MAX_BYTES {
                return Err(storage("browser-backup-size"));
            }
            results.push(HistoryEntry {
                id,
                url,
                title,
                visited_at: at.max(0) as u64,
            });
        }
        Ok(results)
    }

    pub fn open_existing(paths: &ProfilePaths) -> Result<Self, BrowserError> {
        paths::ensure_private_dir(paths, None)?;
        let conn = open_private_db(&paths::browsing_db_path(paths))
            .map_err(|_| storage("history-open"))?;
        let _ = conn.busy_timeout(std::time::Duration::from_millis(2000));
        init_schema(&conn)?;
        let cipher = match read_existing_key(paths) {
            Ok(Some(_)) => LocalCipher::open(paths).ok(),
            _ => None,
        };
        Ok(Self {
            conn,
            paths: paths.clone(),
            cipher,
            last_day: None,
        })
    }

    pub(crate) fn ensure_cipher(&mut self, create: bool) -> Result<&LocalCipher, BrowserError> {
        if self.cipher.is_none() {
            if create {
                self.cipher = Some(LocalCipher::open(&self.paths)?);
            } else {
                read_existing_key(&self.paths)?
                    .ok_or_else(|| BrowserError::storage("key-unavailable"))?;
                self.cipher = Some(LocalCipher::open(&self.paths)?);
            }
        }
        Ok(self.cipher.as_ref().expect("cipher initialized"))
    }

    pub(crate) fn isolate_corrupt(&self, source: &str, raw: &str, reason: &str) {
        let _ = self.conn.execute(
            "INSERT INTO corrupted_records (source, raw, reason, isolated_at) VALUES (?1, ?2, ?3, ?4)",
            params![source, raw, reason, now_ms() as i64],
        );
    }

    fn meta_get(&self, key: &str) -> Result<Option<String>, BrowserError> {
        self.conn
            .query_row(
                "SELECT value FROM browser_meta WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| storage("history-meta"))
    }

    fn meta_set(&self, key: &str, value: &str) -> Result<(), BrowserError> {
        self.conn
            .execute(
                "INSERT INTO browser_meta (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(|_| storage("history-meta"))?;
        Ok(())
    }

    pub fn history_generation(&self) -> Result<u64, BrowserError> {
        Ok(self
            .meta_get("history_generation")?
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0))
    }

    /// Delete rows older than the 30-day UTC cutoff. Called on open, on every
    /// write and read, and when the UTC day changes during a long run.
    pub fn prune(&mut self, now_ms: u64) -> Result<u64, BrowserError> {
        let cutoff = now_ms.saturating_sub(HISTORY_RETENTION_MS) as i64;
        let removed = self
            .conn
            .execute("DELETE FROM history WHERE visited_at < ?1", params![cutoff])
            .map_err(|_| storage("history-prune"))? as u64;
        let _ = self.conn.execute(
            "DELETE FROM recently_closed WHERE closed_at < ?1",
            params![cutoff],
        );
        self.last_day = Some(day_of(now_ms));
        Ok(removed)
    }

    /// Cross-day maintenance for long-running sessions: prune again whenever
    /// the UTC day changed since the previous prune, even before a new visit.
    pub fn maybe_prune_on_day_change(&mut self, now_ms: u64) -> Result<u64, BrowserError> {
        if self.last_day != Some(day_of(now_ms)) {
            return self.prune(now_ms);
        }
        Ok(0)
    }

    /// Record one committed top-level HTTP(S) GET visit. Returns `None` when
    /// the URL is not recordable or a concurrent clear advanced the generation.
    pub fn add_visit(
        &mut self,
        url: &str,
        title: &str,
        now_ms: u64,
        expected_generation: u64,
    ) -> Result<Option<HistoryEntry>, BrowserError> {
        let Ok(parsed) = validate_web_url(url) else {
            return Ok(None);
        };
        let url = parsed.to_string();
        if self.history_generation()? != expected_generation {
            return Ok(None);
        }
        self.prune(now_ms)?;
        let title = sanitize_title(title);
        let title = if title.is_empty() {
            let fallback = title_fallback(Some(&url));
            if fallback.is_empty() {
                "page".into()
            } else {
                fallback
            }
        } else {
            title
        };
        let site_hash = site_hash_of(&url);
        // Collapse back-to-back reloads of the same page.
        let latest: Option<(i64, String, String, i64)> = self
            .conn
            .query_row(
                "SELECT seq, id, url_enc, visited_at FROM history
                 ORDER BY visited_at DESC, seq DESC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
            .map_err(|_| storage("history-read"))?;
        if let Some((seq, id, url_enc, visited_at)) = latest {
            let recent = now_ms.saturating_sub(visited_at.max(0) as u64) <= VISIT_DEDUPE_WINDOW_MS;
            let same_url = self
                .ensure_cipher(false)
                .ok()
                .and_then(|cipher| cipher.open_text(CTX_URL, &url_enc).ok())
                .is_some_and(|previous| previous == url);
            if recent && same_url {
                let cipher = self.ensure_cipher(true)?;
                let title_enc = cipher.seal_text(CTX_TITLE, &title)?;
                self.conn
                    .execute(
                        "UPDATE history SET title_enc = ?1, visited_at = ?2, site_hash = ?3
                         WHERE seq = ?4",
                        params![title_enc, now_ms as i64, site_hash, seq],
                    )
                    .map_err(|_| storage("history-write"))?;
                return Ok(Some(HistoryEntry {
                    id,
                    url,
                    title,
                    visited_at: now_ms,
                }));
            }
        }
        let cipher = self.ensure_cipher(true)?;
        let url_enc = cipher.seal_text(CTX_URL, &url)?;
        let title_enc = cipher.seal_text(CTX_TITLE, &title)?;
        let id = uuid::Uuid::new_v4().to_string();
        self.conn
            .execute(
                "INSERT INTO history (id, url_enc, title_enc, site_hash, visited_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, url_enc, title_enc, site_hash, now_ms as i64],
            )
            .map_err(|_| storage("history-write"))?;
        Ok(Some(HistoryEntry {
            id,
            url,
            title,
            visited_at: now_ms,
        }))
    }

    /// Decrypt and filter history rows. Filtering happens in memory because
    /// titles and URLs are encrypted at rest; only the site hash stays clear.
    pub fn read_history(
        &mut self,
        cursor: Option<&str>,
        limit: Option<u32>,
        query: Option<&str>,
        site: Option<&str>,
        now_ms: u64,
    ) -> Result<HistoryPage, BrowserError> {
        self.prune(now_ms)?;
        let cutoff = now_ms.saturating_sub(HISTORY_RETENTION_MS) as i64;
        let limit = limit
            .map(|value| value.clamp(1, MAX_HISTORY_LIMIT) as usize)
            .unwrap_or(50);
        let query_lower = query
            .map(|value| value.trim().to_lowercase())
            .filter(|value| !value.is_empty());
        let site_hash = site.and_then(normalize_site_filter);
        let cursor_position = cursor.and_then(parse_cursor);
        let mut statement = self
            .conn
            .prepare(
                "SELECT seq, id, url_enc, title_enc, site_hash, visited_at
                 FROM history WHERE visited_at >= ?1
                 ORDER BY visited_at DESC, seq DESC",
            )
            .map_err(|_| storage("history-read"))?;
        let rows = statement
            .query_map(params![cutoff], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                ))
            })
            .map_err(|_| storage("history-read"))?;
        let mut raw_rows = Vec::new();
        for row in rows {
            raw_rows.push(row.map_err(|_| storage("history-read"))?);
        }
        drop(statement);
        let cipher = match self.ensure_cipher(false) {
            Ok(cipher) => cipher.clone(),
            Err(error) => {
                if error.detail_id.as_deref() == Some("key-unavailable") {
                    return Err(error);
                }
                return Err(error);
            }
        };
        let mut matched: Vec<(i64, u64, HistoryEntry)> = Vec::new();
        for (seq, id, url_enc, title_enc, hash, visited_at) in raw_rows {
            if let Some((cursor_at, cursor_seq)) = cursor_position {
                let visited = visited_at.max(0) as u64;
                if visited > cursor_at || (visited == cursor_at && seq >= cursor_seq) {
                    continue;
                }
            }
            if let Some(expected) = site_hash.as_ref() {
                if &hash != expected {
                    continue;
                }
            }
            let (Ok(url), Ok(title)) = (
                cipher.open_text(CTX_URL, &url_enc),
                cipher.open_text(CTX_TITLE, &title_enc),
            ) else {
                self.isolate_corrupt("history", &id, "decrypt");
                continue;
            };
            if let Some(query) = query_lower.as_ref() {
                if !url.to_lowercase().contains(query) && !title.to_lowercase().contains(query) {
                    continue;
                }
            }
            let entry = HistoryEntry {
                id,
                url,
                title,
                visited_at: visited_at.max(0) as u64,
            };
            matched.push((seq, entry.visited_at, entry));
        }
        let total = matched.len() as u64;
        let page_entries: Vec<HistoryEntry> = matched
            .iter()
            .take(limit)
            .map(|(_, _, entry)| entry.clone())
            .collect();
        let next_cursor = if matched.len() > limit {
            matched
                .get(limit - 1)
                .map(|(seq, visited_at, _)| format!("{visited_at}:{seq}"))
        } else {
            None
        };
        Ok(HistoryPage {
            entries: page_entries,
            next_cursor,
            total: Some(total),
        })
    }

    pub fn remove_history(&mut self, id: &str) -> Result<HistoryEntry, BrowserError> {
        let row: Option<(String, String, i64)> = self
            .conn
            .query_row(
                "SELECT url_enc, title_enc, visited_at FROM history WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(|_| storage("history-read"))?;
        let Some((url_enc, title_enc, visited_at)) = row else {
            return Err(
                BrowserError::new(super::model::ErrorCode::NotFound, false).detail("history")
            );
        };
        let cipher = self.ensure_cipher(false)?;
        let url = cipher.open_text(CTX_URL, &url_enc)?;
        let title = cipher.open_text(CTX_TITLE, &title_enc)?;
        self.conn
            .execute("DELETE FROM history WHERE id = ?1", params![id])
            .map_err(|_| storage("history-write"))?;
        Ok(HistoryEntry {
            id: id.to_string(),
            url,
            title,
            visited_at: visited_at.max(0) as u64,
        })
    }

    /// Clear history, suggestions and recently closed entries. Bookmarks, open
    /// tabs, the independently stored restore list, site data and downloads are
    /// untouched (design §8.2).
    pub fn clear_history(&mut self) -> Result<u64, BrowserError> {
        self.clear_history_range(0, i64::MAX as u64)
    }

    pub(super) fn clear_history_range(
        &mut self,
        since: u64,
        until: u64,
    ) -> Result<u64, BrowserError> {
        let next = self.history_generation()?.saturating_add(1);
        let (a, b) = (
            since.min(i64::MAX as u64) as i64,
            until.min(i64::MAX as u64) as i64,
        );
        let tx = self
            .conn
            .transaction()
            .map_err(|_| storage("history-clear"))?;
        tx.execute("INSERT INTO browser_meta(key,value) VALUES('history_generation',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[next.to_string()]).map_err(|_|storage("history-clear"))?;
        let n = tx
            .execute(
                "DELETE FROM history WHERE visited_at BETWEEN ?1 AND ?2",
                params![a, b],
            )
            .map_err(|_| storage("history-clear"))?;
        tx.execute(
            "DELETE FROM recently_closed WHERE closed_at BETWEEN ?1 AND ?2",
            params![a, b],
        )
        .map_err(|_| storage("history-clear"))?;
        tx.commit().map_err(|_| storage("history-clear"))?;
        Ok(n as u64)
    }
    /// Open tabs are not closed. Preserve rows owned by newer schemas.
    pub(super) fn clear_restore_range(
        &mut self,
        since: u64,
        until: u64,
    ) -> Result<bool, BrowserError> {
        let (a, b) = (
            since.min(i64::MAX as u64) as i64,
            until.min(i64::MAX as u64) as i64,
        );
        let tx = self
            .conn
            .transaction()
            .map_err(|_| storage("checkpoint-clear"))?;
        let schema = super::model::CHECKPOINT_SCHEMA as i64;
        for table in ["pending_restore", "checkpoints"] {
            let sql = format!(
                "SELECT EXISTS(SELECT 1 FROM {table} WHERE id=1 AND schema>?1 AND updated_at BETWEEN ?2 AND ?3)"
            );
            if tx
                .query_row(&sql, params![schema, a, b], |r| r.get::<_, bool>(0))
                .map_err(|_| storage("checkpoint-clear"))?
            {
                return Err(storage("checkpoint-newer-schema"));
            }
        }
        let pending=tx.execute("DELETE FROM pending_restore WHERE id=1 AND schema<=?1 AND updated_at BETWEEN ?2 AND ?3",params![schema,a,b]).map_err(|_|storage("checkpoint-clear"))?;
        tx.execute(
            "DELETE FROM checkpoints WHERE id=1 AND schema<=?1 AND updated_at BETWEEN ?2 AND ?3",
            params![schema, a, b],
        )
        .map_err(|_| storage("checkpoint-clear"))?;
        tx.commit().map_err(|_| storage("checkpoint-clear"))?;
        Ok(pending > 0)
    }

    // ── Recently closed ────────────────────────────────────────────────────

    pub fn record_closed(
        &mut self,
        url: &str,
        title: &str,
        pinned: bool,
        zoom: f64,
        now_ms: u64,
    ) -> Result<bool, BrowserError> {
        let Ok(parsed) = validate_web_url(url) else {
            return Ok(false);
        };
        let url = parsed.to_string();
        let title = sanitize_title(title);
        let title = if title.is_empty() {
            title_fallback(Some(&url))
        } else {
            title
        };
        let cipher = self.ensure_cipher(true)?;
        let url_enc = cipher.seal_text(CTX_CLOSED_URL, &url)?;
        let title_enc = cipher.seal_text(CTX_CLOSED_TITLE, &title)?;
        self.conn
            .execute(
                "INSERT INTO recently_closed (url_enc, title_enc, closed_at, pinned, zoom)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![url_enc, title_enc, now_ms as i64, pinned as i64, zoom],
            )
            .map_err(|_| storage("closed-write"))?;
        let _ = self.conn.execute(
            "DELETE FROM recently_closed WHERE seq NOT IN (
                SELECT seq FROM recently_closed ORDER BY closed_at DESC, seq DESC LIMIT ?1
             )",
            params![MAX_RECENT_CLOSED as i64],
        );
        Ok(true)
    }

    /// Pop the most recent safe GET entry for "reopen closed tab".
    pub fn pop_recent_closed(&mut self) -> Result<Option<ClosedEntry>, BrowserError> {
        loop {
            let row: Option<(i64, String, String, i64, f64)> = self
                .conn
                .query_row(
                    "SELECT seq, url_enc, title_enc, pinned, zoom FROM recently_closed
                     ORDER BY closed_at DESC, seq DESC LIMIT 1",
                    [],
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                        ))
                    },
                )
                .optional()
                .map_err(|_| storage("closed-read"))?;
            let Some((seq, url_enc, title_enc, pinned, zoom)) = row else {
                return Ok(None);
            };
            let _ = self
                .conn
                .execute("DELETE FROM recently_closed WHERE seq = ?1", params![seq]);
            let Ok(cipher) = self.ensure_cipher(false) else {
                continue;
            };
            match (
                cipher.open_text(CTX_CLOSED_URL, &url_enc),
                cipher.open_text(CTX_CLOSED_TITLE, &title_enc),
            ) {
                (Ok(url), Ok(title)) if validate_web_url(&url).is_ok() => {
                    return Ok(Some(ClosedEntry {
                        url,
                        title,
                        pinned: pinned != 0,
                        zoom: if zoom.is_finite() { zoom } else { 1.0 },
                    }));
                }
                _ => {
                    self.isolate_corrupt("recently_closed", &url_enc, "decrypt");
                    continue;
                }
            }
        }
    }

    pub fn clear_recently_closed(&mut self) -> Result<u64, BrowserError> {
        self.conn
            .execute("DELETE FROM recently_closed", [])
            .map_err(|_| storage("closed-clear"))
            .map(|count| count as u64)
    }

    /// Update the title of an existing history entry. Page titles often arrive
    /// after the page reaches `ready`; the entry recorded at ready keeps its
    /// timestamp and gets the real title once the engine reports it.
    pub fn update_title(&mut self, id: &str, title: &str) -> Result<bool, BrowserError> {
        let cleaned = sanitize_title(title);
        if cleaned.is_empty() {
            return Ok(false);
        }
        let cipher = self.ensure_cipher(true)?;
        let title_enc = cipher.seal_text(CTX_TITLE, &cleaned)?;
        let changed = self
            .conn
            .execute(
                "UPDATE history SET title_enc = ?1 WHERE id = ?2",
                params![title_enc, id],
            )
            .map_err(|_| storage("history-write"))?;
        Ok(changed > 0)
    }

    /// Raw ciphertexts for tests asserting that URLs never hit disk in clear.
    #[cfg(test)]
    pub(crate) fn raw_encrypted_urls(&self) -> Vec<String> {
        let mut statement = self
            .conn
            .prepare("SELECT url_enc FROM history UNION ALL SELECT url_enc FROM recently_closed")
            .unwrap();
        statement
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(|row| row.unwrap())
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn now() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0)
    }
}

fn parse_cursor(raw: &str) -> Option<(u64, i64)> {
    let (visited, seq) = raw.trim().split_once(':')?;
    Some((visited.parse::<u64>().ok()?, seq.parse::<i64>().ok()?))
}

fn init_schema(conn: &Connection) -> Result<(), BrowserError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS browser_meta (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS history (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            id TEXT NOT NULL UNIQUE,
            url_enc TEXT NOT NULL,
            title_enc TEXT NOT NULL,
            site_hash TEXT NOT NULL,
            visited_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_history_visited ON history(visited_at DESC, seq DESC);
        CREATE INDEX IF NOT EXISTS idx_history_site ON history(site_hash, visited_at DESC);
        CREATE TABLE IF NOT EXISTS recently_closed (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            url_enc TEXT NOT NULL,
            title_enc TEXT NOT NULL,
            closed_at INTEGER NOT NULL,
            pinned INTEGER NOT NULL DEFAULT 0,
            zoom REAL NOT NULL DEFAULT 1.0
        );
        CREATE INDEX IF NOT EXISTS idx_closed_at ON recently_closed(closed_at DESC, seq DESC);
        CREATE TABLE IF NOT EXISTS checkpoints (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            schema INTEGER NOT NULL,
            generation INTEGER NOT NULL,
            clean_exit INTEGER NOT NULL,
            payload_enc TEXT NOT NULL,
            extras_enc TEXT NOT NULL,
            degraded TEXT,
            updated_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS pending_restore (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            schema INTEGER NOT NULL,
            generation INTEGER NOT NULL,
            payload_enc TEXT NOT NULL,
            updated_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS corrupted_records (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            source TEXT NOT NULL,
            raw TEXT NOT NULL,
            reason TEXT NOT NULL,
            isolated_at INTEGER NOT NULL
        );",
    )
    .map_err(|_| storage("history-schema"))?;
    Ok(())
}

#[cfg(test)]
mod tests;
