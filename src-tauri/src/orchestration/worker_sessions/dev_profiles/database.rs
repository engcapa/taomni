//! One dedicated, pinned SQLite reader per review. Creation inserts only a
//! canonical, credential-free local URL. No endpoint, option map, path,
//! group, session id, credential or executable is accepted from the caller.
use super::{Connection, Entry, Grant, Owner, Result, denied, digest};
use crate::orchestration::{
    store::snapshot::Directory, worker_sessions::owner_db::at_original_path,
};
use rusqlite::{OpenFlags, config::DbConfig, limits::Limit, params};
use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(super) struct Database {
    pub scope: String,
    pub conn: Connection,
    directory: Directory,
    path: PathBuf,
    version: i64,
}

fn profile(directory: &Directory, root: &Path, generation: &str) -> Result<String> {
    let main = root.join("taomni.db");
    if !directory.member(&main).map_err(|_| denied())? {
        return Err(denied());
    }
    for name in ["taomni.db-wal", "taomni.db-shm", "taomni.db-journal"] {
        directory.member(&root.join(name)).map_err(|_| denied())?;
    }
    let object = |path: &Path| {
        path.symlink_metadata()
            .map(|metadata| (metadata.dev(), metadata.ino(), metadata.uid()))
            .map_err(|_| denied())
    };
    digest(&(
        "taomni.saved.browser.v1",
        generation,
        root,
        object(root)?,
        object(&main)?,
    ))
}

fn version(conn: &Connection) -> Result<i64> {
    conn.query_row("PRAGMA main.data_version", [], |r| r.get(0))
        .map_err(|_| denied())
}

// Match the actual Core schema. Unexpected indexes, views or triggers
// must not receive even a locally authorized INSERT.
fn catalog(conn: &Connection) -> Result<Vec<(String, String, Option<String>)>> {
    let mut query = conn
        .prepare(
            "SELECT type,name,sql FROM main.sqlite_schema WHERE tbl_name='sessions' COLLATE NOCASE
         ORDER BY type,name LIMIT 9",
        )
        .map_err(|_| denied())?;
    let rows = query
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .map_err(|_| denied())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| denied())?;
    if rows.is_empty() || rows.len() > 8 {
        return Err(denied());
    }
    Ok(rows)
}

