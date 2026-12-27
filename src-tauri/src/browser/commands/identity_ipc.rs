//! Regular identity and scoped access-decision IPC. Caller checks are shared with the browser command router.
use super::*;
#[tauri::command]
pub async fn browser_identity_list(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<IdentityDirectorySnapshot, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    run(app, move |_app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        runtime.service_for(&label)?.identity_list()
    })
    .await
}

#[tauri::command]
pub async fn browser_identity_apply(
    app: AppHandle,
    window: WebviewWindow,
    request_id: String,
    expected_revision: u64,
    action: IdentityAction,
    impact_token: Option<String>,
) -> Result<IdentityApplyResult, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    run(app, move |app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        runtime.apply_authorized(
            Some(app),
            &label,
            &request_id,
            expected_revision,
            action,
            impact_token.as_deref(),
        )
    })
    .await
}

#[tauri::command]
pub async fn browser_identity_activate(
    app: AppHandle,
    window: WebviewWindow,
    request_id: String,
    identity_id: String,
    mount_id: String,
) -> Result<IdentityActivateResult, BrowserError> {
    let label = browser_mount_window(&app, &window)?;
    run(app, move |app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        with_db(state, |db| {
            runtime.activate(
                Some(app),
                db,
                &state.core.vault,
                &label,
                &request_id,
                &identity_id,
                &mount_id,
            )
        })
    })
    .await
}

#[tauri::command]
pub async fn browser_decision_resolve(
    app: AppHandle,
    window: WebviewWindow,
    request_id: String,
    choice: DecisionChoice,
    scope: Option<DecisionScope>,
) -> Result<DecisionResolveResult, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    run(app, move |_app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        let service = runtime.service_for(&label)?;
        service.decision_resolve(&label, &request_id, choice, scope)
    })
    .await
}

