//! Local SQLite reads use a fresh, scoped, bounded handle. The database is a
//! quiescent file; no ATTACH, extension, mutable pragma, or remote connection
//! is admitted by the query authorizer.

use super::contract::{ErrorCode, OrchestrationError};
use super::db_qualification::{DbTargetIdentity, fingerprint_target};
use rusqlite::config::DbConfig;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::limits::Limit;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_QUERY_BYTES: usize = 16 * 1024;
const MAX_RESULT_BYTES: usize = 512 * 1024;
const MAX_ROWS: usize = 200;
const MAX_CELL_BYTES: usize = 16 * 1024;

fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::RuntimeUnavailable,
        false,
        "orch.error.sqliteOpenRoFailed",
    )
}
fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.sqliteQueryFailed",
    )
}

fn open_identity(path: &Path) -> Result<(File, String), OrchestrationError> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT; hold the identity handle while reading.
        options.custom_flags(0x0020_0000).share_mode(1);
    }
    let file = options.open(path).map_err(|_| unavailable())?;
    let id = file_identity(&file)?;
    Ok((file, id))
}

/// Identity from the exact already-open regular file, never a second path
/// lookup. The scoped object projection also uses this check.
pub(super) fn file_identity(file: &File) -> Result<String, OrchestrationError> {
    let meta = file.metadata().map_err(|_| unavailable())?;
    if !meta.is_file() {
        return Err(denied());
    }
    #[cfg(unix)]
    let id = {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err(denied());
        }
        format!("{}:{}", meta.dev(), meta.ino())
    };
    #[cfg(windows)]
    let id = {
        use std::os::windows::io::AsRawHandle;
        use winapi::um::fileapi::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
        let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
        if unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), info.as_mut_ptr()) }
            == 0
        {
            return Err(unavailable());
        }
        let info = unsafe { info.assume_init() };
        if info.dwFileAttributes & 0x400 != 0 || info.nNumberOfLinks != 1 {
            return Err(denied());
        }
        format!(
            "{}:{}:{}",
            info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
        )
    };
    #[cfg(not(any(unix, windows)))]
    return Err(unavailable());
    Ok(id)
}

/// The old path-only qualification fingerprint deliberately cannot authorize a
/// replacement file. Live WAL/journal files require an independent snapshot
/// workflow, not an implicit read using a potentially writable sidecar.
pub(super) fn quiescent(path: &Path) -> Result<(), OrchestrationError> {
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sidecar = path.as_os_str().to_owned();
        sidecar.push(suffix);
        match std::fs::symlink_metadata(PathBuf::from(sidecar)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err(denied()),
        }
    }
    Ok(())
}

pub(super) struct ScopedSqlite {
    pub conn: Connection,
    pub identity: DbTargetIdentity,
    path: PathBuf,
    file_id: String,
    _file: File,
}

impl ScopedSqlite {
    pub(super) fn open(path: &Path) -> Result<Self, OrchestrationError> {
        let path = path.canonicalize().map_err(|_| unavailable())?;
        quiescent(&path)?;
        let (file, file_id) = open_identity(&path)?;
        let conn = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|_| unavailable())?;
        if !conn.is_readonly("main").map_err(|_| unavailable())? {
            return Err(denied());
        }
        conn.busy_timeout(Duration::from_millis(250))
            .map_err(|_| unavailable())?;
        conn.execute_batch("PRAGMA query_only=ON; PRAGMA temp_store=MEMORY;")
            .map_err(|_| unavailable())?;
        if conn
            .query_row("PRAGMA query_only", [], |r| r.get::<_, i32>(0))
            .map_err(|_| unavailable())?
            != 1
        {
            return Err(denied());
        }
        for (setting, enable) in [
            (DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true),
            (DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
            (DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false),
            (DbConfig::SQLITE_DBCONFIG_ENABLE_FTS3_TOKENIZER, false),
        ] {
            if conn
                .set_db_config(setting, enable)
                .map_err(|_| unavailable())?
                != enable
            {
                return Err(denied());
            }
        }
        for (limit, value) in [
            (Limit::SQLITE_LIMIT_LENGTH, 1024 * 1024),
            (Limit::SQLITE_LIMIT_SQL_LENGTH, MAX_QUERY_BYTES as i32),
            (Limit::SQLITE_LIMIT_COLUMN, 128),
            (Limit::SQLITE_LIMIT_ATTACHED, 0),
            (Limit::SQLITE_LIMIT_EXPR_DEPTH, 64),
            (Limit::SQLITE_LIMIT_COMPOUND_SELECT, 20),
        ] {
            conn.set_limit(limit, value).map_err(|_| unavailable())?;
        }
        let version = conn
            .query_row("SELECT sqlite_version()", [], |r| r.get(0))
            .map_err(|_| unavailable())?;
        let target = format!("{}|{}", path.to_string_lossy(), file_id);
        let principal = "ro-handle".to_string();
        let own = Self {
            conn,
            path,
            file_id,
            _file: file,
            identity: DbTargetIdentity {
                engine: "sqlite".into(),
                server_version: version,
                connector: "rusqlite-bundled-guarded-v2".into(),
                target_fingerprint: fingerprint_target("sqlite", &target, &principal),
                principal,
            },
        };
        own.verify()?;
        Ok(own)
    }

