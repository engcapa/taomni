//! Only the native main shell can review and manage a signed Mail delivery.
//! The renderer may choose the language. It cannot submit an approval.
use super::{
    AppHandle, AppState, Failure, Lease, Manager, Owner, Reply, Request, Version, WebviewWindow,
    denied, window,
};
use crate::{
    viewer::local_html::owner::mail::{Allow, MailRequest},
    windowing::origin::main_shell_allowed,
};
use serde::Deserialize;
use tauri_plugin_dialog::{
    DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Language {
    En,
    Zh,
}

#[derive(Clone, Copy)]
struct Prompt {
    title: &'static str,
    message: &'static str,
    first: &'static str,
    second: &'static str,
    deny: &'static str,
}

impl Language {
    fn request(self) -> Prompt {
        match self {
            Self::En => Prompt {
                title: "Mail attachment permission",
                message: "Allow Mail (taomni-plugin-mail) to preview its HTML attachments in this app profile? Previews are read-only, offline and cannot run scripts. This permission does not grant access to other files.",
                first: "Choose duration…",
                second: "Allow once",
                deny: "Deny",
            },
            Self::Zh => Prompt {
                title: "Mail 附件权限",
                message: "允许 Mail（taomni-plugin-mail）在当前应用配置中预览其 HTML 附件吗？预览仅供离线只读查看，不能执行脚本。此权限不允许读取其他文件。",
                first: "选择授权期限…",
                second: "仅本次",
                deny: "拒绝",
            },
        }
    }

    fn duration(self) -> Prompt {
        match self {
            Self::En => Prompt {
                message: "How long may Mail preview HTML attachments in this app profile? Revoke access and close these previews in Settings under File opening.",
                first: "This session",
                second: "Until revoked",
                ..self.request()
            },
            Self::Zh => Prompt {
                message: "允许 Mail 在当前应用配置中预览 HTML 附件多久？可在设置的文件打开选项中撤销权限并关闭这些预览。",
                first: "仅此会话",
                second: "直到撤销",
                ..self.request()
            },
        }
    }
}

fn choose(
    language: Language,
    current: impl Fn() -> bool,
    mut show: impl FnMut(Prompt) -> MessageDialogResult,
) -> Option<Allow> {
    // A plain Yes/No from a system that dropped the custom captions would
    // not express a duration. Do not infer consent from generic results.
    let mut second = |prompt: Prompt| {
        if !current() {
            return None;
        }
        match show(prompt) {
            MessageDialogResult::Custom(s) if s == prompt.first => Some(false),
            MessageDialogResult::Custom(s) if s == prompt.second => Some(true),
            _ => None,
        }
    };
    if second(language.request())? {
        Some(Allow::Once)
    } else if second(language.duration())? {
        Some(Allow::Persistent)
    } else {
        Some(Allow::Session)
    }
}

fn show(window: &WebviewWindow, prompt: Prompt) -> MessageDialogResult {
    window
        .dialog()
        .message(prompt.message)
        .parent(window)
        .kind(MessageDialogKind::Info)
        .title(prompt.title)
        .buttons(MessageDialogButtons::YesNoCancelCustom(
            prompt.first.into(),
            prompt.second.into(),
            prompt.deny.into(),
        ))
        .blocking_show_with_result()
}

pub(super) fn operation(
    app: &AppHandle,
    window: &WebviewWindow,
    owner: &Owner,
    request: Request,
) -> Result<Reply, Failure> {
    let state = app.state::<AppState>();
    let data = &state.core.paths.data;
    let lease = |instance| Lease {
        label: window.label().to_owned(),
        instance,
    };
    if let Request::ReopenMail {
        instance,
        id,
        generation,
    } = request
    {
        // Return-to-main is an explicit handoff too. The common window gate
        // authenticates the main shell or a registered detached receiver.
        if !window::allowed(app, window, owner) {
            return Err(denied("transfer-target"));
        }
        return Ok(Reply::Reloaded(owner.reopen_mail(
            &lease(instance),
            &Version { id, generation },
            &state.plugins,
        )?));
    }
    let current = || app.get_webview_window("main").is_some() && main_shell_allowed(app, window);
    if !current() {
        return Err(denied("mail-permission-main"));
    }
    Ok(match request {
        Request::ReviewMail {
            instance,
            path,
            request_id,
            language,
        } => Reply::Granted(owner.mail_grant(
            data,
            &state.plugins,
            MailRequest {
                target: &lease(instance),
                caller: window.label(),
                path: &path,
                request_id: &request_id,
            },
            current,
            |can_prompt| choose(language, can_prompt, |prompt| show(window, prompt)),
        )?),
        Request::MailPermission { instance } => {
            Reply::MailPermission(owner.mail_permission(data, &lease(instance))?)
        }
        Request::RevokeMail { instance, revision } => {
            owner.revoke_mail(data, &lease(instance), &revision)?;
            Reply::Closed
        }
        _ => return Err(denied("invalid-operation")),
    })
}

#[cfg(test)]
mod tests;
