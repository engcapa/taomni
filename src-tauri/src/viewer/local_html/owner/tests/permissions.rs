use super::*;

fn open_local(f: &Fixture) -> Preview {
    let grant = f
        .owner
        .grant(
            &f.main,
            Selection {
                source: LocalSource::Local,
                ..f.selection()
            },
        )
        .unwrap();
    let Opened::Opened { preview } = f.owner.open(&f.main, &grant.grant_id, "request").unwrap()
    else {
        panic!("new local preview required")
    };
    preview
}

#[tokio::test]
async fn local_access_is_scoped_to_the_selected_file_and_new_grants_require_reload() {
    let f = Fixture::new();
    fs::write(&f.path, r#"<script>authorScript()</script><link rel="stylesheet" href="theme.css">
        <script src="https://cdn.example/app.js"></script><img src="https://cdn.example/picture.png">
        <link rel="preconnect" href="https://preconnect.example"><img src="../outside.png">"#).unwrap();
    fs::write(f._directory.path().join("theme.css"), "h1{color:blue}").unwrap();
    fs::write(f._directory.path().join("private.css"), "private").unwrap();
    f.owner.apply_local_access(0, Permissions::LOCAL).unwrap();
    let first = open_local(&f);
    assert!(first.allow_scripts && first.allow_network && first.allow_resources);
    let (status, body) = f.fetch(&first.url, &f.main).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("authorScript()") && body.contains("https://cdn.example/app.js"));
    assert!(body.contains("http: https: ws: wss:"));
    assert!(body.contains("sandbox allow-scripts") && body.contains("form-action 'none'"));
    for marker in [
        "window.fetch = async",
        "allow-same-origin",
        "allow-popups",
        "__TAURI",
        "_net/",
    ] {
        assert!(!body.contains(marker), "{marker}");
    }
    let root = first.url.rsplit_once('/').unwrap().0;
    for denied in [
        "private.css",
        "../outside.png",
        "%252e%252e/outside.png",
        "_net/https",
    ] {
        assert_eq!(
            f.fetch(&format!("{root}/{denied}"), &f.main).await.0,
            StatusCode::FORBIDDEN
        );
    }
    let css = format!("{root}/theme.css");
    assert_eq!(f.fetch(&css, &f.main).await.0, StatusCode::OK);
    assert_eq!(f.fetch(&css, &f.second).await.0, StatusCode::FORBIDDEN);
    let scripts_only = Permissions {
        network: false,
        resources: false,
        ..Permissions::LOCAL
    };
    assert_eq!(f.owner.apply_local_access(1, scripts_only).unwrap(), 1);
    assert_eq!(f.fetch(&css, &f.main).await.0, StatusCode::FORBIDDEN);
    assert!(f.registry.lookup(&first.token).is_none());
    let narrowed = f.owner.snapshot(&f.main).unwrap().pop().unwrap();
    assert_eq!(narrowed.id, first.id);
    assert!(narrowed.generation > first.generation && narrowed.token != first.token);
    assert!(narrowed.allow_scripts && !narrowed.allow_network && !narrowed.allow_resources);
    let (_, body) = f.fetch(&narrowed.url, &f.main).await;
    assert!(body.contains("authorScript()") && body.contains("window.fetch = async"));
    assert!(
        !body.contains("https://preconnect.example") && !body.contains("http: https: ws: wss:")
    );
    let root = narrowed.url.rsplit_once('/').unwrap().0;
    assert_eq!(
        f.fetch(&format!("{root}/theme.css"), &f.main).await.0,
        StatusCode::FORBIDDEN
    );

    // A simultaneous grant and revocation must narrow the live document.
    let no_script = Permissions {
        scripts: false,
        ..Permissions::LOCAL
    };
    assert_eq!(f.owner.apply_local_access(2, no_script).unwrap(), 1);
    let inert = f.owner.snapshot(&f.main).unwrap().pop().unwrap();
    assert!(!inert.allow_scripts && !inert.allow_network && !inert.allow_resources);
    assert!(
        !f.fetch(&inert.url, &f.main)
            .await
            .1
            .contains("authorScript()")
    );
    assert!(f.owner.apply_local_access(1, Permissions::LOCAL).is_err());
    assert!(f.owner.apply_local_access(2, Permissions::LOCAL).is_err());
    let refreshed = f
        .owner
        .reload(&f.main, &inert.id, inert.generation)
        .unwrap();
    assert!(!refreshed.allow_scripts && refreshed.allow_network && refreshed.allow_resources);
    let response = f.fetch(&refreshed.url, &f.main).await.1;
    assert!(response.contains("http: https: ws: wss:"));
    assert!(response.contains("script-src 'nonce-"));
    assert!(!response.contains("https://cdn.example/app.js"));
    assert!(!response.contains("authorScript()"));
    assert!(response.contains("https://cdn.example/picture.png"));
}

#[test]
fn every_temporary_source_is_inert_and_legacy_revisions_cannot_reset_live_permissions() {
    let f = Fixture::new();
    f.owner.apply_local_access(1, Permissions::LOCAL).unwrap();
    let file = open_local(&f);
    f.owner.apply_offline_revision(9).unwrap();
    assert_eq!(f.owner.snapshot(&f.main).unwrap(), [file]);
    let state = f.owner.lifecycle();
    assert_eq!(
        state.permissions_for(LocalSource::Workspace),
        Permissions::OFFLINE
    );
    for source in [LocalSource::MailAttachment, LocalSource::RemoteTemp] {
        assert_eq!(state.permissions_for(source), Permissions::SINGLE);
    }
}
