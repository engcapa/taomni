//! Trusted OS consent for the registered Mail read-only attachment bridge.
//! Detached modules cannot authorize, list or revoke browser permissions.
use super::*;
use crate::browser::service::scopes::module_access::{MailActor, ModuleRow, Review, mail_actor};
use taomni_browser_routing::module_grants::{Duration, Extent, Key};
use tauri_plugin_dialog::{
    DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};

fn actor(
    app: &AppHandle,
    window: &WebviewWindow,
    state: &AppState,
    caller: &str,
) -> Result<MailActor, BrowserError> {
    if link_caller(app, window)? != caller {
        return Err(stale("module-caller"));
    }
    mail_actor(caller, state.plugins.get("mail").as_ref())
}
/// Every close/cancel path denies. The initial default opens scope options;
/// it is not an implicit persistent or cross-identity authorization.
fn approval(w: &WebviewWindow, q: &Review, zh: bool) -> Option<(Duration, Extent)> {
    let explain = if zh {
        format!(
            "Mail（taomni-plugin-mail）请求在“{}”中打开已登记的只读 HTML 附件。此权限不能读取其他文件。",
            q.identity_name
        )
    } else {
        format!(
            "Mail (taomni-plugin-mail) wants to open its registered, read-only HTML attachment in “{}”. This permission cannot read other files.",
            q.identity_name
        )
    };
    let two = |message: &str, first: &str, second: &str| {
        let result = w
            .dialog()
            .message(message)
            .parent(w)
            .kind(MessageDialogKind::Info)
            .title(if zh {
                "浏览器模块权限"
            } else {
                "Browser module permission"
            })
            .buttons(MessageDialogButtons::YesNoCancelCustom(
                first.into(),
                second.into(),
                if zh { "拒绝".into() } else { "Deny".into() },
            ))
            .blocking_show_with_result();
        match result {
            MessageDialogResult::Yes => Some(0),
            MessageDialogResult::No => Some(1),
            MessageDialogResult::Custom(s) if s == first => Some(0),
            MessageDialogResult::Custom(s) if s == second => Some(1),
            _ => None,
        }
    };
    if two(
        &explain,
        if zh {
            "选择授权范围…"
        } else {
            "Choose scope…"
        },
        if zh { "仅本次" } else { "Allow once" },
    )? == 1
    {
        return Some((Duration::Once, Extent::Current));
    }
    let extent = if q.existing == 1 {
        Extent::Current
    } else {
        let m = if zh {
            format!(
                "授权仅限当前“{}”，还是现在已有的 {} 个普通身份？以后新建身份不会获得权限。",
                q.identity_name, q.existing
            )
        } else {
            format!(
                "Allow in “{}” only, or in the {} ordinary identities that exist now? New identities will not inherit this permission.",
                q.identity_name, q.existing
            )
        };
        match two(
            &m,
            if zh {
                "仅当前身份"
            } else {
                "Current identity only"
            },
            if zh {
                "现有普通身份"
            } else {
                "Existing ordinary identities"
            },
        )? {
            0 => Extent::Current,
            _ => Extent::Existing,
        }
    };
    let m = if zh {
        "关闭应用时失效，还是一直保留直到撤销？可在浏览器身份菜单撤销。"
    } else {
        "Allow for this app session or until revoked? You can revoke access in the browser identity menu."
    };
    let duration = match two(
        m,
        if zh { "仅此会话" } else { "This session" },
        if zh { "一直允许" } else { "Until revoked" },
    )? {
        0 => Duration::Session,
        _ => Duration::Persistent,
    };
    Some((duration, extent))
}
pub(super) fn approved_mail(
    app: &AppHandle,
    window: &WebviewWindow,
    state: &AppState,
    caller: &str,
    path: &str,
    id: Option<&str>,
    language: Option<&str>,
) -> Result<BrowserLocalGrant, BrowserError> {
    let id = id
        .filter(|v| !v.is_empty())
        .ok_or_else(|| policy("module-request-id"))?;
    let rt = &state.core.browser;
    let actor_before = actor(app, window, state, caller)?;
    let q = rt.begin_mail(caller, &actor_before, path, id)?;
    let result = (|| {
        let choice = if q.needed {
            Some(approval(window, &q, language == Some("zh")).ok_or_else(|| {
                BrowserError::new(ErrorCode::Cancelled, false).detail("module-grant-denied")
            })?)
        } else {
            None
        };
        rt.sync_generation();
        let current = actor(app, window, state, caller)?;
        rt.deliver_mail(caller, &current, path, id, &q, choice)
    })();
    if result.is_err() {
        rt.cancel_mail(&q.token);
    }
    result
}
#[tauri::command]
pub async fn browser_module_grants(
    app: AppHandle,
    window: WebviewWindow,
    revoke: Option<Key>,
) -> Result<Vec<ModuleRow>, BrowserError> {
    if !main_shell_allowed(&app, &window) {
        return Err(policy("main-only"));
    }
    run(app, move |app, state| {
        if !main_shell_allowed(app, &window) {
            return Err(policy("main-only"));
        }
        let rt = &state.core.browser;
        rt.sync_generation();
        rt.module_grants("main", revoke.as_ref())
    })
    .await
}
