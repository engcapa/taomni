use super::*;
use crate::browser::tests::harness::Harness;
fn opened() -> (Harness, BrowserRuntime) {
    let h = Harness::new();
    let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    rt.open_window(
        None,
        &h.db,
        &h.vault,
        MAIN_WINDOW,
        "exit-main",
        None,
        None,
        None,
    )
    .unwrap();
    (h, rt)
}
fn second(h: &Harness, rt: &BrowserRuntime) -> Arc<BrowserService> {
    let s = rt.service_for(MAIN_WINDOW).unwrap();
    let dir = s.identity_list().unwrap();
    let next = rt
        .apply_directory(
            None,
            MAIN_WINDOW,
            "create-exit-test",
            dir.revision,
            identity::IdentityAction::Create {
                name: "Second".into(),
                avatar_ref: None,
                color: None,
            },
        )
        .unwrap();
    let id = &next
        .directory
        .identities
        .iter()
        .find(|i| i.name == "Second")
        .unwrap()
        .id;
    rt.activate(
        None,
        &h.db,
        &h.vault,
        MAIN_WINDOW,
        "activate-exit-test",
        id,
        "exit-main", // Only the currently mounted caller can switch identities.
    )
    .unwrap();
    s
}
#[test]
fn every_ordinary_actor_must_be_current_before_any_guard_is_released() {
    let (h, rt) = opened();
    let hidden = second(&h, &rt);
    let main = rt.service_for(MAIN_WINDOW).unwrap();
    assert!(!Arc::ptr_eq(&hidden, &main));
    let q = rt.exit_prepare(None, &[]).unwrap().result.unwrap();
    let id = q["operationId"].as_str().unwrap();
    assert!(hidden.freeze_exit_batch(id).is_some());
    assert!(main.freeze_exit_batch(id).is_some());
    hidden.lock().session.bump();
    assert!(rt.exit_commit(id, &[], &[]).is_err());
    for s in [&hidden, &main] {
        assert!(s.freeze_exit_batch(id).is_none());
        assert!(s.lock().exit_finalize.is_none());
    }
    let p = rt.exit_prepare(None, &[]).unwrap().result.unwrap();
    let id = p["operationId"].as_str().unwrap();
    assert_eq!(
        rt.exit_commit(id, &[], &[]).unwrap().result.unwrap()["mode"],
        "confirmed"
    );
    assert!(
        main.lock()
            .exit_finalize
            .as_ref()
            .unwrap()
            .windows
            .contains(&MAIN_WINDOW.to_string())
    );
    assert!(
        !hidden
            .lock()
            .exit_finalize
            .as_ref()
            .unwrap()
            .windows
            .contains(&MAIN_WINDOW.to_string())
    );
    rt.exit_cancel(MAIN_WINDOW, id).unwrap();
    for s in [&hidden, &main] {
        assert!(s.lock().exit_finalize.is_none());
    }
}
#[test]
fn private_child_votes_but_its_content_is_not_disclosed_to_main_or_another_window() {
    let (h, rt) = opened();
    let (window, s) = rt.reserve_private(MAIN_WINDOW).unwrap();
    let w = format!("browser-{window}");
    rt.open_window(None, &h.db, &h.vault, &w, "incognito", None, None, None)
        .unwrap();
    {
        let mut i = s.lock();
        let g = i.session.group_for_window_mut(&w).unwrap();
        let t = g.tabs.first_mut().unwrap();
        t.title = "fixture private title".into();
        t.committed_url = Some("https://private.example/fixture".into());
        t.phase = TabPhase::Ready;
    }
    assert_eq!(
        rt.ensure_unguarded_safe().unwrap_err(),
        "browser-exit-approval-required"
    );
    let q = rt.exit_prepare(None, &[]).unwrap().result.unwrap();
    let id = q["operationId"].as_str().unwrap();
    assert!(!q.to_string().contains("fixture private title"));
    assert!(!q.to_string().contains("private.example"));
    let wrow = q["exitWindows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["window"] == w)
        .unwrap();
    assert_eq!(wrow["status"], "pending");
    assert_eq!(wrow["tabIds"], json!([]));
    assert!(rt.exit_cancel("browser-unrelated", id).is_err());
    let pending = rt.exit_commit(id, &[], &[]).unwrap().result.unwrap();
    assert_eq!(pending["mode"], "exit-pending");
    assert!(
        rt.service_for(MAIN_WINDOW)
            .unwrap()
            .lock()
            .exit_finalize
            .is_none()
    );
    rt.exit_cancel(&w, id).unwrap();
    assert!(s.freeze_exit_batch(id).is_none());
    assert!(rt.exit_commit(id, &[], &[]).is_err());
}
#[test]
fn new_private_actor_invalidates_old_operation_and_does_not_receive_old_receipts() {
    let (h, rt) = opened();
    let p = rt.exit_prepare(None, &[]).unwrap().result.unwrap();
    let id = p["operationId"].as_str().unwrap();
    let (w, s) = rt.reserve_private(MAIN_WINDOW).unwrap();
    rt.open_window(
        None,
        &h.db,
        &h.vault,
        &format!("browser-{w}"),
        "private",
        None,
        None,
        None,
    )
    .unwrap();
    assert!(rt.exit_commit(id, &[], &[]).is_err());
    assert!(s.lock().exit_finalize.is_none());
    assert!(
        rt.service_for(MAIN_WINDOW)
            .unwrap()
            .freeze_exit_batch(id)
            .is_none()
    );
}

#[test]
fn confirmed_profile_teardown_releases_only_private_scratch() {
    let (h, rt) = opened();
    let (w, s) = rt.reserve_private(MAIN_WINDOW).unwrap();
    let root = s.paths.browser_partition.clone().unwrap();
    rt.open_window(
        None,
        &h.db,
        &h.vault,
        &format!("browser-{w}"),
        "private",
        None,
        None,
        None,
    )
    .unwrap();
    let path = h.paths.data.join("user-export.txt");
    std::fs::write(&path, b"kept").unwrap();
    rt.finalize_private_windows();
    assert!(!root.exists());
    assert_eq!(std::fs::read(path).unwrap(), b"kept");
    assert!(rt.service_for(MAIN_WINDOW).is_ok());
}
