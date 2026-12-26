//! Finalize the old browser generation while the profile restore lease is held.
use crate::browser::{
    history::HistoryStore,
    identity::{
        directory::{StoredDirectory, validate_directory},
        storage,
    },
    model::BrowserError,
};
use crate::runtime::paths::ProfilePaths;
use std::path::Path;

pub(crate) fn on_profile_restored(data: &Path) -> Result<(), BrowserError> {
    let base = ProfilePaths::isolated(data);
    let Some(directory) = storage::read_directory_file::<StoredDirectory>(&base)? else {
        // Do not import, open or mutate the pre-identity browser environment.
        return Ok(());
    };
    validate_directory(&directory)?;
    for item in directory.identities {
        let scoped = storage::scoped_paths(&base, &item.id)?;
        // A native engine store can exist without an opened history database.
        // Create only the control DB if necessary, never a key or WebView.
        let mut history = HistoryStore::open_existing(&scoped)?;
        history.set_site_clear_pending()?;
        history.clear_working()?;
        history.clear_pending()?;
        history.clear_recently_closed()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::{identity::directory, paths};

    #[test]
    fn cold_registered_store_is_marked_without_opening_a_view_or_creating_a_key() {
        let t = tempfile::tempdir().unwrap();
        let base = ProfilePaths::isolated(t.path());
        let d = directory::load_or_create(&base).unwrap();
        let scoped = storage::scoped_paths(&base, &d.default_id).unwrap();
        let site = paths::sites_dir(&scoped, "cold-fixture");
        std::fs::create_dir_all(&site).unwrap();
        std::fs::write(site.join("cookie-fixture"), b"old").unwrap();
        assert!(!paths::browsing_db_path(&scoped).exists());
        assert!(!paths::key_path(&scoped).exists());
        on_profile_restored(t.path()).unwrap();
        assert!(
            HistoryStore::open_existing(&scoped)
                .unwrap()
                .site_clear_pending()
        );
        assert!(!paths::key_path(&scoped).exists());
        assert!(
            site.join("cookie-fixture").exists(),
            "the engine owns actual clearing"
        );
        assert!(
            !paths::browsing_db_path(&base).exists(),
            "legacy partition untouched"
        );
        on_profile_restored(t.path()).unwrap();
        assert!(
            HistoryStore::open_existing(&scoped)
                .unwrap()
                .site_clear_pending()
        );
    }
}
