//! Native, parented prompts. The proposal and language are the only inputs.
//! The WebView never sees a decision token or the return value of a button.
use super::{
    DENIED, WebviewWindow,
    launch::{Active, Pending},
};
use serde::Deserialize;
use std::{
    sync::mpsc::{self, Sender},
    time::Duration,
};
use taomni_browser_routing::launch::{Mode, Proposal, RouteKind};

#[derive(Default, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Language {
    Zh,
    #[default]
    En,
}

#[derive(Clone, Copy, PartialEq)]
enum Answer {
    Cancel,
    Normal,
    Diagnostic,
}

struct Question {
    title: &'static str,
    body: String,
    buttons: Vec<(Answer, &'static str)>,
}

fn question(proposal: &Proposal, language: Language, final_step: bool) -> Question {
    let t = |en, zh| {
        if matches!(language, Language::Zh) {
            zh
        } else {
            en
        }
    };
    let route = match proposal.route {
        RouteKind::NativeDirect => t("Direct", "直连"),
        RouteKind::NativeProxy => t("Fixed proxy", "固定代理"),
        RouteKind::AuthenticatedRelay => t("Authenticated proxy", "认证代理"),
        RouteKind::Blocked => t("Blocked", "已阻止"),
    };
    let mut buttons = vec![(Answer::Cancel, t("Cancel", "取消"))];
    let mut body = if final_step {
        t("Disable the Chromium sandbox just this once? A browser exploit could read or change local files. Temporary data does not provide system isolation. Use only for trusted content. A new blank window will open. Its temporary data will be cleaned up after exit. Physical erasure is not guaranteed.",
          "仅本次关闭 Chromium 沙箱？网页一旦利用浏览器漏洞，可能读取或修改本机文件。临时资料无法提供系统级隔离。仅用于可信内容诊断。将打开新的空白窗口，关闭后清理临时资料。不保证物理擦除。").to_string()
    } else {
        buttons.push((Answer::Normal, t("Start with sandbox", "使用沙箱启动")));
        let name = if proposal.identity_name.is_empty() {
            t("Private", "无痕")
        } else {
            &proposal.identity_name
        };
        format!(
            "{}  \u{2068}{}\u{2069}\n{}",
            t("Identity", "身份"),
            name,
            t(
                "Choose how to start this engine. Diagnostics always opens a new blank window.",
                "请选择本次启动方式。诊断将另开空白窗口。"
            )
        )
    };
    body.push_str(&format!("\n\n{}  {}\n{}",t("Web route","网页出口"),route,
        t("WebRTC may connect outside this route and expose your public IP to peers. A failed web proxy will not retry directly.",
          "实时通信可能使用网页代理以外的网络接口，向对端暴露出口 IP。网页代理失败不会回退直连。")));
    if proposal.permits(Mode::Diagnostic) {
        buttons.push((
            Answer::Diagnostic,
            if final_step {
                t("Disable sandbox for this session", "仅本次关闭沙箱")
            } else {
                t("Start unsandboxed diagnostics", "启动无沙箱诊断")
            },
        ));
    } else {
        body.push_str(if proposal.route == RouteKind::AuthenticatedRelay {
            t(
                "\nDiagnostics cannot use a proxy requiring credentials.",
                "\n诊断不能使用需要凭据的代理。",
            )
        } else {
            t(
                "\nThis installation cannot verify an unsandboxed diagnostic session.",
                "\n当前安装无法核验无沙箱诊断。",
            )
        });
    }
    Question {
        title: if final_step {
            t("Confirm unsandboxed diagnostics", "确认无沙箱诊断")
        } else {
            t("Start Tao Browser", "启动 Tao Browser")
        },
        body,
        buttons,
    }
}

fn ask(
    window: &WebviewWindow,
    question: Question,
    pending: &Pending,
) -> Result<Answer, &'static str> {
    if !pending.current()
        || !window.is_visible().unwrap_or(false)
        || !window.is_focused().unwrap_or(false)
    {
        return Ok(Answer::Cancel);
    }
    let (sender, receiver) = mpsc::channel();
    let active = pending.0.clone();
    let parent = window.clone();
    window
        .run_on_main_thread(move || {
            if active.current() {
                present(&parent, question, active, sender);
            }
        })
        .map_err(|_| DENIED)?;
    while pending.current() {
        match receiver.recv_timeout(Duration::from_millis(200)) {
            Ok(answer) if pending.current() => return Ok(answer),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            _ => break,
        }
    }
    Ok(Answer::Cancel)
}