    pub(super) fn verify(&self) -> Result<(), OrchestrationError> {
        if self.path.canonicalize().ok().as_ref() != Some(&self.path)
            || open_identity(&self.path)?.1 != self.file_id
        {
            return Err(denied());
        }
        quiescent(&self.path)
    }

    /// Only used during qualification, before installing the query authorizer.
    /// The probe is owned by Core; arbitrary caller-supplied write statements
    /// (including ATTACH or malformed SQL) are not executed or considered proof.
    pub(super) fn rejected_fixed_write(&self) -> bool {
        let name = format!("__taomni_readonly_probe_{}", uuid::Uuid::new_v4().simple());
        matches!(self.conn.execute(&format!("CREATE TABLE {name}(id INT)"), []),
            Err(rusqlite::Error::SqliteFailure(err, _)) if err.code == rusqlite::ErrorCode::ReadOnly)
    }

    pub(super) fn enable_read_policy(&self) -> Result<(), OrchestrationError> {
        self.conn
            .authorizer(Some(authorize))
            .map_err(|_| unavailable())
    }
}

/// Only read-only SQL over the selected main database and a deliberately
/// small set of non-I/O scalar/aggregate functions. No generic pragma access.
fn authorize(ctx: AuthContext<'_>) -> Authorization {
    let allowed = match ctx.action {
        AuthAction::Select | AuthAction::Recursive => true,
        AuthAction::Read { .. } => ctx.database_name.is_none_or(|name| name == "main"),
        AuthAction::Function { function_name } => matches!(
            function_name.to_ascii_lowercase().as_str(),
            "abs"
                | "avg"
                | "coalesce"
                | "count"
                | "group_concat"
                | "hex"
                | "ifnull"
                | "instr"
                | "length"
                | "like"
                | "glob"
                | "lower"
                | "ltrim"
                | "max"
                | "min"
                | "nullif"
                | "quote"
                | "replace"
                | "round"
                | "rtrim"
                | "sqlite_version"
                | "substr"
                | "substring"
                | "sum"
                | "total"
                | "trim"
                | "typeof"
                | "upper"
                | "unicode"
                | "date"
                | "datetime"
                | "time"
                | "strftime"
                | "julianday"
        ),
        AuthAction::Pragma {
            pragma_name,
            pragma_value,
        } => {
            pragma_name.eq_ignore_ascii_case("table_info")
                && pragma_value.is_some()
                && ctx.database_name.is_none_or(|name| name == "main")
        }
        _ => false,
    };
    if allowed {
        Authorization::Allow
    } else {
        Authorization::Deny
    }
}

