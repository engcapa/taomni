use super::*;
use crate::viewer::local_html::{live::Document, service::Registry};

const TTL: Duration = Duration::from_secs(60);
type Offline = Document<()>;

fn request(path: &str) -> GrantRequest<'_> {
    GrantRequest {
        path,
        owner_window: "main",
        profile_generation: "profile",
        source: "workspace",
        read_only_reason: None,
        request_id: None,
        expected_file: None,
    }
}

fn fixture() -> (tempfile::TempDir, String, Scope<Offline>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.html");
    std::fs::write(&path, "<p>example</p>").unwrap();
    let scope = Arc::new(Registry::default()).scope();
    (dir, path.to_str().unwrap().to_owned(), scope)
}

#[test]
fn closing_and_reusing_a_label_during_validation_does_not_publish_the_old_grant() {
    let (_dir, path, scope) = fixture();
    let mut replacement = None;
    let old = scope.authorize_with(request(&path), TTL, |path, source| {
        let file = validate_entry(path, source)?;
        scope.close_window("main");
        replacement = Some(scope.authorize(request(path), TTL)?);
        Ok(file)
    });
    assert_eq!(old.unwrap_err().kind, PreviewAccessKind::StaleOwner);
    let replacement = replacement.unwrap();
    assert!(scope.peek_grant(&replacement.grant_id, "main").is_ok());
    assert_eq!(scope.active().unwrap().grants.len(), 1);
}

#[test]
fn profile_lock_and_matching_source_revocation_interrupt_path_validation() {
    let (_dir, path, scope) = fixture();
    for lock in [true, false] {
        let result = scope.authorize_with(request(&path), TTL, |path, source| {
            let file = validate_entry(path, source)?;
            if lock {
                scope.invalidate_all();
            } else {
                scope.revoke_source(source);
            }
            Ok(file)
        });
        assert_eq!(result.unwrap_err().kind, PreviewAccessKind::StaleOwner);
        assert_eq!(scope.active().unwrap().grants.len(), 0);
    }
    assert!(scope.authorize(request(&path), TTL).is_ok());
}

#[test]
fn an_old_validation_cannot_switch_back_to_a_replaced_profile() {
    let (_dir, path, scope) = fixture();
    scope.authorize(request(&path), TTL).unwrap();
    let mut replacement = None;
    let old = scope.authorize_with(request(&path), TTL, |path, source| {
        let mut next = request(path);
        next.profile_generation = "replacement";
        replacement = Some(scope.authorize(next, TTL)?);
        validate_entry(path, source)
    });
    assert_eq!(old.unwrap_err().kind, PreviewAccessKind::StaleOwner);
    let replacement = replacement.unwrap();
    assert!(scope.peek_grant(&replacement.grant_id, "main").is_ok());
}

#[test]
fn independent_authorization_and_unrelated_revocations_keep_the_same_profile_live() {
    let (_dir, path, scope) = fixture();
    let first = scope
        .authorize_with(request(&path), TTL, |path, source| {
            scope.close_window("detached");
            scope.revoke_source(LocalSource::MailAttachment);
            scope.authorize(request(path), TTL)?;
            validate_entry(path, source)
        })
        .unwrap();
    assert!(scope.peek_grant(&first.grant_id, "main").is_ok());
    assert_eq!(scope.active().unwrap().grants.len(), 2);
}

#[test]
fn a_reload_completed_during_file_validation_cannot_be_overwritten() {
    let (_dir, path, scope) = fixture();
    let ready = scope.authorize(request(&path), TTL).unwrap();
    let file = scope
        .consume_grant::<()>(&ready.grant_id, "main")
        .unwrap()
        .revalidate("main")
        .unwrap();
    let original = {
        let mut profile = scope.active().unwrap();
        let doc = Arc::new(profile.open_document("doc", file, None, false).unwrap());
        profile.install("doc", doc.clone());
        doc
    };
    let delayed = scope
        .authorize_with(request(&path), TTL, |path, source| {
            let file = validate_entry(path, source)?;
            let fresh = scope
                .prepare_reload("doc", "main")?
                .commit(false, std::convert::identity)?;
            assert_ne!(fresh.token, original.token);
            Ok(file)
        })
        .unwrap();
    let file = scope
        .consume_grant::<()>(&delayed.grant_id, "main")
        .unwrap()
        .revalidate("main")
        .unwrap();
    let mut profile = scope.active().unwrap();
    assert!(
        matches!(profile.open_document("doc", file, None, false), Err(e) if e.detail == "tab-generation")
    );
    assert_eq!(
        profile
            .sessions
            .current("doc", "main")
            .unwrap()
            .document_generation,
        2
    );
}

#[test]
fn unsuccessful_file_checks_release_their_validation_slots() {
    let (_dir, path, scope) = fixture();
    for _ in 0..600 {
        let error = scope
            .authorize_with(request(&path), TTL, |_, _| Err(policy("fixture")))
            .unwrap_err();
        assert_eq!(error.detail, "fixture");
    }
    assert!(scope.authorize(request(&path), TTL).is_ok());
}
