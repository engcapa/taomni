//! One-time grant rules: validation, ownership, TTL, generation and identity.
use super::{Fixture, GENERATION, OTHER_OWNER, OWNER};
use crate::browser::local::{LocalService, grant as grant_rules};
use crate::browser::model::ErrorCode;
use crate::runtime::paths::ProfilePaths;
use crate::viewer::{create_temp, release_temp};
use std::fs;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

#[test]
fn grant_accepts_real_html_and_htm_files_only_with_canonical_identity() {
    let fixture = Fixture::new();
    let html = fixture.html("page.html", "<p>ok</p>");
    let htm = fixture.html("PAGE.HTM", "<p>ok</p>");
    let text = fixture.write("page.txt", "plain");
    let css = fixture.write("style.css", "body{}");
    let directory = fixture.dir().join("sub");
    fs::create_dir(&directory).unwrap();

    let grant = fixture
        .service
        .grant(
            html.to_str().unwrap(),
            "local",
            Some("remote-temp"),
            OWNER,
            GENERATION,
            Some("req-1"),
        )
        .unwrap();
    assert_eq!(grant.name, "page.html");
    // The grant exposes the sanitized display path, while the actual Core
    // authority is bound to the canonical OS object (including Windows'
    // extended-length prefix when used for handle operations).
    assert_eq!(
        grant.path,
        crate::viewer::paths::display(&html.canonicalize().unwrap())
    );
    assert_eq!(
        std::path::Path::new(&grant.path).canonicalize().unwrap(),
        html.canonicalize().unwrap()
    );
    assert_eq!(grant.source, "local");
    assert_eq!(grant.read_only_reason.as_deref(), Some("remote-temp"));
    let ttl = grant.expires_at.saturating_sub(now_ms());
    assert!((59_000..=61_000).contains(&ttl), "ttl={ttl}");
    assert_eq!(grant_rules::GRANT_TTL_MS, 60_000);
    assert_eq!(grant.grant_id.len(), 32);

    let htm_grant = fixture.grant(&htm, "workspace", OWNER, GENERATION);
    assert_eq!(htm_grant.name, "PAGE.HTM");
    assert_eq!(htm_grant.source, "workspace");

    for (path, detail, code) in [
        (text.as_path(), "not-html", ErrorCode::Unsupported),
        (css.as_path(), "not-html", ErrorCode::Unsupported),
    ] {
        let error = fixture
            .service
            .grant(
                path.to_str().unwrap(),
                "local",
                None,
                OWNER,
                GENERATION,
                None,
            )
            .unwrap_err();
        assert_eq!(error.code, code);
        assert_eq!(error.detail_id.as_deref(), Some(detail));
    }
    let missing = fixture.dir().join("missing.html");
    let error = fixture
        .service
        .grant(
            missing.to_str().unwrap(),
            "local",
            None,
            OWNER,
            GENERATION,
            None,
        )
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert_eq!(error.detail_id.as_deref(), Some("missing"));
    let error = fixture
        .service
        .grant(
            directory.to_str().unwrap(),
            "local",
            None,
            OWNER,
            GENERATION,
            None,
        )
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PolicyDenied);
    assert_eq!(error.detail_id.as_deref(), Some("not-regular"));
}

#[test]
fn grant_rejects_relative_parent_traversal_and_bad_inputs() {
    let fixture = Fixture::new();
    let html = fixture.html("page.html", "<p>ok</p>");
    for bad in [
        "page.html".to_string(),
        format!("{}/../page.html", fixture.dir().to_string_lossy()),
        format!("{}/./../page.html", fixture.dir().to_string_lossy()),
        String::new(),
    ] {
        let error = fixture
            .service
            .grant(&bad, "local", None, OWNER, GENERATION, None)
            .unwrap_err();
        assert_eq!(error.detail_id.as_deref(), Some("invalid-path"), "{bad}");
    }
    let error = fixture
        .service
        .grant(
            html.to_str().unwrap(),
            "unknown-source",
            None,
            OWNER,
            GENERATION,
            None,
        )
        .unwrap_err();
    assert_eq!(error.detail_id.as_deref(), Some("invalid-source"));
    let error = fixture
        .service
        .grant(html.to_str().unwrap(), "local", None, "", GENERATION, None)
        .unwrap_err();
    assert_eq!(error.detail_id.as_deref(), Some("invalid-owner"));
    let error = fixture
        .service
        .grant(html.to_str().unwrap(), "local", None, OWNER, "", None)
        .unwrap_err();
    assert_eq!(error.detail_id.as_deref(), Some("invalid-generation"));
    let error = fixture
        .service
        .grant(
            html.to_str().unwrap(),
            "local",
            Some(&"x".repeat(300)),
            OWNER,
            GENERATION,
            None,
        )
        .unwrap_err();
    assert_eq!(error.detail_id.as_deref(), Some("invalid-read-only-reason"));
}