pub(super) fn query(
    db: &ScopedSqlite,
    sql: &str,
    param: Option<&str>,
) -> Result<Value, OrchestrationError> {
    if sql.is_empty() || sql.len() > MAX_QUERY_BYTES {
        return Err(denied());
    }
    db.verify()?;
    db.enable_read_policy()?;
    let start = Instant::now();
    let mut callbacks = 0u32;
    db.conn
        .progress_handler(
            1000,
            Some(move || {
                callbacks += 1;
                callbacks > 2000 || start.elapsed() >= Duration::from_secs(2)
            }),
        )
        .map_err(|_| unavailable())?;
    let result = (|| {
        let mut stmt = db.conn.prepare(sql).map_err(|_| denied())?;
        if !stmt.readonly() {
            return Err(denied());
        }
        let columns: Vec<String> = stmt.column_names().iter().map(|c| c.to_string()).collect();
        let mut rows_out = Vec::new();
        let mut rows = match param {
            Some(p) => stmt.query([p]),
            None => stmt.query([]),
        }
        .map_err(|_| denied())?;
        let mut bytes = serde_json::to_vec(&columns).map_err(|_| denied())?.len();
        let mut truncated = false;
        while let Some(row) = rows.next().map_err(|_| denied())? {
            if rows_out.len() >= MAX_ROWS {
                truncated = true;
                break;
            }
            let mut obj = serde_json::Map::new();
            for (idx, name) in columns.iter().enumerate() {
                let value = match row.get_ref(idx).map_err(|_| denied())? {
                    rusqlite::types::ValueRef::Null => Value::Null,
                    rusqlite::types::ValueRef::Integer(i) => json!(i),
                    rusqlite::types::ValueRef::Real(f) => json!(f),
                    rusqlite::types::ValueRef::Text(b) => {
                        if b.len() > MAX_CELL_BYTES {
                            return Err(denied());
                        }
                        json!(String::from_utf8_lossy(b))
                    }
                    rusqlite::types::ValueRef::Blob(b) => json!(format!("<blob:{}B>", b.len())),
                };
                if obj.insert(name.clone(), value).is_some() {
                    return Err(denied());
                }
            }
            bytes += serde_json::to_vec(&obj).map_err(|_| denied())?.len() + 1;
            if bytes > MAX_RESULT_BYTES {
                truncated = true;
                break;
            }
            rows_out.push(Value::Object(obj));
        }
        Ok(
            json!({"columns":columns,"rowCount":rows_out.len(),"rows":rows_out,"truncated":truncated}),
        )
    })();
    db.conn
        .progress_handler(0, None::<fn() -> bool>)
        .map_err(|_| unavailable())?;
    db.verify()?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_readonly_handle_denies_attachments_and_unbounded_work() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.db");
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE items(id INTEGER, label TEXT); INSERT INTO items VALUES(1,'local');",
            )
            .unwrap();
        let db = ScopedSqlite::open(&path).unwrap();
        assert!(db.rejected_fixed_write());
        assert_eq!(
            query(&db, "SELECT label FROM items", None).unwrap()["rows"][0]["label"],
            "local"
        );
        assert_eq!(
            query(&db, "PRAGMA table_info(items)", None).unwrap()["rowCount"],
            2
        );
        for statement in [
            "PRAGMA query_only=OFF",
            "CREATE TABLE blocked(id)",
            "SELECT load_extension('not-allowed')",
            "WITH RECURSIVE numbers(x) AS(VALUES(1) UNION ALL SELECT x+1 FROM numbers) SELECT sum(x) FROM numbers",
        ] {
            assert!(query(&db, statement, None).is_err(), "{statement}");
        }
        let other = dir.path().join("never-created.db");
        assert!(
            query(
                &db,
                &format!("ATTACH DATABASE '{}' AS extra", other.display()),
                None
            )
            .is_err()
        );
        assert!(!other.exists());
    }

    #[test]
    fn same_path_replacement_invalidates_qualification_identity() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("sample.db");
        Connection::open(&first)
            .unwrap()
            .execute_batch("CREATE TABLE a(id)")
            .unwrap();
        let old = ScopedSqlite::open(&first).unwrap().identity.clone();
        std::fs::rename(&first, dir.path().join("previous.db")).unwrap();
        Connection::open(&first)
            .unwrap()
            .execute_batch("CREATE TABLE b(id)")
            .unwrap();
        let current = ScopedSqlite::open(&first).unwrap();
        assert_ne!(old.target_fingerprint, current.identity.target_fingerprint);
    }
}
