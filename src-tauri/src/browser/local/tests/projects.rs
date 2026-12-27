use super::{Fixture, GENERATION, OWNER, get, token_prefix};
use crate::{
    browser::local::{LocalService, project::Authority},
    runtime::paths::ProfilePaths,
};
use std::fs;
use tauri::http::StatusCode;
fn folder() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("taomni-reviewed-project-")
        .tempdir()
        .unwrap()
}
fn open(l: &LocalService, file: &std::path::Path, id: &str) -> crate::browser::local::LocalOpened {
    let g = l
        .grant(
            file.to_str().unwrap(),
            "local",
            None,
            OWNER,
            GENERATION,
            None,
        )
        .unwrap();
    l.open(
        id,
        OWNER,
        l.consume_grant(&g.grant_id, OWNER).unwrap(),
        false,
        true,
        "none",
        None,
    )
    .unwrap()
}
#[test]
fn only_reviewed_physical_projects_expand_a_live_document_and_revoke_rotates_the_token() {
    let f = Fixture::new();
    let p = folder();
    let paths = ProfilePaths::isolated(f.dir());
    let local = &f.service;
    fs::create_dir(p.path().join("pages")).unwrap();
    let file = p.path().join("pages/report.html");
    fs::write(&file, "<p>Report</p>").unwrap();
    fs::write(p.path().join("chart-data.txt"), "a chart").unwrap();
    let initial = open(local, &file, "report");
    let a = Authority::pick(&paths, p.path(), false).unwrap();
    let id = a.row().id;
    assert!(
        local
            .add_project(OWNER, Some(("report", "old token")), a.clone())
            .is_err()
    );
    assert!(
        local
            .add_project(
                "browser-unrelated",
                Some(("report", &initial.preview.token)),
                a.clone()
            )
            .is_err()
    );
    let next = local
        .add_project(OWNER, Some(("report", &initial.preview.token)), a)
        .unwrap()
        .unwrap();
    assert!(next.preview.url.ends_with("/pages/report.html"));
    assert_eq!(next.name, "report.html");
    assert!(!next.allow_network);
    assert_eq!(
        get(&initial.preview.url, OWNER).status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(get(&next.preview.url, OWNER).status(), StatusCode::OK);
    let root = next.preview.url.strip_suffix("pages/report.html").unwrap();
    assert_eq!(
        get(&format!("{root}chart-data.txt"), OWNER).body(),
        b"a chart"
    );
    let unrelated = folder();
    let b = Authority::pick(&paths, unrelated.path(), false).unwrap();
    assert!(
        local
            .add_project(OWNER, Some(("report", &next.preview.token)), b)
            .is_err()
    );
    assert!(
        local
            .remove_projects(|r| r.since > u64::MAX - 1)
            .unwrap()
            .is_empty()
    );
    assert_eq!(local.project_rows().unwrap().len(), 1);
    let revoked = local.remove_projects(|r| r.id == id).unwrap();
    assert_eq!(revoked.len(), 1);
    assert!(revoked[0].preview.project.is_none());
    assert!(!revoked[0].allow_network);
    assert_eq!(
        get(&next.preview.url, OWNER).status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(get(&revoked[0].preview.url, OWNER).status(), StatusCode::OK);
    assert!(local.project_rows().unwrap().is_empty());
    let reopened = open(local, &file, "other");
    assert!(reopened.preview.project.is_none());
    assert_eq!(
        get(
            &format!("{}/chart-data.txt", token_prefix(&reopened.preview.url)),
            OWNER
        )
        .status(),
        StatusCode::FORBIDDEN
    );
}
#[test]
fn remembered_project_reopens_only_under_the_same_identity_and_directory_object() {
    let p = folder();
    let profile = folder();
    let paths = ProfilePaths::isolated(profile.path());
    let local = LocalService::new(paths.clone());
    let dir = p.path().join("project");
    fs::create_dir(&dir).unwrap();
    let file = dir.join("index.html");
    fs::write(&file, "report").unwrap();
    let a = Authority::pick(&paths, &dir, true).unwrap();
    let id = a.row().id;
    local.add_project(OWNER, None, a).unwrap();
    let fresh = LocalService::new(paths.clone());
    let opened = open(&fresh, &file, "first");
    assert_eq!(opened.preview.project.unwrap().id, id);
    let separate = folder();
    let isolated = LocalService::new(ProfilePaths::isolated(separate.path()));
    assert!(
        open(&isolated, &file, "same-name")
            .preview
            .project
            .is_none()
    );
    fresh.close_tab("first", OWNER).unwrap();
    // On Windows an independent local preview pins its actual directory
    // until that owner closes. Preserve that protection and only then test
    // the remembered project's replacement-object rejection.
    #[cfg(windows)]
    {
        assert!(fs::rename(&dir, p.path().join("retired")).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"report");
    }
    isolated.close_tab("same-name", OWNER).unwrap();
    fs::rename(&dir, p.path().join("retired")).unwrap();
    fs::create_dir(&dir).unwrap();
    fs::write(&file, "replacement").unwrap();
    assert!(open(&fresh, &file, "new-version").preview.project.is_none());
    fresh.remove_projects(|row| row.id == id).unwrap();
    assert!(local.project_rows().unwrap().is_empty());
}
#[test]
fn picker_rejects_app_data_and_volume_roots_and_never_persists_private_projects() {
    let p = folder();
    let paths = ProfilePaths::isolated(p.path());
    let project = folder();
    assert!(Authority::pick(&paths, p.path(), true).is_err());
    assert!(Authority::pick(&paths, project.path().ancestors().last().unwrap(), false).is_err());
    let mut private = paths.clone();
    private.browser_partition = Some(paths.data.join("browser/private-sessions/volatile"));
    assert!(Authority::pick(&private, project.path(), true).is_err());
    assert!(Authority::pick(&private, project.path(), false).is_ok());
    #[cfg(unix)]
    {
        let alias = project.path().join("alias");
        std::os::unix::fs::symlink(p.path(), &alias).unwrap();
        assert!(Authority::pick(&private, &alias, false).is_err())
    }
}