#[test]
fn grant_enforces_size_limit_and_owned_temp_only() {
    let fixture = Fixture::new();
    let large = fixture.dir().join("large.html");
    let handle = fs::File::create(&large).unwrap();
    handle
        .set_len(crate::browser::model::LOCAL_HTML_LIMIT + 1)
        .unwrap();
    let error = fixture
        .service
        .grant(
            large.to_str().unwrap(),
            "local",
            None,
            OWNER,
            GENERATION,
            None,
        )
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::TooLarge);
    assert_eq!(error.detail_id.as_deref(), Some("html-too-large"));

    // A real file outside the viewer temp registry is never a temporary copy.
    for source in ["remote-temp", "mail-attachment"] {
        let html = fixture.html("ordinary.html", "<p>not a temp copy</p>");
        let error = fixture
            .service
            .grant(
                html.to_str().unwrap(),
                source,
                None,
                OWNER,
                GENERATION,
                None,
            )
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::PolicyDenied, "{source}");
        assert_eq!(error.detail_id.as_deref(), Some("temp-not-owned"));
    }

    // Owned temp copies are accepted under both temporary sources, but keep
    // the file identity and never expose a shared directory root.
    for source in ["remote-temp", "mail-attachment"] {
        let temp = create_temp("attachment.html", b"<p>mail attachment</p>").unwrap();
        let grant = fixture
            .service
            .grant(&temp.path, source, Some(source), OWNER, GENERATION, None)
            .unwrap();
        assert_eq!(grant.source, source);
        assert_eq!(grant.name, "attachment.html");
        assert_eq!(grant.read_only_reason.as_deref(), Some(source));
        let consumed = fixture
            .service
            .consume_grant(&grant.grant_id, OWNER)
            .unwrap();
        assert_eq!(consumed.source(), source);
        let opened = fixture
            .service
            .open("temp-tab", OWNER, consumed, false, true, "app", None)
            .unwrap();
        assert_eq!(opened.path, grant.path);
        fixture.service.close_tab("temp-tab", OWNER).unwrap();
        release_temp(&temp.path).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn grant_rejects_symlink_entry_and_symlink_swap_before_open() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new();
    let real = fixture.html("real.html", "<p>real</p>");
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.html");
    fs::write(&secret, b"<p>outside</p>").unwrap();
    let link = fixture.dir().join("link.html");
    symlink(&real, &link).unwrap();
    let error = fixture
        .service
        .grant(
            link.to_str().unwrap(),
            "local",
            None,
            OWNER,
            GENERATION,
            None,
        )
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PolicyDenied);
    assert_eq!(error.detail_id.as_deref(), Some("symlink"));

    // Replacing the entry with a symlink after grant issuance fails at consume.
    let target = fixture.html("target.html", "<p>target</p>");
    let grant = fixture.grant(&target, "local", OWNER, GENERATION);
    fs::remove_file(&target).unwrap();
    symlink(&secret, &target).unwrap();
    let error = fixture
        .service
        .consume_grant(&grant.grant_id, OWNER)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PolicyDenied);
    assert_eq!(error.detail_id.as_deref(), Some("symlink"));
}

#[test]
fn grant_and_consume_are_owner_bound_and_one_time() {
    let fixture = Fixture::new();
    let path = fixture.html("index.html", "<p>hello</p>");
    let grant = fixture
        .service
        .grant(
            path.to_str().unwrap(),
            "local",
            None,
            OWNER,
            GENERATION,
            Some("req-2"),
        )
        .unwrap();

    // Another window cannot consume or inspect the owner's grant, and the
    // rightful owner can still use it afterwards.
    let peek_error = fixture
        .service
        .peek_grant(&grant.grant_id, OTHER_OWNER)
        .unwrap_err();
    assert_eq!(peek_error.code, ErrorCode::StaleOwner);
    assert_eq!(peek_error.detail_id.as_deref(), Some("grant-owner"));
    let consume_error = fixture
        .service
        .consume_grant(&grant.grant_id, OTHER_OWNER)
        .unwrap_err();
    assert_eq!(consume_error.code, ErrorCode::StaleOwner);
    assert_eq!(consume_error.detail_id.as_deref(), Some("grant-owner"));

    let summary = fixture.service.peek_grant(&grant.grant_id, OWNER).unwrap();
    assert_eq!(summary.path, grant.path);
    assert_eq!(summary.name, "index.html");
    assert_eq!(summary.owner_window, OWNER);
    assert_eq!(summary.source, "local");
    assert!(summary.identity_key.starts_with(&summary.path));
    assert!(summary.identity_key.contains('#'));
    // Peeking does not consume.
    let consumed = fixture
        .service
        .consume_grant(&grant.grant_id, OWNER)
        .unwrap();
    assert_eq!(consumed.path(), grant.path.as_str());
    assert_eq!(consumed.identity_key(), summary.identity_key);

    // A consumed grant is gone forever.
    let error = fixture
        .service
        .consume_grant(&grant.grant_id, OWNER)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::StaleOwner);
    assert_eq!(error.detail_id.as_deref(), Some("grant-unknown"));
    let error = fixture
        .service
        .peek_grant(&grant.grant_id, OWNER)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::StaleOwner);
    assert_eq!(error.detail_id.as_deref(), Some("grant-unknown"));
}

