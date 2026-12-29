//! Pin the same private Notes database and its dedicated review connection
//! until the owner decides. The editor handle must still address this file.
use super::*;
use crate::notes::db;
use rusqlite::{OpenFlags, config::DbConfig, ffi, limits::Limit};
use std::{os::unix::fs::MetadataExt, path::Path};

pub(super) struct Database {
    profile: source::Profile,
    pub scope: String,
    pub conn: Connection,
    version: i64,
}

fn profile_scope(profile: &source::Profile, generation: &str) -> Result<String> {
    profile.check()?;
    let dir = profile.path.parent().ok_or_else(denied)?;
    let identity = |p: &Path| {
        p.symlink_metadata()
            .map(|s| (s.dev(), s.ino(), s.uid()))
            .map_err(|_| denied())
    };
    digest(&(
        "notes.owner.local.v1",
        "desktop:main",
        generation,
        dir,
        identity(dir)?,
        identity(&profile.path)?,
    ))
}

fn at_original_path(conn: &Connection, path: &Path) -> Result<()> {
    if conn.path().map(Path::new) != Some(path) {
        return Err(denied());
    }
    let mut moved: std::ffi::c_int = -1;
    // SAFETY: conn stays live, exclusively borrowed by this command's owner.
    // SQLite's Linux VFS writes a single int and retains neither pointer.
    // Do not open and close an extra raw descriptor for this check, which
    // could disturb POSIX locks held by a different SQLite connection.
    let rc = unsafe {
        ffi::sqlite3_file_control(
            conn.handle(),
            c"main".as_ptr(),
            ffi::SQLITE_FCNTL_HAS_MOVED,
            (&mut moved as *mut std::ffi::c_int).cast(),
        )
    };
    if rc != ffi::SQLITE_OK || moved != 0 {
        return Err(denied());
    }
    Ok(())
}

fn version(conn: &Connection) -> Result<i64> {
    conn.query_row("PRAGMA main.data_version", [], |r| r.get(0))
        .map_err(|_| denied())
}

fn catalog(conn: &Connection) -> Result<Vec<(String, String, String)>> {
    let mut query = conn
        .prepare(
            "SELECT type,name,sql FROM main.sqlite_schema
         WHERE name NOT GLOB 'sqlite_*' ORDER BY type,name LIMIT 65",
        )
        .map_err(|_| denied())?;
    let entries = query
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())
        .map_err(|_| denied())?;
    if entries.len() > 64 {
        return Err(denied());
    }
    Ok(entries)
}

fn safe_schema(conn: &Connection) -> Result<()> {
    // No extra triggers, writable views, detached guards or alternative
    // content store. A partial upgrade is unavailable for owner writes.
    let template = Connection::open_in_memory().map_err(|_| denied())?;
    db::init_db(&template).map_err(|_| denied())?;
    if catalog(conn)? != catalog(&template)? {
        return Err(denied());
    }
    Ok(())
}

fn configure(conn: &Connection) -> Result<()> {
    conn.busy_timeout(Duration::ZERO).map_err(|_| denied())?;
    for (key, flag) in [
        (DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true),
        (DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, true),
    ] {
        if conn.set_db_config(key, flag).map_err(|_| denied())? != flag {
            return Err(denied());
        }
    }
    conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, 256 * 1024)
        .map_err(|_| denied())?;
    conn.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)
        .map_err(|_| denied())?;
    conn.execute_batch("PRAGMA foreign_keys=ON;PRAGMA temp_store=MEMORY;PRAGMA synchronous=FULL;")
        .map_err(|_| denied())?;
    let journal: String = conn
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .map_err(|_| denied())?;
    if !matches!(journal.as_str(), "delete" | "wal" | "persist" | "truncate") {
        return Err(denied());
    }
    Ok(())
}

impl Database {
    pub(super) fn open(ctx: &Context<'_>) -> Result<Self> {
        let profile = source::Profile::open(ctx.owner.data_dir().ok_or_else(denied)?)?;
        let scope = profile_scope(&profile, ctx.owner.generation())?;
        at_original_path(ctx.editor, &profile.path)?;
        let conn = Connection::open_with_flags(
            &profile.path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|_| denied())?;
        configure(&conn)?;
        let version = version(&conn)?;
        let current = Self {
            profile,
            scope,
            conn,
            version,
        };
        current.begin_check(ctx)?;
        Ok(current)
    }

    pub(super) fn current(&self, ctx: &Context<'_>) -> Result<()> {
        if self.scope != profile_scope(&self.profile, ctx.owner.generation())?
            || self.version != version(&self.conn)?
        {
            return Err(denied());
        }
        at_original_path(ctx.editor, &self.profile.path)?;
        at_original_path(&self.conn, &self.profile.path)
    }

    // Start a new budget for the confirmation, not for each related row.
    pub(super) fn begin_check(&self, ctx: &Context<'_>) -> Result<()> {
        let start = Instant::now();
        let mut calls = 0;
        self.conn
            .progress_handler(
                1000,
                Some(move || {
                    calls += 1;
                    calls > 2000 || start.elapsed() >= Duration::from_secs(2)
                }),
            )
            .map_err(|_| denied())?;
        self.current(ctx)?;
        safe_schema(&self.conn)?;
        self.current(ctx)
    }

    pub(super) fn tag(&self, name: &str) -> Result<String> {
        if self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM notes WHERE title=?1 COLLATE NOCASE)",
                [name],
                |r| r.get::<_, bool>(0),
            )
            .map_err(|_| denied())?
        {
            return Err(denied());
        }
        let (tag,count):(String,i64)=self.conn.query_row(
            "SELECT id,(SELECT count(*) FROM note_tags WHERE name='agent-public' COLLATE NOCASE)
             FROM note_tags WHERE name='agent-public' COLLATE BINARY",
            [],|r|Ok((r.get(0)?,r.get(1)?))).map_err(|_|denied())?;
        if count != 1 || !uuid(&tag) {
            return Err(denied());
        }
        Ok(tag)
    }
}