#[tauri::command]
pub async fn browser_identity_impact(
    app: AppHandle,
    window: WebviewWindow,
    identity_id: String,
    operation: String,
) -> Result<crate::browser::service::IdentityImpact, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    run(app, move |_, s| {
        s.core.browser.sync_generation();
        s.core.browser.impact(&label, &identity_id, &operation)
    })
    .await
}
#[tauri::command]
pub async fn browser_identity_cleanup(
    app: AppHandle,
    window: WebviewWindow,
    identity_id: String,
) -> Result<IdentityDirectorySnapshot, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    run(app, move |app, s| {
        s.core.browser.sync_generation();
        s.core
            .browser
            .retry_cleanup(Some(app), &label, &identity_id)
    })
    .await
}
#[tauri::command]
pub async fn browser_identity_draft(
    app: AppHandle,
    window: WebviewWindow,
    lease_id: String,
    epoch: u64,
    tab_id: String,
    present: bool,
) -> Result<(), BrowserError> {
    let label = browser_mount_window(&app, &window)?;
    run(app, move |_, s| {
        let service = s.core.browser.service_for(&label)?;
        let mut i = service.lock();
        if !i
            .session
            .active_lease_for(&label)
            .filter(|l| l.lease_id == lease_id && l.epoch == epoch && epoch == i.session.epoch)
            .and_then(|l| i.session.group(&l.group_id))
            .is_some_and(|g| g.tabs.iter().any(|t| t.id == tab_id))
        {
            return Err(stale("tab"));
        }
        if present {
            i.address_drafts.insert(tab_id);
        } else {
            i.address_drafts.remove(&tab_id);
        }
        Ok(())
    })
    .await
}
#[tauri::command]
pub async fn browser_identity_reopen(
    app: AppHandle,
    window: WebviewWindow,
    lease_id: String,
    epoch: u64,
    tab_id: String,
    identity_id: String,
    request_id: String,
) -> Result<BrowserOpenResult, BrowserError> {
    let label = browser_mount_window(&app, &window)?;
    run(app, move |app, s| {
        s.core.browser.sync_generation();
        with_db(s, |db| {
            s.core.browser.reopen_tab(
                Some(app),
                db,
                &s.core.vault,
                &label,
                &lease_id,
                epoch,
                &tab_id,
                &identity_id,
                &request_id,
            )
        })
    })
    .await
}
#[tauri::command]
pub async fn browser_route_choices(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<Vec<crate::browser::service::RouteChoice>, BrowserError> {
    if !main_shell_allowed(&app, &window) {
        return Err(policy("identity-choice-owner"));
    }
    run(app, move |_, s| {
        s.core.browser.sync_generation();
        Ok(s.core.browser.route_choices())
    })
    .await
}
#[tauri::command]
pub async fn browser_route_answer(
    app: AppHandle,
    window: WebviewWindow,
    token: String,
    identity_id: Option<String>,
) -> Result<Option<BrowserOpenResult>, BrowserError> {
    if !main_shell_allowed(&app, &window) {
        return Err(policy("identity-choice-owner"));
    }
    run(app, move |app, s| {
        s.core.browser.sync_generation();
        with_db(s, |db| {
            s.core.browser.answer_route(
                Some(app),
                db,
                &s.core.vault,
                &token,
                identity_id.as_deref(),
            )
        })
    })
    .await
}

#[tauri::command]
pub async fn browser_identity_download_display(
    app: AppHandle,
    window: WebviewWindow,
    lease_id: String,
    epoch: u64,
    show_completed: Option<bool>,
) -> Result<bool, BrowserError> {
    let label = browser_mount_window(&app, &window)?;
    run(app, move |_, s| {
        s.core.browser.sync_generation();
        let svc = s.core.browser.service_for(&label)?;
        with_db(s, |db| {
            let i = svc.lock();
            if !i.session.active_lease_for(&label).is_some_and(|l| {
                l.lease_id == lease_id && l.epoch == epoch && i.session.epoch == epoch
            }) {
                return Err(stale("lease"));
            }
            svc.settings(db, |conn| {
                if let Some(v) = show_completed {
                    crate::browser::identity::copy::set_display_completed(conn, v)?;
                }
                crate::browser::identity::copy::display_completed(conn)
            })
        })
    })
    .await
}

#[tauri::command]
pub async fn browser_identity_startup(
    app: AppHandle,
    window: WebviewWindow,
    lease_id: String,
    epoch: u64,
    dismiss: Option<bool>,
) -> Result<String, BrowserError> {
    if !main_shell_allowed(&app, &window) {
        return Err(policy("startup-main-only"));
    }
    run(app, move |app, s| {
        s.core.browser.sync_generation();
        with_db(s, |db| {
            s.core.browser.run_startup(
                Some(app),
                db,
                &s.core.vault,
                &lease_id,
                epoch,
                dismiss.unwrap_or(false),
            )
        })
    })
    .await
}

#[tauri::command]
pub async fn browser_private_open(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<(), BrowserError> {
    let label = browser_mount_window(&app, &window)?;
    run(app, move |app, state| {
        let rt = &state.core.browser;
        rt.sync_generation();
        let (uuid, _) = rt.reserve_private(&label)?;
        if let Err(e) = crate::browser::windowing::create_private_window(app, &uuid) {
            rt.forget_window(&format!("browser-{uuid}"));
            return Err(e);
        }
        Ok(())
    })
    .await
}
#[tauri::command]
pub async fn browser_private_review(
    app: AppHandle,
    window: WebviewWindow,
    token: Option<String>,
) -> Result<crate::browser::service::PrivateReview, BrowserError> {
    let label = browser_mount_window(&app, &window)?;
    run(app, move |_, state| {
        let rt = &state.core.browser;
        rt.sync_generation();
        rt.service_for(&label)?
            .private_review(&label, token.as_deref())
    })
    .await
}

#[tauri::command]
pub async fn browser_private_cleanup_status(
    app: AppHandle,
    window: WebviewWindow,
    retry: bool,
) -> Result<bool, BrowserError> {
    let label = browser_mount_window(&app, &window)?;
    if label != crate::browser::session::MAIN_WINDOW {
        return Err(policy("main-only"));
    }
    run(app, move |_, state| {
        let rt = &state.core.browser;
        rt.sync_generation();
        Ok(rt.private_cleanup(retry))
    })
    .await
}
