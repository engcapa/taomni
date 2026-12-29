//! Resolve a literal owner query against the independent Core Notes store.
//! The public tag alone grants no access. Never project IDs or source metadata.
use super::{Result, Scope, denied};
use crate::orchestration::{
    executor::EphemeralSecretFilter,
    search_projection::{restricted, sensitive_name},
    store::snapshot::Directory,
};
use rusqlite::{Connection, limits::Limit, params};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use uuid::Uuid;
use zeroize::Zeroizing;

const MAX_BODY: usize = 16 * 1024;
const MAX_TITLE: usize = 256;
const MAX_MATCHES: usize = 8;

pub(super) struct Profile {
    dir: Directory,
    pub path: PathBuf,
}

impl Profile {
    pub fn open(root: &std::path::Path) -> Result<Self> {
        if !root.is_absolute() || root.canonicalize().map_err(|_| denied())? != root {
            return Err(denied());
        }
        let profile = Self {
            dir: Directory::open(root).map_err(|_| denied())?,
            path: root.join("notes.db"),
        };
        profile.check()?;
        Ok(profile)
    }

    pub fn check(&self) -> Result<()> {
        if !self.dir.member(&self.path).map_err(|_| denied())? {
            return Err(denied());
        }
        for name in ["notes.db-journal", "notes.db-wal", "notes.db-shm"] {
            self.dir
                .member(&self.path.with_file_name(name))
                .map_err(|_| denied())?;
        }
        Ok(())
    }
}

fn safe(value: &str, filter: &EphemeralSecretFilter) -> bool {
    !restricted(value, filter)
        && !value.contains([
            '<', '>', '\r', '\u{200b}', '\u{200c}', '\u{200d}', '\u{feff}',
        ])
        && !value.to_ascii_lowercase().contains("://")
}

fn title(value: &str, filter: &EphemeralSecretFilter) -> bool {
    !value.is_empty()
        && value.len() <= MAX_TITLE
        && value.trim() == value
        && !value.chars().any(char::is_control)
        && !sensitive_name(value)
        && safe(value, filter)
}

// Owner creation can never broaden what may be disclosed by R254.
// Further restrict drafts to plain text. Reject controls, formatting,
// link syntax and hidden bidirectional markers before any durable write.
#[cfg(target_os = "linux")]
pub(super) fn writable(name: &str, text: &str, epoch: u64) -> bool {
    let filter = EphemeralSecretFilter::new(epoch, vec![]);
    let plain = |line: &str| {
        !line.contains(['`','[',']','*','~','|','!','@'])
        && !line.to_ascii_lowercase().contains("www.")
        && !line.lines().any(|s| s.trim_start().starts_with(['#','>']))
        && !line.chars().any(|c| (c.is_control() && c != '\n')
            || matches!(c, '\u{061c}'|'\u{200e}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'))
    };
    title(name, &filter)
        && plain(name)
        && !text.trim().is_empty()
        && text.len() <= MAX_BODY
        && safe(text, &filter)
        && plain(text)
}

#[derive(PartialEq, Eq)]
pub(super) struct Selected {
    ids: Vec<Uuid>,
    titles: Vec<Zeroizing<String>>,
    body: Option<Zeroizing<String>>,
}

impl Selected {
    pub fn output(&self) -> Value {
        match &self.body {
            Some(text) => json!({"title":self.titles[0].as_str(),"body":text.as_str()}),
            None => json!({"titles":self.titles.iter().map(|t|t.as_str()).collect::<Vec<_>>()}),
        }
    }
    pub fn bind(&self, hash: &mut sha2::Sha256) {
        use sha2::Digest;
        for (id, value) in self.ids.iter().zip(&self.titles) {
            hash.update(id.as_bytes());
            hash.update((value.len() as u64).to_be_bytes());
            hash.update(value.as_bytes());
        }
        if let Some(text) = &self.body {
            hash.update(text.as_bytes());
        }
    }
}

pub(super) fn select(db: &Connection, scope: Scope, query: &str, epoch: u64) -> Result<Selected> {
    let filter = EphemeralSecretFilter::new(epoch, vec![]);
    if !title(query, &filter) || !scope.notes() {
        return Err(denied());
    }
    let start = Instant::now();
    let mut steps = 0;
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, 256 * 1024)
        .map_err(|_| denied())?;
    db.execute_batch("PRAGMA trusted_schema=OFF")
        .map_err(|_| denied())?;
    db.progress_handler(
        1000,
        Some(move || {
            steps += 1;
            steps > 2000 || start.elapsed() > Duration::from_secs(2)
        }),
    )
    .map_err(|_| denied())?;
    let result = matching(db, scope == Scope::NoteRead, query, &filter);
    db.progress_handler(0, None::<fn() -> bool>)
        .map_err(|_| denied())?;
    result
}

fn matching(
    db: &Connection,
    read: bool,
    query: &str,
    filter: &EphemeralSecretFilter,
) -> Result<Selected> {
    let tables: i64 = db
        .query_row(
            "SELECT count(*) FROM pragma_table_list WHERE schema='main' AND type='table'
         AND name IN ('notes','note_tags','note_tag_links')",
            [],
            |r| r.get(0),
        )
        .map_err(|_| denied())?;
    if tables != 3 {
        return Err(denied());
    }
    // Examine the whole note even for a title-only result. If a match is
    // ambiguous or unsafe, do not silently approve a smaller collection.
    let mut stmt=db.prepare(
        "SELECT n.id,n.title,n.body FROM main.notes n
         JOIN main.note_tag_links l ON n.id=l.note_id
         JOIN main.note_tags t ON t.id=l.tag_id
         WHERE t.name='agent-public' COLLATE BINARY AND n.archived_at IS NULL
           AND n.source_tab_id IS NULL AND n.source_session_id IS NULL
           AND n.source_title IS NULL AND n.source_uri IS NULL
           AND NOT EXISTS(SELECT 1 FROM main.note_tag_links x WHERE x.note_id=n.id AND x.tag_id<>t.id)
           AND CASE WHEN ?1 THEN n.title=?2 COLLATE BINARY ELSE instr(n.title,?2)>0 END
         ORDER BY n.title COLLATE BINARY,n.id LIMIT ?3"
    ).map_err(|_|denied())?;
    let limit = if read { 1 } else { MAX_MATCHES };
    let mut rows = stmt
        .query(params![read, query, limit as i64 + 1])
        .map_err(|_| denied())?;
    let mut out = Selected {
        ids: vec![],
        titles: vec![],
        body: None,
    };
    while let Some(r) = rows.next().map_err(|_| denied())? {
        if out.ids.len() == limit {
            return Err(denied());
        }
        let id: String = r.get(0).map_err(|_| denied())?;
        let key = Uuid::parse_str(&id).map_err(|_| denied())?;
        let name = Zeroizing::new(r.get::<_, String>(1).map_err(|_| denied())?);
        let text = Zeroizing::new(r.get::<_, String>(2).map_err(|_| denied())?);
        if key.is_nil()
            || key.to_string() != id
            || out.ids.contains(&key)
            || !title(&name, filter)
            || text.len() > MAX_BODY
            || !safe(&text, filter)
            || out.titles.contains(&name)
            || (read && (name.as_str() != query || text.trim().is_empty()))
            || (!read && !name.contains(query))
        {
            return Err(denied());
        }
        out.ids.push(key);
        out.titles.push(name);
        if read {
            out.body = Some(text)
        }
    }
    if out.ids.is_empty() {
        return Err(denied());
    }
    Ok(out)
}