#[test]
fn grant_expires_after_the_short_ttl() {
    let directory = tempfile::tempdir().unwrap();
    let service = LocalService::with_test_grant_ttl(
        ProfilePaths::isolated(directory.path()),
        Duration::from_millis(25),
    );
    let path = directory.path().join("index.html");
    fs::write(&path, b"<p>expiring</p>").unwrap();
    let grant = service
        .grant(
            path.to_str().unwrap(),
            "local",
            None,
            OWNER,
            GENERATION,
            None,
        )
        .unwrap();
    assert!(grant.expires_at >= now_ms());
    std::thread::sleep(Duration::from_millis(60));
    let error = service.peek_grant(&grant.grant_id, OWNER).unwrap_err();
    assert_eq!(error.detail_id.as_deref(), Some("grant-expired"));
    let error = service.consume_grant(&grant.grant_id, OWNER).unwrap_err();
    assert_eq!(error.detail_id.as_deref(), Some("grant-expired"));
    assert!(service.peek_grant(&grant.grant_id, OWNER).is_err());
}

#[test]
fn changed_file_identity_invalidates_the_grant() {
    let fixture = Fixture::new();
    let path = fixture.html("index.html", "<p>v1</p>");
    let grant = fixture.grant(&path, "local", OWNER, GENERATION);
    fs::write(&path, b"<!doctype html><p>version two is longer</p>").unwrap();
    let error = fixture
        .service
        .consume_grant(&grant.grant_id, OWNER)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::SourceChanged);
    assert_eq!(error.detail_id.as_deref(), Some("source-changed"));
    // Consumption already removed the grant, so it cannot be replayed.
    assert_eq!(
        fixture
            .service
            .consume_grant(&grant.grant_id, OWNER)
            .unwrap_err()
            .detail_id
            .as_deref(),
        Some("grant-unknown")
    );

    // Identity is re-checked between consume and open as well.
    let grant = fixture.grant(&path, "local", OWNER, GENERATION);
    let consumed = fixture
        .service
        .consume_grant(&grant.grant_id, OWNER)
        .unwrap();
    fs::write(
        &path,
        b"<!doctype html><p>version three is longer still</p>",
    )
    .unwrap();
    let error = fixture
        .service
        .open("tab", OWNER, consumed, false, true, "app", None)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::SourceChanged);
    assert_eq!(error.detail_id.as_deref(), Some("source-changed"));
}

#[test]
fn open_requires_the_grant_owner_and_generation() {
    let fixture = Fixture::new();
    let path = fixture.html("index.html", "<p>owner</p>");
    let grant = fixture.grant(&path, "local", OWNER, GENERATION);
    let consumed = fixture
        .service
        .consume_grant(&grant.grant_id, OWNER)
        .unwrap();
    let error = fixture
        .service
        .open("tab", OTHER_OWNER, consumed, false, true, "app", None)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::StaleOwner);
    assert_eq!(error.detail_id.as_deref(), Some("grant-owner"));

    // Rotating the profile generation purges pending grants and live sessions.
    let grant = fixture.grant(&path, "local", OWNER, GENERATION);
    let new_generation = "018f6811-b7b1-7000-8000-000000000002";
    let rotated = fixture.grant(&path, "local", OWNER, new_generation);
    let error = fixture
        .service
        .consume_grant(&grant.grant_id, OWNER)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::StaleOwner);
    assert_eq!(error.detail_id.as_deref(), Some("grant-unknown"));
    assert!(
        fixture
            .service
            .consume_grant(&rotated.grant_id, OWNER)
            .is_ok()
    );
}
