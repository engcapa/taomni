//! Fixed, non-row metadata from a fresh independent static SQLite image.
//! Read only the descriptor obtained beneath the registered worktree. Never
//! reopen the verified pathname in SQLite or write a plaintext snapshot.
use super::contract::{ErrorCode, OrchestrationError};
#[cfg(unix)]
use super::sqlite_readonly::file_identity;
#[cfg(unix)]
use crate::viewer::paths::ScopedRoot;
use rusqlite::config::DbConfig;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::limits::Limit;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;
use zeroize::Zeroizing;

const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;
const MAX_COLUMNS: usize = 64;

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.sqliteQueryFailed",
    )
}
fn cancelled() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::RuntimeUnavailable,
        true,
        "orch.error.dbReadCancelled",
    )
}
fn check(cancel: &AtomicBool, deadline: Instant) -> Result<(), OrchestrationError> {
    if cancel.load(Ordering::Acquire) || Instant::now() >= deadline {
        return Err(cancelled());
    }
    Ok(())
}

pub(super) fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn affinity(declared: &str) -> &'static str {
    let upper = declared.to_ascii_uppercase();
    if upper.contains("INT") {
        "INTEGER"
    } else if ["CHAR", "CLOB", "TEXT"].iter().any(|s| upper.contains(s)) {
        "TEXT"
    } else if upper.is_empty() || upper.contains("BLOB") {
        "BLOB"
    } else if ["REAL", "FLOA", "DOUB"].iter().any(|s| upper.contains(s)) {
        "REAL"
    } else {
        "NUMERIC"
    }
}

pub(super) struct Projection {
    pub file_id: String,
    pub image_sha256: String,
    pub value: Value,
}

#[cfg(unix)]
fn stat_stamp(meta: &std::fs::Metadata) -> (u64, u64, u64, u64, i64, i64, i64, i64) {
    use std::os::unix::fs::MetadataExt;
    (
        meta.dev(),
        meta.ino(),
        meta.len(),
        meta.nlink(),
        meta.mtime(),
        meta.mtime_nsec(),
        meta.ctime(),
        meta.ctime_nsec(),
    )
}

#[cfg(unix)]
fn verify_source(
    root: &ScopedRoot,
    parent: &ScopedRoot,
    leaf: &str,
    source: &std::fs::File,
    file_id: &str,
    before: &std::fs::Metadata,
) -> Result<(), OrchestrationError> {
    let verify = || -> Result<(), OrchestrationError> {
        if !root.is_current_exact_unix().map_err(|_| denied())?
            || !parent.is_current_exact_unix().map_err(|_| denied())?
        {
            return Err(denied());
        }
        let named = parent.open(leaf).map_err(|_| denied())?;
        if file_identity(source)? != file_id
            || file_identity(&named)? != file_id
            || stat_stamp(&source.metadata().map_err(|_| denied())?) != stat_stamp(before)
            || stat_stamp(&named.metadata().map_err(|_| denied())?) != stat_stamp(before)
        {
            return Err(denied());
        }
        Ok(())
    };
    verify()?;
    // Resolve all sidecar names against the actual source's pinned parent,
    // not an absolute pathname that might now denote a different directory.
    for suffix in ["-wal", "-shm", "-journal"] {
        if !parent
            .absent_leaf_exact_unix(&format!("{leaf}{suffix}"))
            .map_err(|_| denied())?
        {
            return Err(denied());
        }
    }
    verify()
}