fn decide(
    proposal: &Proposal,
    mut show: impl FnMut(bool) -> Result<Answer, &'static str>,
) -> Result<Option<Mode>, &'static str> {
    if !proposal.review.immediate {
        if !proposal.ask {
            return Ok(Some(Mode::Normal));
        }
        match show(false)? {
            Answer::Cancel => return Ok(None),
            Answer::Normal => return Ok(Some(Mode::Normal)),
            Answer::Diagnostic => (),
        }
    }
    Ok(
        (proposal.permits(Mode::Diagnostic) && show(true)? == Answer::Diagnostic)
            .then_some(Mode::Diagnostic),
    )
}

pub(super) fn choose(
    window: &WebviewWindow,
    proposal: &Proposal,
    language: Language,
    pending: &Pending,
) -> Result<Option<Mode>, &'static str> {
    decide(proposal, |final_step| {
        ask(window, question(proposal, language, final_step), pending)
    })
}

#[cfg(target_os = "linux")]
fn present(parent: &WebviewWindow, question: Question, active: Active, sender: Sender<Answer>) {
    use gtk::{MessageDialog, ResponseType, glib, prelude::*};
    let Ok(owner) = parent.gtk_window() else {
        return;
    };
    let dialog = MessageDialog::builder()
        .transient_for(&owner)
        .destroy_with_parent(true)
        .modal(true)
        .title("Tao Browser")
        .text(question.title)
        .secondary_text(&question.body)
        .message_type(gtk::MessageType::Warning)
        .buttons(gtk::ButtonsType::None)
        .build();
    for (answer, label) in question.buttons {
        let response = match answer {
            Answer::Cancel => ResponseType::Cancel,
            Answer::Normal => ResponseType::Other(101),
            Answer::Diagnostic => ResponseType::Other(102),
        };
        dialog.add_button(label, response);
    }
    dialog.set_default_response(ResponseType::Cancel);
    dialog.connect_response(move |dialog, response| {
        let result = match response {
            ResponseType::Other(101) => Answer::Normal,
            ResponseType::Other(102) => Answer::Diagnostic,
            _ => Answer::Cancel,
        };
        dialog.hide();
        let _ = sender.send(result);
        if response != ResponseType::DeleteEvent {
            dialog.close();
        }
    });
    let watch = dialog.downgrade();
    glib::timeout_add_local(Duration::from_millis(200), move || {
        let Some(dialog) = watch.upgrade().filter(|w| w.is_visible()) else {
            return glib::ControlFlow::Break;
        };
        if active.current() {
            return glib::ControlFlow::Continue;
        }
        dialog.response(ResponseType::Cancel);
        glib::ControlFlow::Break
    });
    dialog.show_all();
    if let Some(cancel) = dialog.widget_for_response(ResponseType::Cancel) {
        cancel.grab_focus();
    }
}

