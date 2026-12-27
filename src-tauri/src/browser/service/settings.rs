//! The app database remains authoritative for Vault/proxy resolution. The only
//! tables in a regular browser identity config are browser preferences and
//! bookmarks. Private history, grants, site/login data and journals live elsewhere.
use super::*;
impl BrowserService {
    pub(crate) fn settings<T>(
        &self,
        app_db: &Connection,
        run: impl FnOnce(&Connection) -> Result<T, BrowserError>,
    ) -> Result<T, BrowserError> {
        if self.paths.private_browser() {
            let mut slot = self
                .private_settings
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if slot.is_none() {
                let db = Connection::open_in_memory()
                    .map_err(|_| BrowserError::storage("private-settings"))?;
                crate::browser::store::init_tables(&db)
                    .map_err(|_| BrowserError::storage("private-settings"))?;
                *slot = Some(db);
            }
            return run(slot
                .as_ref()
                .ok_or_else(|| BrowserError::storage("private-settings"))?);
        }
        let Some(root) = self.paths.browser_partition.as_deref() else {
            return run(app_db);
        };
        let invalid = || BrowserError::storage("identity-config");
        crate::browser::paths::ensure_beneath(&self.paths.data, root, true)?;
        let db_path = root.join("settings.sqlite");
        let db = Connection::open_with_flags(
            &db_path,
            rusqlite::OpenFlags::default() | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|_| invalid())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&db_path, std::fs::Permissions::from_mode(0o600))
                .map_err(|_| invalid())?;
        }
        db.busy_timeout(std::time::Duration::from_secs(2))
            .map_err(|_| invalid())?;
        db.execute_batch("PRAGMA trusted_schema=OFF;")
            .map_err(|_| invalid())?;
        crate::browser::store::init_tables(&db).map_err(|_| invalid())?;
        run(&db)
    }
}
