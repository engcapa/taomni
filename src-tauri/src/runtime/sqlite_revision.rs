//! Observe real SQLite commits (including ABA) on one connection; reserve
//! the same database only at a short publication transaction. The owner
//! supplies the authorized path; this never creates a DB or writes records.
use rusqlite::{Connection, OpenFlags};
use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
    time::Duration,
};

pub(crate) struct SqliteRevision {
    connection: Mutex<Connection>,
    version: i64,
    #[cfg(unix)]
    file: (u64, u64),
}
pub(crate) struct SqlitePublication<'a> {
    connection: MutexGuard<'a, Connection>,
}
fn version(connection: &Connection) -> Result<i64, String> {
    connection
        .query_row("PRAGMA data_version", [], |r| r.get(0))
        .map_err(|_| "Route source database unavailable".into())
}
#[cfg(unix)]
fn identity(path: &Path) -> Result<(u64, u64), String> {
    use std::os::unix::fs::MetadataExt;
    let info = std::fs::metadata(path).map_err(|_| "Route source database unavailable")?;
    if !info.is_file() {
        return Err("Route source database unavailable".into());
    }
    Ok((info.dev(), info.ino()))
}
impl SqliteRevision {
    fn current(&self, connection: &Connection) -> Result<(), String> {
        #[cfg(unix)]
        if identity(Path::new(
            connection
                .path()
                .ok_or("Route source database unavailable")?,
        ))? != self.file
        {
            return Err("Route source database replaced".into());
        }
        if version(connection)? != self.version {
            return Err("Route source database changed".into());
        }
        Ok(())
    }
    pub(crate) fn observe(path: &Path) -> Result<Self, String> {
        #[cfg(unix)]
        let file = identity(path)?;
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|_| "Route source database unavailable")?;
        connection
            .busy_timeout(Duration::ZERO)
            .map_err(|_| "Route source database unavailable")?;
        let version = version(&connection)?;
        let observed = Self {
            connection: Mutex::new(connection),
            version,
            #[cfg(unix)]
            file,
        };
        observed.check_current()?;
        Ok(observed)
    }

    pub(crate) fn read<T>(
        &self,
        read: impl FnOnce(&Connection) -> Result<T, String>,
    ) -> Result<T, String> {
        let connection = self
            .connection
            .try_lock()
            .map_err(|_| "Route source database busy")?;
        self.current(&connection)?;
        let result = read(&connection)?;
        self.current(&connection)?;
        Ok(result)
    }
    pub(crate) fn check_current(&self) -> Result<(), String> {
        self.read(|_| Ok(()))
    }

    pub(crate) fn lock_current(&self) -> Result<SqlitePublication<'_>, String> {
        let connection = self
            .connection
            .try_lock()
            .map_err(|_| "Route source database busy")?;
        // No wait while another writer might own a Core/Vault data lock.
        connection
            .execute_batch("BEGIN IMMEDIATE")
            .map_err(|_| "Route source database busy")?;
        let guard = SqlitePublication { connection };
        self.current(&guard.connection)?;
        Ok(guard)
    }
}
impl Drop for SqlitePublication<'_> {
    fn drop(&mut self) {
        let _ = self.connection.execute_batch("ROLLBACK");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn r129_source_replacement_cannot_reuse_an_old_sqlite_observation() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original.db");
        let replacement = dir.path().join("fresh.db");
        for path in [&original, &replacement] {
            Connection::open(path)
                .unwrap()
                .execute_batch("CREATE TABLE data(n INTEGER);")
                .unwrap();
        }
        let old = SqliteRevision::observe(&original).unwrap();
        std::fs::rename(replacement, &original).unwrap();
        assert!(old.check_current().is_err());
        assert!(old.lock_current().is_err());
        assert!(SqliteRevision::observe(&original).is_ok());
    }
    #[test]
    fn source_revision_checks_real_aba_and_holds_a_short_nonblocking_publication_lock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.db");
        let writer = Connection::open(&path).unwrap();
        writer
            .execute_batch("CREATE TABLE item(value TEXT); INSERT INTO item VALUES('a');")
            .unwrap();
        writer.busy_timeout(Duration::ZERO).unwrap();
        let old = SqliteRevision::observe(&path).unwrap();
        writer
            .execute_batch("UPDATE item SET value='b'; UPDATE item SET value='a';")
            .unwrap();
        assert!(old.lock_current().is_err());
        let live = SqliteRevision::observe(&path).unwrap();
        let held = live.lock_current().unwrap();
        assert!(writer.execute("UPDATE item SET value='c'", []).is_err());
        drop(held);
        writer.execute("UPDATE item SET value='c'", []).unwrap();
        assert!(live.lock_current().is_err());
    }
}