#[cfg(unix)]
pub(super) fn project(
    registered_root: &Path,
    relative: &str,
    table: &str,
    cancel: Arc<AtomicBool>,
    deadline: Instant,
) -> Result<Projection, OrchestrationError> {
    check(&cancel, deadline)?;
    if !identifier(table) || table.to_ascii_lowercase().starts_with("sqlite_") {
        return Err(denied());
    }
    let root = ScopedRoot::new_exact_unix(registered_root).map_err(|_| denied())?;
    if !root.is_current_exact_unix().map_err(|_| denied())? {
        return Err(denied());
    }
    let (parent, leaf) = root.pin_parent_exact_unix(relative).map_err(|_| denied())?;
    let mut source = parent.open(&leaf).map_err(|_| denied())?;
    let file_id = file_identity(&source)?;
    let before = source.metadata().map_err(|_| denied())?;
    verify_source(&root, &parent, &leaf, &source, &file_id, &before)?;
    let size = usize::try_from(before.len()).map_err(|_| denied())?;
    if !(100..=MAX_IMAGE_BYTES).contains(&size) {
        return Err(denied());
    }
    let mut bytes = Zeroizing::new(vec![0u8; size]);
    for chunk in bytes.chunks_mut(64 * 1024) {
        check(&cancel, deadline)?;
        source.read_exact(chunk).map_err(|_| denied())?;
    }
    let mut extra = [0u8; 1];
    if source.read(&mut extra).map_err(|_| denied())? != 0
        || !bytes.starts_with(b"SQLite format 3\0")
        // WAL-mode files require a different, explicitly qualified snapshot.
        || bytes[18] != 1
        || bytes[19] != 1
    {
        return Err(denied());
    }
    verify_source(&root, &parent, &leaf, &source, &file_id, &before)?;
    check(&cancel, deadline)?;
    let image_sha256 = hex::encode(Sha256::digest(bytes.as_slice()));
    let mut conn = rusqlite::Connection::open_in_memory().map_err(|_| denied())?;
    conn.deserialize_read_exact("main", bytes.as_slice(), size, true)
        .map_err(|_| denied())?;
    drop(bytes);
    conn.execute_batch("PRAGMA query_only=ON; PRAGMA temp_store=MEMORY;")
        .map_err(|_| denied())?;
    if conn
        .query_row("PRAGMA query_only", [], |r| r.get::<_, i64>(0))
        .map_err(|_| denied())?
        != 1
    {
        return Err(denied());
    }
    for (setting, enabled) in [
        (DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true),
        (DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_FTS3_TOKENIZER, false),
    ] {
        if conn.set_db_config(setting, enabled).map_err(|_| denied())? != enabled {
            return Err(denied());
        }
    }
    for (limit, value) in [
        (Limit::SQLITE_LIMIT_ATTACHED, 0),
        (Limit::SQLITE_LIMIT_LENGTH, 1024 * 1024),
        (Limit::SQLITE_LIMIT_SQL_LENGTH, 1024),
        (Limit::SQLITE_LIMIT_COLUMN, 128),
    ] {
        conn.set_limit(limit, value).map_err(|_| denied())?;
    }
    let exact = table.to_owned();
    conn.authorizer(Some(move |ctx: AuthContext<'_>| {
        let allowed = match ctx.action {
            AuthAction::Pragma {
                pragma_name,
                pragma_value,
            } => {
                matches!(pragma_name, "table_list" | "table_info")
                    && pragma_value == Some(exact.as_str())
                    && ctx.database_name == Some("main")
            }
            AuthAction::Read { table_name, .. } => {
                matches!(table_name, "sqlite_master" | "sqlite_schema")
                    && ctx.database_name == Some("main")
            }
            AuthAction::Select => true,
            _ => false,
        };
        if allowed {
            Authorization::Allow
        } else {
            Authorization::Deny
        }
    }))
    .map_err(|_| denied())?;
    let token = cancel.clone();
    conn.progress_handler(64, Some(move || check(&token, deadline).is_err()))
        .map_err(|_| denied())?;
    let queried = (|| -> Result<Value, OrchestrationError> {
        // Use only ascii identifiers validated above. Explicit main schema
        // and table_list distinguish real tables from views/virtual/shadows.
        let mut stmt = conn
            .prepare(&format!("PRAGMA main.table_list('{table}')"))
            .map_err(|_| denied())?;
        if !stmt.readonly() {
            return Err(denied());
        }
        let mut rows = stmt.query([]).map_err(|_| denied())?;
        let first = rows.next().map_err(|_| denied())?.ok_or_else(denied)?;
        let schema: String = first.get(0).map_err(|_| denied())?;
        let actual: String = first.get(1).map_err(|_| denied())?;
        let kind: String = first.get(2).map_err(|_| denied())?;
        let count =
            usize::try_from(first.get::<_, i64>(3).map_err(|_| denied())?).map_err(|_| denied())?;
        if schema != "main"
            || actual != table
            || kind != "table"
            || count == 0
            || count > MAX_COLUMNS
            || rows.next().map_err(|_| denied())?.is_some()
        {
            return Err(denied());
        }
        drop(rows);
        drop(stmt);
        let mut stmt = conn
            .prepare(&format!("PRAGMA main.table_info('{table}')"))
            .map_err(|_| denied())?;
        if !stmt.readonly() {
            return Err(denied());
        }
        let mut rows = stmt.query([]).map_err(|_| denied())?;
        let mut columns = Vec::new();
        while let Some(row) = rows.next().map_err(|_| denied())? {
            check(&cancel, deadline)?;
            let name: String = row.get(1).map_err(|_| denied())?;
            let declared: String = row.get(2).map_err(|_| denied())?;
            let required: i64 = row.get(3).map_err(|_| denied())?;
            let pk: i64 = row.get(5).map_err(|_| denied())?;
            if !identifier(&name)
                || columns.len() >= count
                || !matches!(required, 0 | 1)
                || pk < 0
                || pk as usize > count
            {
                return Err(denied());
            }
            // No row values, default expressions, arbitrary declared types,
            // view SQL, DDL, or unselected objects leave the handle.
            columns.push(json!({"name":name,"affinity":affinity(&declared),"notNull":required==1,"primaryKeyOrder":pk}));
        }
        if columns.len() != count {
            return Err(denied());
        }
        Ok(json!({"engine":"sqlite","tableName":table,"columns":columns,"columnCount":count}))
    })();
    check(&cancel, deadline)?;
    let value = queried?;
    verify_source(&root, &parent, &leaf, &source, &file_id, &before)?;
    check(&cancel, deadline)?;
    Ok(Projection {
        file_id,
        image_sha256,
        value,
    })
}

