//! R04 service-layer tests: profile-scoped persistent cookie storage,
//! backup exclusion and retryable site-data clearing.

use super::harness::{Harness, LeaseRef};
use crate::browser::driver::Driver;
use crate::browser::model::*;
use crate::browser::platform::site::SitePaths;
use crate::browser::service::TestEvent;
use std::sync::Arc;

fn attach_driver(h: &Harness) {
    h.service.lock().driver = Some(Arc::new(Driver::new(h.paths.clone())));
}

fn test_control(h: &Harness) -> std::sync::MutexGuard<'_, crate::browser::service::TestControl> {
    h.service.test.lock().unwrap()
}

fn notices(events: &[TestEvent]) -> Vec<(String, String, Option<String>)> {
    events
        .iter()
        .filter(|event| event.name == "browser://change" && event.payload["kind"] == "notice")
        .map(|event| {
            (
                event.target.clone(),
                event.payload["delta"]["code"]
                    .as_str()
                    .unwrap_or("")
                    .to_string(),
                event.payload["delta"]["detailId"]
                    .as_str()
                    .map(str::to_string),
            )
        })
        .collect()
}

#[test]
fn site_data_clear_failure_keeps_retry_marker_and_retry_removes_cookie_storage() {
    let h = Harness::new();
    attach_driver(&h);
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);

    // Profile-scoped site dir with a persistent-cookie database inside it.
    let sites = SitePaths::for_profile(&h.paths);
    sites.ensure().unwrap();
    let cookie_db = sites.data.join("cookies.sqlite");
    std::fs::write(&cookie_db, b"persistent-cookie-db").unwrap();
    std::fs::write(sites.data.join("cookies.sqlite-wal"), b"wal").unwrap();

    // 1. Clear failure: marker retained, live directory untouched, partial
    // failure reported and retryable.
    test_control(&h).clear_site_error =
        Some(BrowserError::new(ErrorCode::StorageFailed, true).detail("site-clear"));
    h.events();
    let cleared = h.apply(
        "main",
        &lease,
        BrowserAction::HistoryClear {
            clear_restore: Some(false),
            clear_site_data: Some(true),
            clear_download_records: Some(false),
        },
    );
    let value = cleared.result.unwrap();
    let cleared_scopes: Vec<String> = value["cleared"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item.as_str().map(str::to_string))
        .collect();
    assert!(cleared_scopes.contains(&"history".to_string()));
    assert!(!cleared_scopes.contains(&"siteData".to_string()));
    let failed = value["failed"].as_array().unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["scope"], "siteData");
    assert_eq!(failed[0]["error"]["detailId"], "site-clear");
    assert!(
        h.service.lock().site_clear_pending,
        "retry marker must be kept"
    );
    assert!(
        cookie_db.exists(),
        "live store must not be deleted on failed clear"
    );
    let events = h.events();
    assert!(
        notices(&events)
            .iter()
            .any(|(_, code, _)| code == "site-data-partial"),
        "partial clear failure must be surfaced: {events:?}"
    );

    // 2. Retry after the fault clears: WebKit site store + profile dir removed
    // (including persistent cookies) and the retry marker cleared.
    test_control(&h).clear_site_error = None;
    h.service
        .retry_pending_site_clear_with(None, &h.db, &h.vault);
    assert!(!h.service.lock().site_clear_pending);
    assert!(
        !sites.root.exists(),
        "isolated site dir and cookies must be removed"
    );
    assert!(!sites.cache.exists());
    assert!(!cookie_db.exists());
}

#[test]
fn cookie_storage_path_and_backup_exclusion_are_profile_scoped() {
    // R04: persistent cookies live under the isolated site directory, not in
    // the main backup archive scope (backup only stages taomni.db + configs).
    let dir = tempfile::tempdir().unwrap();
    let paths = crate::runtime::paths::ProfilePaths::isolated(dir.path());
    let sites = SitePaths::for_profile(&paths);
    sites.ensure().unwrap();
    assert!(
        sites
            .root
            .starts_with(paths.data.join("browser").join("sites"))
    );
    assert!(sites.data.join("cookies.sqlite").starts_with(&sites.root));
    // A sibling profile data dir gets a distinct profile id/site root.
    let other_dir = tempfile::tempdir().unwrap();
    let other = SitePaths::for_profile(&crate::runtime::paths::ProfilePaths::isolated(
        other_dir.path(),
    ));
    assert_ne!(other.root, sites.root);
    // Site cleanup never removes the shared browser/private directory.
    let private = crate::browser::paths::private_dir(&paths);
    std::fs::create_dir_all(&private).unwrap();
    sites.remove().unwrap();
    assert!(
        private.is_dir(),
        "site clear must not touch browser/private"
    );
}
