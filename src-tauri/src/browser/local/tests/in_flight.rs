//! A consumed grant is still revocable until it becomes a live session.
use super::{Fixture, GENERATION, OTHER_OWNER, OWNER, get};
use crate::browser::model::ErrorCode;
use tauri::http::StatusCode;

#[test]
fn closing_a_window_revokes_its_in_flight_open_even_if_the_label_is_reused() {
    let f = Fixture::new();
    let path = f.html("doc.html", "original");
    let issue = |owner| {
        let grant = f.grant(&path, "local", owner, GENERATION);
        f.service.consume_grant(&grant.grant_id, owner).unwrap()
    };
    let late = issue(OWNER);
    let independent = issue(OTHER_OWNER);
    f.service.close_window(OWNER);
    let current = f.open_local("main-tab", &path);

    let rejected = f
        .service
        .open("main-tab", OWNER, late, false, false, "none", None);
    assert!(matches!(rejected, Err(ref error) if error.code == ErrorCode::StaleOwner));
    assert_eq!(get(&current.preview.url, OWNER).status(), StatusCode::OK);
    let other = f
        .service
        .open(
            "other-tab",
            OTHER_OWNER,
            independent,
            false,
            false,
            "none",
            None,
        )
        .unwrap();
    assert_eq!(
        get(&other.preview.url, OTHER_OWNER).status(),
        StatusCode::OK
    );
}

#[test]
fn lock_revokes_consumed_grants_even_if_the_generation_string_does_not_change() {
    let f = Fixture::new();
    let path = f.html("doc.html", "private");
    let grant = f.grant(&path, "local", OWNER, GENERATION);
    let consumed = f.service.consume_grant(&grant.grant_id, OWNER).unwrap();
    f.service.on_vault_locked();
    let rejected = f
        .service
        .open("doc", OWNER, consumed, false, false, "none", None);
    assert!(matches!(rejected, Err(ref error) if error.code == ErrorCode::StaleOwner));
    assert_eq!(f.service.active_tabs(), 0);
    let fresh = f.open_local("doc", &path);
    assert_eq!(get(&fresh.preview.url, OWNER).status(), StatusCode::OK);
}

#[test]
fn a_consumed_grant_cannot_move_to_another_service_with_the_same_generation() {
    let source = Fixture::new();
    let target = Fixture::new();
    let path = source.html("doc.html", "source");
    let grant = source.grant(&path, "local", OWNER, GENERATION);
    let consumed = source
        .service
        .consume_grant(&grant.grant_id, OWNER)
        .unwrap();
    let current = target.open_local("doc", &target.html("other.html", "target"));
    let rejected = target
        .service
        .open("doc", OWNER, consumed, false, false, "none", None);
    assert!(matches!(rejected, Err(ref error) if error.code == ErrorCode::StaleOwner));
    assert_eq!(get(&current.preview.url, OWNER).status(), StatusCode::OK);
}

#[test]
fn a_valid_grant_cannot_replace_a_document_owned_by_another_window() {
    let f = Fixture::new();
    let active = f.open_local("doc", &f.html("current.html", "active"));
    let other = f.grant(
        &f.html("other.html", "other"),
        "local",
        OTHER_OWNER,
        GENERATION,
    );
    let grant = f
        .service
        .consume_grant(&other.grant_id, OTHER_OWNER)
        .unwrap();
    let result = f
        .service
        .open("doc", OTHER_OWNER, grant, false, false, "none", None);
    assert!(matches!(result, Err(ref error) if error.code == ErrorCode::StaleOwner));
    assert_eq!(get(&active.preview.url, OWNER).status(), StatusCode::OK);
    assert_eq!(f.service.active_tabs(), 1);
}

#[test]
fn a_late_open_cannot_undo_a_newer_refresh_of_the_same_document() {
    let f = Fixture::new();
    let path = f.html("doc.html", "active");
    let first = f.open_local("doc", &path);
    let pending = f.grant(&path, "local", OWNER, GENERATION);
    let fresh = f
        .service
        .reload("doc", OWNER, false, false, "none", None)
        .unwrap();
    let late = f.service.consume_grant(&pending.grant_id, OWNER).unwrap();
    let result = f
        .service
        .open("doc", OWNER, late, false, true, "none", None);
    assert!(matches!(result, Err(ref error) if error.code == ErrorCode::StaleOwner));
    assert_eq!(
        get(&first.preview.url, OWNER).status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(get(&fresh.preview.url, OWNER).status(), StatusCode::OK);
    assert!(!fresh.allow_scripts);
    let replacement = f.open_local("doc", &path);
    assert_eq!(
        get(&fresh.preview.url, OWNER).status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        get(&replacement.preview.url, OWNER).status(),
        StatusCode::OK
    );
}

#[test]
fn an_unrelated_open_does_not_invalidate_a_pending_replacement() {
    let f = Fixture::new();
    let path = f.html("doc.html", "active");
    let first = f.open_local("doc", &path);
    let pending = f.grant(&path, "local", OWNER, GENERATION);
    let grant = f.service.consume_grant(&pending.grant_id, OWNER).unwrap();
    let other = f.open_local("other", &f.html("other.html", "other"));
    let fresh = f
        .service
        .open("doc", OWNER, grant, false, false, "none", None)
        .unwrap();
    assert_eq!(
        get(&first.preview.url, OWNER).status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(get(&other.preview.url, OWNER).status(), StatusCode::OK);
    assert_eq!(get(&fresh.preview.url, OWNER).status(), StatusCode::OK);
}
