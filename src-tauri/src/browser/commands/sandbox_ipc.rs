//! Main-shell disclosure when the native runtime reports no process sandbox.
//! Scope is a live regular identity context. No preference, environment
//! variable, system setting or WebKit protection is changed.
use super::{recovery_ipc::FailedSubject, *};
#[cfg(target_os = "linux")]
use crate::browser::{driver::Driver, policy::validate_web_url, service::BrowserService};
#[cfg(target_os = "linux")]
use std::sync::{Arc, OnceLock};
#[cfg(target_os = "linux")]
struct Candidate {
    service: Arc<BrowserService>,
    driver: Arc<Driver>,
    generation: String,
    network: u64,
    context: u64,
    name: String,
    origin: String,
}
#[cfg(target_os = "linux")]
fn candidate(rt: &BrowserRuntime, q: &FailedSubject) -> Result<Candidate, BrowserError> {
    let service = rt.service_for("main")?;
    if service.paths.private_browser() || service.paths.remote_browser() {
        return Err(policy("sandbox-required"));
    }
    let id = service.scoped_id().ok_or_else(|| stale("sandbox-review"))?;
    let name = service
        .identity_list()?
        .identities
        .into_iter()
        .find(|e| e.id == id)
        .ok_or_else(|| stale("sandbox-review"))?
        .name;
    let generation = rt.current_generation();
    let inner = service.lock();
    let tab = q.tab("main", &inner)?;
    if !tab.error.as_ref().is_some_and(|e| {
        e.code == ErrorCode::PolicyDenied
            && e.detail_id.as_deref() == Some("sandbox-consent-required")
    }) {
        return Err(stale("sandbox-review"));
    }
    let target = tab
        .retry_target()
        .filter(|r| {
            r.replayable
                && r.method.as_deref() == Some("GET")
                && tab.pending_url.as_deref() == Some(&r.url)
        })
        .ok_or_else(|| stale("sandbox-review"))?;
    let origin = validate_web_url(&target.url)?
        .origin()
        .ascii_serialization();
    let driver = inner
        .driver
        .clone()
        .ok_or_else(|| stale("sandbox-review"))?;
    let context = driver
        .sandbox_challenge()
        .ok_or_else(|| stale("sandbox-review"))?;
    let network = inner.network_version;
    drop(inner);
    Ok(Candidate {
        service,
        driver,
        generation,
        network,
        context,
        name,
        origin,
    })
}
#[cfg(target_os = "linux")]
fn ask(window: WebviewWindow, c: &Candidate, zh: bool) -> Result<bool, BrowserError> {
    use gtk::prelude::*;
    use std::{cell::Cell, rc::Rc, sync::mpsc, time::Duration};
    let name = &c.name;
    let origin = &c.origin;
    let (title, message, yes, no) = if zh {
        (
            "浏览器进程沙箱不可用",
            format!(
                "身份：{name}\n网站：{origin}\n此 WebKit 运行环境报告没有进程沙箱，网页内容可能影响本机。建议先修复系统环境。继续仅适用于该普通身份当前的浏览上下文，不适用于无痕和远控窗口；结束上下文或锁定资料空间即失效。继续不会打开页面，稍后必须手动重试。"
            ),
            "允许此身份继续",
            "保持阻止",
        )
    } else {
        (
            "Browser process sandbox unavailable",
            format!(
                "Identity: {name}\nSite: {origin}\nThis WebKit runtime reports no process sandbox. Web content may affect your computer. Repairing the system environment is recommended. Continuing applies to this regular identity's current browsing context, never private or remote windows. Ending the context or locking the vault removes the approval. Nothing opens until you retry."
            ),
            "Allow this identity to continue",
            "Keep blocked",
        )
    };
    let (tx, rx) = mpsc::sync_channel(1);
    let parent = window.clone();
    window
        .run_on_main_thread(move || {
            let Ok(parent) = parent.gtk_window() else {
                let _ = tx.send(false);
                return;
            };
            let d = gtk::MessageDialog::new(
                Some(&parent),
                gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
                gtk::MessageType::Warning,
                gtk::ButtonsType::None,
                &message,
            );
            d.set_title(title);
            let cancel = d.add_button(no, gtk::ResponseType::Cancel);
            d.add_button(yes, gtk::ResponseType::Accept);
            d.set_default_response(gtk::ResponseType::Cancel);
            d.show_all();
            cancel.grab_focus();
            let timer_fired = Rc::new(Cell::new(false));
            let flag = timer_fired.clone();
            let weak = d.downgrade();
            let timer = gtk::glib::timeout_add_local_once(Duration::from_secs(90), move || {
                flag.set(true);
                if let Some(d) = weak.upgrade() {
                    d.response(gtk::ResponseType::Cancel)
                }
            });
            let response = d.run();
            if !timer_fired.get() {
                timer.remove()
            }
            d.close();
            let _ = tx.send(response == gtk::ResponseType::Accept);
        })
        .map_err(|_| BrowserError::unavailable("sandbox-dialog"))?;
    rx.recv_timeout(Duration::from_secs(100))
        .map_err(|_| BrowserError::unavailable("sandbox-dialog"))
}
#[tauri::command]
pub async fn browser_review_linux_sandbox(
    app: AppHandle,
    window: WebviewWindow,
    subject: FailedSubject,
    language: String,
) -> Result<bool, BrowserError> {
    if !main_shell_allowed(&app, &window) {
        return Err(policy("sandbox-owner"));
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (subject, language);
        return Err(BrowserError::new(ErrorCode::Unsupported, false).detail("sandbox-required"));
    }
    #[cfg(target_os = "linux")]
    {
        static SLOT: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
        let permit = SLOT
            .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(1)))
            .clone()
            .try_acquire_owned()
            .map_err(|_| policy("sandbox-dialog-busy"))?;
        run(app, move |app, state| {
            let _permit = permit;
            let rt = &state.core.browser;
            rt.sync_generation();
            let original = {
                let _switch = rt.proxy_transition();
                candidate(rt, &subject)?
            };
            if !window.is_focused().unwrap_or(false) {
                return Err(stale("sandbox-review"));
            }
            if !ask(window.clone(), &original, language.starts_with("zh"))? {
                return Ok(false);
            }
            if !main_shell_allowed(app, &window) {
                return Err(stale("sandbox-review"));
            }
            rt.sync_generation();
            let _switch = rt.proxy_transition();
            let current = candidate(rt, &subject)?;
            if !Arc::ptr_eq(&original.service, &current.service)
                || !Arc::ptr_eq(&original.driver, &current.driver)
                || original.generation != current.generation
                || original.network != current.network
                || original.context != current.context
                || original.origin != current.origin
            {
                return Err(stale("sandbox-review"));
            }
            // Keep the same actor locked until the approval is installed.
            // A foreground tab change need not take the cross-identity mutex.
            let inner = current.service.lock();
            let tab = subject.tab("main", &inner)?;
            if inner.network_version != original.network
                || !inner
                    .driver
                    .as_ref()
                    .is_some_and(|d| Arc::ptr_eq(d, &original.driver))
                || tab.error.as_ref().and_then(|e| e.detail_id.as_deref())
                    != Some("sandbox-consent-required")
                || !current.driver.accept_sandbox(original.context)
            {
                return Err(stale("sandbox-review"));
            }
            Ok(true)
        })
        .await
    }
}