#[cfg(windows)]
fn present(parent: &WebviewWindow, question: Question, active: Active, sender: Sender<Answer>) {
    use windows::{
        Win32::{
            Foundation::{HWND, LPARAM, WPARAM},
            UI::{Controls::*, WindowsAndMessaging::SendMessageW},
        },
        core::{HRESULT, HSTRING, PCWSTR, w},
    };
    unsafe extern "system" fn watch(
        hwnd: HWND,
        event: TASKDIALOG_NOTIFICATIONS,
        _: WPARAM,
        _: LPARAM,
        context: isize,
    ) -> HRESULT {
        // TaskDialogIndirect is synchronous. The referenced Active lives
        // on its caller's stack until the final destruction callback.
        if event == TDN_TIMER && !unsafe { &*(context as *const Active) }.current() {
            unsafe {
                SendMessageW(hwnd, TDM_CLICK_BUTTON.0 as u32, Some(WPARAM(2)), None);
            }
        }
        HRESULT(0)
    }
    let Ok(owner) = parent.hwnd() else { return };
    let title = HSTRING::from(question.title);
    let text = HSTRING::from(question.body);
    let names: Vec<_> = question
        .buttons
        .iter()
        .map(|(_, s)| HSTRING::from(*s))
        .collect();
    let buttons: Vec<_> = question
        .buttons
        .iter()
        .zip(&names)
        .map(|((answer, _), name)| TASKDIALOG_BUTTON {
            nButtonID: match answer {
                Answer::Cancel => 2,
                Answer::Normal => 101,
                Answer::Diagnostic => 102,
            },
            pszButtonText: PCWSTR(name.as_ptr()),
        })
        .collect();
    let config = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: HWND(owner.0),
        pszWindowTitle: w!("Tao Browser"),
        pszMainInstruction: PCWSTR(title.as_ptr()),
        pszContent: PCWSTR(text.as_ptr()),
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION
            | TDF_POSITION_RELATIVE_TO_WINDOW
            | TDF_CALLBACK_TIMER,
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: 2,
        pfCallback: Some(watch),
        lpCallbackData: (&active as *const Active) as isize,
        ..Default::default()
    };
    let mut pressed = 0;
    // Text and button allocations remain live for the entire modal call.
    if unsafe { TaskDialogIndirect(&config, Some(&mut pressed), None, None) }.is_ok() {
        let _ = sender.send(match pressed {
            101 => Answer::Normal,
            102 => Answer::Diagnostic,
            _ => Answer::Cancel,
        });
    }
}

#[cfg(target_os = "macos")]
fn present(parent: &WebviewWindow, question: Question, active: Active, sender: Sender<Answer>) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSAlert, NSEventModifierFlags, NSWindow};
    use objc2_foundation::NSString;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let (Some(mtm), Ok(raw)) = (MainThreadMarker::new(), parent.ns_window()) else {
        return;
    };
    // Borrow Tauri's NSWindow only on the AppKit thread.
    let Some(owner) = (unsafe { (raw as *const NSWindow).as_ref() }) else {
        return;
    };
    if owner.attachedSheet().is_some() {
        return;
    }
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(question.title));
    alert.setInformativeText(&NSString::from_str(&question.body));
    let mut actions = Vec::new();
    for (answer, text) in question.buttons {
        let button = alert.addButtonWithTitle(&NSString::from_str(text));
        actions.push(answer);
        if answer == Answer::Cancel {
            alert.window().setInitialFirstResponder(Some(&button));
            button.setKeyEquivalent(&NSString::from_str("\u{1b}"));
            button.setKeyEquivalentModifierMask(NSEventModifierFlags::empty());
        } else {
            button.setKeyEquivalent(&NSString::from_str(""));
        }
    }
    let sheet = alert.window();
    let address = (&*sheet as *const NSWindow) as usize;
    let done = Arc::new(AtomicBool::new(false));
    let finished = done.clone();
    let callback = block2::RcBlock::new(move |response: isize| {
        finished.store(true, Ordering::Release);
        let answer = response
            .checked_sub(1000)
            .and_then(|i| actions.get(i as usize))
            .copied()
            .unwrap_or(Answer::Cancel);
        let _ = sender.send(answer);
    });
    alert.beginSheetModalForWindow_completionHandler(owner, Some(&callback));
    let window = parent.clone();
    std::thread::spawn(move || {
        while active.current() && !done.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(200));
        }
        let target = window.clone();
        let _ = window.run_on_main_thread(move || {
            if !done.load(Ordering::Acquire)
                && let Ok(raw) = target.ns_window()
                && let Some(owner) = unsafe { (raw as *const NSWindow).as_ref() }
                && let Some(sheet) = owner.attachedSheet()
                && (&*sheet as *const NSWindow) as usize == address
            {
                owner.endSheet_returnCode(&sheet, 0);
            }
        });
    });
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn present(_: &WebviewWindow, _: Question, _: Active, _: Sender<Answer>) {}

#[cfg(test)]
mod tests;
