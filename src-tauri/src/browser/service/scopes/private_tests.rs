use super::*;
use crate::browser::{preferences, store, tests::harness::Harness};
#[test]
fn private_windows_share_only_the_live_session_and_create_no_settings_history_or_journal() {
    let h = Harness::new();
    let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    assert!(rt.reserve_private("plugin-fixture").is_err());
    assert!(rt.reserve_private("browser-unregistered").is_err());
    rt.open_window(None, &h.db, &h.vault, "main", "ordinary", None, None, None)
        .unwrap();
    let ordinary = rt.service_for("main").unwrap();
    ordinary
        .settings(&h.db, |c| {
            store::add_bookmark(c, "Only ordinary", "https://regular.example/")?;
            Ok(())
        })
        .unwrap();
    let (a, priv_a) = rt.reserve_private("main").unwrap();
    let label = format!("browser-{a}");
    let mount = rt
        .open_window(None, &h.db, &h.vault, &label, "private-a", None, None, None)
        .unwrap();
    let binding = mount.binding.unwrap();
    assert_eq!(binding.context.kind, identity::BrowserContextKind::Private);
    assert_eq!(binding.context.identity_id, None);
    let (b, priv_b) = rt.reserve_private(&label).unwrap();
    let second = rt
        .open_window(
            None,
            &h.db,
            &h.vault,
            &format!("browser-{b}"),
            "private-b",
            None,
            None,
            None,
        )
        .unwrap()
        .binding
        .unwrap();
    assert!(Arc::ptr_eq(&priv_a, &priv_b));
    assert_ne!(binding.lease_id, second.lease_id);
    assert_eq!(binding.context, second.context);
    assert!(priv_a.identity_list().is_err());
    assert!(priv_a.lock().history.is_none());
    priv_a
        .settings(&h.db, |c| {
            assert!(store::list_bookmarks(c)?.is_empty());
            let mut p = preferences::read_preferences(c)?;
            p.search_template = "https://private.example/?q={query}".into();
            preferences::write_preferences(c, p.revision, &p)?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        priv_b
            .settings(&h.db, preferences::read_preferences)
            .unwrap()
            .search_template,
        "https://private.example/?q={query}"
    );
    assert_ne!(
        ordinary
            .settings(&h.db, preferences::read_preferences)
            .unwrap()
            .search_template,
        "https://private.example/?q={query}"
    );
    let root = priv_a.paths.browser_partition.as_ref().unwrap();
    assert!(!root.join("settings.sqlite").exists());
    assert!(!crate::browser::paths::browsing_db_path(&priv_a.paths).exists());
    assert!(!crate::browser::paths::key_path(&priv_a.paths).exists());
    assert!(
        !ordinary
            .identity_list()
            .unwrap()
            .identities
            .iter()
            .any(|s| s.id == binding.context.context_id)
    );
}
#[test]
fn sweeping_skips_live_sessions_preserves_user_files_and_only_removes_retired_scratch() {
    let h = Harness::new();
    let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    rt.open_window(None, &h.db, &h.vault, "main", "owner", None, None, None)
        .unwrap();
    let (_, service) = rt.reserve_private("main").unwrap();
    let root = service.paths.browser_partition.clone().unwrap();
    assert_eq!(private::sweep_abandoned(&h.paths).unwrap(), 0);
    let user = h.paths.data.join("saved-by-user");
    std::fs::write(&user, b"retained").unwrap();
    drop(service);
    drop(rt);
    let unknown = root.join("unowned");
    std::fs::write(&unknown, b"preserve").unwrap();
    assert!(private::sweep_abandoned(&h.paths).is_err());
    assert!(unknown.exists());
    let recovering = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    assert!(recovering.private_cleanup(false));
    assert!(
        recovering.private_cleanup(true),
        "unknown top-level files are not removed"
    );
    std::fs::remove_file(unknown).unwrap();
    assert!(!recovering.private_cleanup(true));
    assert!(!recovering.private_cleanup(false));
    assert_eq!(
        private::sweep_abandoned(&h.paths).unwrap(),
        0,
        "confirmed retry already removed the abandoned session"
    );
    assert!(!root.exists());
    assert_eq!(std::fs::read(user).unwrap(), b"retained");
}
#[test]
fn last_window_requires_a_fresh_exact_resource_confirmation_and_cancel_keeps_work() {
    let h = Harness::new();
    let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    rt.open_window(None, &h.db, &h.vault, "main", "owner", None, None, None)
        .unwrap();
    let (uuid, s) = rt.reserve_private("main").unwrap();
    let label = format!("browser-{uuid}");
    rt.open_window(None, &h.db, &h.vault, &label, "private", None, None, None)
        .unwrap();
    let d = s.ensure_download().unwrap();
    let offer = |n: &str| {
        let url = format!("https://fixture.example/{n}");
        d.create_offer(
            crate::browser::download::DownloadRequest {
                tab_id: "fixture-tab".into(),
                method: "GET".into(),
                url: url.clone(),
                suggested_name: n.into(),
                size: None,
                mime: Some("application/octet-stream".into()),
                etag: None,
                last_modified: None,
                digest_sha256: None,
                transport: DownloadTransport::ManagedGet,
                final_url: Some(url),
                status: Some(200),
                route_version: None,
                engine_transfer_id: None,
            },
            &label,
        )
        .unwrap()
        .expect("private offer")
    };
    offer("first.bin");
    let r = s.private_review(&label, None).unwrap();
    assert!(!r.approved);
    assert_eq!(r.pending, 1);
    assert!(s.commit_private_close(&mut s.lock(), &label).is_err());
    assert_eq!(d.snapshot().1.len(), 1);
    offer("another.bin");
    assert!(s.private_review(&label, r.token.as_deref()).is_err());
    let (other, _) = rt.reserve_private(&label).unwrap();
    assert!(s.private_review(&label, None).unwrap().approved);
    assert!(rt.release_private_window(&format!("browser-{other}")));
    let r = s.private_review(&label, None).unwrap();
    assert_eq!(r.pending, 2);
    assert!(
        s.private_review(&label, r.token.as_deref())
            .unwrap()
            .approved
    );
    let root = s.paths.browser_partition.clone().unwrap();
    s.commit_private_close(&mut s.lock(), &label).unwrap();
    rt.forget_window(&label);
    assert!(!root.exists());
    assert!(ordinary_still_available(&rt));
}
fn ordinary_still_available(rt: &BrowserRuntime) -> bool {
    rt.service_for("main")
        .is_ok_and(|s| !s.paths.private_browser() && s.identity_list().is_ok())
}