impl Database {
    pub(super) fn open(ctx: &Owner<'_>) -> Result<Self> {
        Self::connect(ctx, false)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn read_only(ctx: &Owner<'_>) -> Result<Self> {
        Self::connect(ctx, true)
    }

    fn connect(ctx: &Owner<'_>, read_only: bool) -> Result<Self> {
        let root = ctx.service.data_dir().ok_or_else(denied)?;
        if !root.is_absolute() || root.canonicalize().map_err(|_| denied())? != root {
            return Err(denied());
        }
        let directory = Directory::open(root).map_err(|_| denied())?;
        let scope = profile(&directory, root, ctx.service.generation())?;
        let path = root.join("taomni.db");
        at_original_path(ctx.main, &path)?;
        let flags = if read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE
        };
        let conn = Connection::open_with_flags(&path, flags | OpenFlags::SQLITE_OPEN_NOFOLLOW)
            .map_err(|_| denied())?;
        conn.busy_timeout(Duration::ZERO).map_err(|_| denied())?;
        for (key, enabled) in [
            (DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true),
            (DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
            (DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false),
        ] {
            if conn.set_db_config(key, enabled).map_err(|_| denied())? != enabled {
                return Err(denied());
            }
        }
        conn.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)
            .map_err(|_| denied())?;
        conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, 256 * 1024)
            .map_err(|_| denied())?;
        conn.execute_batch(
            "PRAGMA foreign_keys=ON;PRAGMA temp_store=MEMORY;PRAGMA synchronous=FULL;",
        )
        .map_err(|_| denied())?;
        if read_only {
            conn.execute_batch("PRAGMA query_only=ON;")
                .map_err(|_| denied())?;
            if !conn.is_readonly("main").map_err(|_| denied())? {
                return Err(denied());
            }
        }
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .map_err(|_| denied())?;
        if !matches!(mode.as_str(), "delete" | "wal" | "truncate" | "persist") {
            return Err(denied());
        }
        let db = Self {
            directory,
            scope,
            path,
            version: version(&conn)?,
            conn,
        };
        db.restart_budget()?;
        db.schema()?;
        db.current(ctx)?;
        Ok(db)
    }

    pub(super) fn current(&self, ctx: &Owner<'_>) -> Result<()> {
        let root = ctx.service.data_dir().ok_or_else(denied)?;
        if self.scope != profile(&self.directory, root, ctx.service.generation())?
            || version(&self.conn)? != self.version
        {
            return Err(denied());
        }
        at_original_path(ctx.main, &self.path)?;
        at_original_path(&self.conn, &self.path)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn observed(&self, generation: &str) -> Result<()> {
        let root = self.path.parent().ok_or_else(denied)?;
        if self.scope != profile(&self.directory, root, generation)?
            || !self.conn.is_readonly("main").map_err(|_| denied())?
            || !self.conn.is_autocommit()
            || version(&self.conn)? != self.version
        {
            return Err(denied());
        }
        at_original_path(&self.conn, &self.path)
    }

    // Called only for a validated original grant. Absence can be shown
    // to its owner. No caller-supplied session ID reaches this query.
    #[cfg(target_os = "linux")]
    pub(super) fn never_opened(&self, grant: &Grant) -> Result<Option<bool>> {
        use rusqlite::OptionalExtension;
        self.conn
            .query_row(
                "SELECT last_connected_at IS NULL FROM main.sessions WHERE id=?1",
                [&grant.session],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| denied())
    }

    pub(super) fn restart_budget(&self) -> Result<()> {
        let start = Instant::now();
        let mut steps = 0;
        self.conn
            .progress_handler(
                1000,
                Some(move || {
                    steps += 1;
                    steps > 2000 || start.elapsed() >= Duration::from_secs(2)
                }),
            )
            .map_err(|_| denied())
    }

    pub(super) fn schema(&self) -> Result<()> {
        let original = Connection::open_in_memory().map_err(|_| denied())?;
        crate::session::db::init_session_tables(&original).map_err(|_| denied())?;
        if catalog(&self.conn)? != catalog(&original)? {
            return Err(denied());
        }
        Ok(())
    }

    // Selecting several names must not silently identify two different
    // library rows by the same display label. Never materialize the other row.
    #[cfg(target_os = "linux")]
    pub(super) fn unique_display(&self, entry: &Entry) -> Result<bool> {
        self.conn.query_row("SELECT count(*)=1 FROM (SELECT 1 FROM main.sessions WHERE name=?1 COLLATE NOCASE LIMIT 2)",
            [entry.name()],|r|r.get(0)).map_err(|_|denied())
    }

    pub(super) fn available(&self, entry: &Entry) -> Result<()> {
        let exists: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM main.sessions WHERE name=?1 COLLATE NOCASE)",
                [entry.name()],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        if exists {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn insert(&self, grant: &Grant, entry: &Entry) -> Result<()> {
        if self.conn.is_autocommit() {
            return Err(denied());
        }
        // Deliberately avoid the editor's INSERT OR REPLACE. A collision
        // is a refusal, even for an ID generated by the current process.
        let n = self
            .conn
            .execute(
                "INSERT INTO main.sessions
             (id,name,session_type,group_path,host,port,username,auth_method,options_json,
                created_at,updated_at,last_connected_at,sort_order)
             VALUES(?1,?2,'Browser',NULL,?3,0,NULL,'\"None\"','{}',?4,?4,NULL,0)",
                params![
                    grant.session,
                    entry.name(),
                    entry.address(),
                    grant.at / 1000
                ],
            )
            .map_err(|_| denied())?;
        if n != 1 {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn exact(&self, grant: &Grant, vault: u64) -> Result<Entry> {
        // Never materialize authentication data, options, group names or
        // unchecked URLs, including when an ordinary editor reuses the ID.
        let (name, host): (String, String) = self
            .conn
            .query_row(
                "SELECT name,host FROM main.sessions WHERE id=?1 AND session_type='Browser'
                AND group_path IS NULL AND username IS NULL AND auth_method='\"None\"'
                AND options_json='{}' AND port=0 AND created_at=?2 AND updated_at=created_at
                AND sort_order=0 AND length(CAST(name AS BLOB))<=104
                AND length(CAST(host AS BLOB)) BETWEEN 22 AND 23
                AND host GLOB 'http://127.0.0.1:[0-9]*/'",
                params![grant.session, grant.at / 1000],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| denied())?;
        let port = host
            .strip_prefix("http://127.0.0.1:")
            .and_then(|p| p.strip_suffix('/'))
            .and_then(|s| s.parse::<u16>().ok())
            .ok_or_else(denied)?;
        let entry = Entry::new(
            name.strip_prefix("Dev · ").ok_or_else(denied)?.into(),
            port,
            vault,
        )?;
        if entry.address() != host || !grant.matches(&entry)? {
            return Err(denied());
        }
        Ok(entry)
    }
}