#[cfg(not(unix))]
pub(super) fn project(
    _: &Path,
    _: &str,
    _: &str,
    _: Arc<AtomicBool>,
    _: Instant,
) -> Result<Projection, OrchestrationError> {
    Err(OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.sqliteObjectUnsupported",
    ))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{FileExt, MetadataExt, symlink},
        time::Duration,
    };

    #[test]
    fn sqlite_source_fences_replaced_root_parent_and_sidecars() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root_path = base.join("worktree");
        let parent_path = root_path.join("db");
        fs::create_dir_all(&parent_path).unwrap();
        fs::write(parent_path.join("data.db"), b"fixture").unwrap();
        let root = ScopedRoot::new_exact_unix(&root_path).unwrap();
        let (parent, leaf) = root.pin_parent_exact_unix("db/data.db").unwrap();
        let source = parent.open(&leaf).unwrap();
        let id = file_identity(&source).unwrap();
        let before = source.metadata().unwrap();
        let check = || verify_source(&root, &parent, &leaf, &source, &id, &before);
        assert!(check().is_ok());

        // A dangling symlink is not absence; it must be rejected without following it.
        symlink("missing", parent_path.join("data.db-wal")).unwrap();
        assert!(check().is_err());
        fs::remove_file(parent_path.join("data.db-wal")).unwrap();

        fs::rename(&parent_path, root_path.join("old-db")).unwrap();
        fs::create_dir(&parent_path).unwrap();
        fs::write(parent_path.join("data.db"), b"fixture").unwrap();
        assert!(root.is_current_exact_unix().unwrap());
        assert!(
            check().is_err(),
            "replacing a nested source parent invalidates its pinned file"
        );

        // Re-open a valid source under the current root, then replace the root itself.
        let (current_parent, leaf) = root.pin_parent_exact_unix("db/data.db").unwrap();
        let current = current_parent.open(&leaf).unwrap();
        let current_id = file_identity(&current).unwrap();
        let current_stat = current.metadata().unwrap();
        assert!(
            verify_source(
                &root,
                &current_parent,
                &leaf,
                &current,
                &current_id,
                &current_stat
            )
            .is_ok()
        );
        fs::rename(&root_path, base.join("old-worktree")).unwrap();
        fs::create_dir_all(&parent_path).unwrap();
        fs::write(parent_path.join("data.db"), b"fixture").unwrap();
        assert!(
            verify_source(
                &root,
                &current_parent,
                &leaf,
                &current,
                &current_id,
                &current_stat
            )
            .is_err()
        );
    }

    #[test]
    fn sqlite_source_rejects_in_place_data_change_even_with_restored_mtime_and_length() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let path = base.join("data.db");
        fs::write(&path, b"fixture").unwrap();
        let root = ScopedRoot::new_exact_unix(&base).unwrap();
        let (parent, leaf) = root.pin_parent_exact_unix("data.db").unwrap();
        let source = parent.open(&leaf).unwrap();
        let id = file_identity(&source).unwrap();
        let before = source.metadata().unwrap();
        assert!(verify_source(&root, &parent, &leaf, &source, &id, &before).is_ok());
        std::thread::sleep(Duration::from_millis(25));
        let writer = fs::OpenOptions::new().write(true).open(&path).unwrap();
        assert_eq!(writer.write_at(b"F", 0).unwrap(), 1);
        writer
            .set_times(fs::FileTimes::new().set_modified(before.modified().unwrap()))
            .unwrap();
        let after = source.metadata().unwrap();
        assert_eq!(file_identity(&source).unwrap(), id);
        assert_eq!(after.len(), before.len());
        assert_eq!(
            (after.mtime(), after.mtime_nsec()),
            (before.mtime(), before.mtime_nsec())
        );
        assert_ne!(
            (after.ctime(), after.ctime_nsec()),
            (before.ctime(), before.ctime_nsec())
        );
        assert!(verify_source(&root, &parent, &leaf, &source, &id, &before).is_err());
    }
}
