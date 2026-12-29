//! Bind a short personal SQLite review to the original file handle. Never
//! close a second raw descriptor while SQLite holds process-scoped locks.
use super::{Result, denied};
use rusqlite::{Connection, ffi};
use std::path::Path;

pub(super) fn at_original_path(conn: &Connection, path: &Path) -> Result<()> {
    if conn.path().map(Path::new) != Some(path) {
        return Err(denied());
    }
    let mut moved: std::ffi::c_int = -1;
    // SAFETY: conn stays live, exclusively borrowed by this command's owner.
    // A supported SQLite VFS writes a single int and retains neither pointer.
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
