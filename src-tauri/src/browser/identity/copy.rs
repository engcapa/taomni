//! Allowlisted, independent copies of user preferences. This module deliberately
//! cannot open history, cookies, grants, profiles' vaults, tasks or sessions.
use super::{IdentityCopySelection, directory::StoredDirectory, storage};
use crate::browser::{model::*, preferences, service::BrowserService, store};
use rusqlite::Connection;
use std::path::Path;

pub(crate) fn display_completed(db: &Connection) -> Result<bool, BrowserError> {
    db.query_row(
        "SELECT show_completed FROM browser_download_display WHERE id=1",
        [],
        |r| r.get(0),
    )
    .map_err(|_| BrowserError::storage("identity-download-pref"))
}
pub(crate) fn set_display_completed(db: &Connection, value: bool) -> Result<(), BrowserError> {
    db.execute(
        "UPDATE browser_download_display SET show_completed=?1 WHERE id=1",
        [value],
    )
    .map_err(|_| BrowserError::storage("identity-download-pref"))?;
    Ok(())
}
fn independent_network(mut n: BrowserNetworkPreferences) -> BrowserNetworkPreferences {
    if n.mode != "custom" {
        n.custom = BrowserNetworkPreferences::default().custom;
        return n;
    }
    let sensitive = !n.custom.username.is_empty()
        || !n.custom.password_ref.is_empty()
        || n.custom.mode == "session";
    if sensitive {
        // Incomplete custom session is deliberately unresolved, never silently direct.
        n.custom = BrowserNetworkPreferences::default().custom;
        n.custom.mode = "session".into();
        n.custom.session_id.clear();
    }
    n
}
fn remove_created_settings(root: &Path) {
    // Remove only the known files and empty directories *we* created, never an unfamiliar file.
    for n in [
        "settings.sqlite",
        "settings.sqlite-wal",
        "settings.sqlite-shm",
        "settings.sqlite-journal",
    ] {
        let _ = std::fs::remove_file(root.join(n));
    }
    for n in ["private", "sites"] {
        let _ = std::fs::remove_dir(root.join(n));
    }
    let _ = std::fs::remove_dir(root);
}
pub(crate) fn prepare_copy_and_write(
    source: &BrowserService,
    id: &str,
    dir: &StoredDirectory,
    options: &IdentityCopySelection,
) -> Result<(), BrowserError> {
    if source.scoped_id().is_none() {
        return Err(BrowserError::policy_denied("identity-copy-regular"));
    }
    let root = storage::identities_root(&source.paths).join(storage::safe_identity_id(id)?);
    if !matches!(std::fs::symlink_metadata(&root),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
    {
        return Err(BrowserError::storage("identity-copy-target"));
    }
    let empty = Connection::open_in_memory().map_err(|_| BrowserError::storage("identity-copy"))?;
    let (mut prefs, bookmarks, show) = source.settings(&empty, |db| {
        let p = preferences::read_preferences(db)?;
        Ok((
            p,
            if options.bookmarks {
                store::list_bookmarks(db)?
            } else {
                vec![]
            },
            if options.downloads {
                display_completed(db)?
            } else {
                true
            },
        ))
    })?;
    let mut new = BrowserPreferences::default();
    if options.search {
        new.search_template = prefs.search_template;
    }
    if options.proxy {
        new.network = independent_network(prefs.network);
    }
    if options.html {
        prefs.local_html.network = independent_network(prefs.local_html.network);
        new.local_html = prefs.local_html;
    }
    let paths = storage::scoped_paths(&source.paths, id)?;
    let isolated = BrowserService::new(paths, "copy-preparation".into());
    let written = isolated
        .settings(&empty, |db| {
            // write_preferences owns its CAS transaction. The fresh partition
            // is unreachable until *all* initialization and catalog publication succeed.
            if !matches!(
                preferences::write_preferences(db, 0, &new)?,
                preferences::PreferencesWriteOutcome::Accepted(_)
            ) {
                return Err(BrowserError::storage("identity-copy-conflict"));
            }
            let tx = db
                .unchecked_transaction()
                .map_err(|_| BrowserError::storage("identity-copy"))?;
            for b in bookmarks {
                store::add_bookmark(&tx, &b.title, &b.url)?;
            }
            set_display_completed(&tx, show)?;
            tx.commit()
                .map_err(|_| BrowserError::storage("identity-copy"))
        })
        .and_then(|()| super::directory::prepare_and_write(&source.paths, dir, Some(id)));
    if written.is_err() {
        remove_created_settings(&root);
    }
    written
}
