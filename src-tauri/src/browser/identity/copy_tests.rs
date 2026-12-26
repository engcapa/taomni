use super::*;
use crate::browser::{
    model::*, preferences, service::BrowserRuntime, store, tests::harness::Harness,
};
#[test]
fn selected_settings_are_independent_and_never_copy_credential_or_grant_state() {
    let h = Harness::new();
    let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    rt.open_window(None, &h.db, &h.vault, "main", "copies", None, None, None)
        .unwrap();
    let a = rt.service_for("main").unwrap();
    let dir = a.identity_list().unwrap();
    a.settings(&h.db, |db| {
        let mut p = preferences::read_preferences(db)?;
        p.search_template = "https://search.example/?q={query}".into();
        p.network.mode = "custom".into();
        p.network.custom.username = "fixture-user".into();
        p.network.custom.password_ref = "vault:fixture-only".into();
        p.local_html.network_policy = "ask".into();
        p.local_html.scripts = false;
        preferences::write_preferences(db, p.revision, &p)?;
        store::add_bookmark(db, "Book", "https://public.example/")?;
        copy::set_display_completed(db, false)
    })
    .unwrap();
    let created = rt
        .apply_directory(
            None,
            "main",
            "copied",
            dir.revision,
            IdentityAction::CreateFromCurrent {
                name: "Independent".into(),
                copy: IdentityCopySelection {
                    search: true,
                    proxy: true,
                    html: false,
                    downloads: true,
                    bookmarks: true,
                },
            },
        )
        .unwrap();
    let new_id = &created
        .directory
        .identities
        .iter()
        .find(|x| x.name == "Independent")
        .unwrap()
        .id;
    let activation = rt
        .activate(
            None,
            &h.db,
            &h.vault,
            "main",
            "select-copy",
            new_id,
            "copies",
        )
        .unwrap();
    assert!(activation.snapshot.downloads.is_empty());
    let b = rt.service_for("main").unwrap();
    b.settings(&h.db, |db| {
        let p = preferences::read_preferences(db)?;
        assert_eq!(p.search_template, "https://search.example/?q={query}");
        assert_eq!(p.network.mode, "custom");
        assert!(p.network.custom.session_id.is_empty());
        assert!(p.network.custom.password_ref.is_empty());
        assert!(p.network.custom.username.is_empty());
        assert_eq!(p.network.custom.mode, "session");
        assert_eq!(p.local_html, LocalHtmlPreferences::default());
        assert!(!copy::display_completed(db)?);
        let marks = store::list_bookmarks(db)?;
        assert_eq!(marks.len(), 1);
        store::remove_bookmark(db, &marks[0].id)?;
        copy::set_display_completed(db, true)
    })
    .unwrap();
    a.settings(&h.db, |db| {
        assert_eq!(store::list_bookmarks(db)?.len(), 1);
        assert!(!copy::display_completed(db)?);
        Ok(())
    })
    .unwrap();
}
