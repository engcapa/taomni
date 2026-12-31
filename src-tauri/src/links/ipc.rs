//! Core-only web link service. An ordinary HTTP(S) handoff never grants
//! access to local files, navigation state, browser identities or page data.
use super::reviews::{Action, Admission, DENIED, Proposal, STALE, Target, WindowLease};
use crate::{
    state::AppState,
    viewer::local_html_policy::{
        Link,
        link_choice::{self, Choice, Preference},
    },
    windowing::origin::local_origin_allowed,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Instant;
use tauri::{AppHandle, Emitter, EventTarget, Manager, WebviewWindow};

#[derive(Deserialize)]
#[serde(
    tag = "op",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Request {
    Read {},
    SaveBrowser {
        expected: String,
    },
    ClaimBrowser {
        operation_id: String,
    },
    OpenBrowser {
        token: String,
    },
    Save {
        expected: String,
        target: Choice,
    },
    Prepare {
        href: String,
        request_id: String,
        source: String,
        module_id: Option<String>,
        target: Target,
    },
    Decide {
        token: String,
        action: Action,
    },
}

const UNAVAILABLE: &str = "LINK_STORAGE";

fn json_reply(value: impl Serialize) -> Result<Value, &'static str> {
    serde_json::to_value(value).map_err(|_| UNAVAILABLE)
}

/// Only the application's own route for this exact label may make a request.
/// A detached window URL is the same one used by windowing::label_for.
fn shell_route(label: &str, url: &url::Url) -> bool {
    // WKWebView and WebKitGTK can serialize the application root without
    // a trailing slash on startup. Match the entire URL so this
    // cannot admit a detached route, user info, port, query or fragment.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    if url.as_str() == "tauri://localhost" {
        return label == "main";
    }
    if !matches!(url.path(), "/" | "/index.html") || url.query().is_some() {
        return false;
    }
    if label == "main" {
        return true;
    }
    let Some((kind, id)) = url.fragment().and_then(|f| f.split_once('=')) else {
        return false;
    };
    if !matches!(kind, "terminal" | "notes" | "plugin" | "html-preview")
        || id.is_empty()
        || id.len() > 180
    {
        return false;
    }
    let suffix: String = id
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    label == format!("{kind}-{suffix}")
}

fn permitted(label: &str, source: &str, module_id: Option<&str>, registered: Option<&str>) -> bool {
    if let Some(module_id) = module_id {
        let Some(slug) = module_id.strip_prefix("taomni-plugin-") else {
            return false;
        };
        return !slug.is_empty()
            && slug.len() <= 128
            && slug
                .bytes()
                .all(|c| c == b'-' || c.is_ascii_lowercase() || c.is_ascii_digit())
            && (label == "main" && registered.is_none()
                || label.starts_with("plugin-plugin-") && registered == Some(slug))
            && (source == "signed-module" || slug == "mail" && source == "mail");
    }
    if registered.is_some() || matches!(source, "mail" | "signed-module") {
        return false;
    }
    match label {
        "main" => true,
        _ if label.starts_with("terminal-") => source == "terminal",
        _ if label.starts_with("notes-") => matches!(source, "notepad" | "notes" | "markdown"),
        _ if label.starts_with("html-preview-") => source == "browser-local",
        _ => false,
    }
}

pub(super) fn live(
    app: &AppHandle,
    window: &WebviewWindow,
    state: &AppState,
    lease: &WindowLease,
) -> Result<u64, &'static str> {
    let label = window.label();
    let active = app.get_webview_window(label).ok_or(STALE)?;
    if !lease.live(&active.resources_table()) || !local_origin_allowed(app, &active) {
        return Err(STALE);
    }
    let document = active.url().map_err(|_| STALE)?;
    let admitted = shell_route(label, &document);
    if app.config().identifier == crate::QA_APP_ID && label == "main" {
        log::info!(target: "taomni::qa::web_links",
            "main shell bare_root={} admitted={admitted}",
            document.as_str() == "tauri://localhost");
    }
    if !admitted {
        return Err(STALE);
    }
    if label.starts_with("html-preview-") && !state.core.local_html.permits_detached_window(label) {
        return Err(STALE);
    }
    // Every Vault transition advances the shared profile epoch, even after
    // unlock. An old dialog must not authorize a later unlocked session.
    let status = state
        .core
        .local_html
        .vault_status("main")
        .map_err(|_| DENIED)?;
    if status.locked
        || !state
            .core
            .vault
            .status()
            .is_ok_and(|status| status.state != crate::vault::VaultStateKind::Locked)
    {
        return Err(DENIED);
    }
    Ok(status.epoch)
}

fn admission(
    state: &AppState,
    lease: &WindowLease,
    label: &str,
    epoch: u64,
    source: &str,
    module_id: Option<String>,
) -> Result<Admission, &'static str> {
    let tab = lease.tab.as_deref();
    if !permitted(
        label,
        source,
        module_id.as_deref(),
        tab.map(|tab| tab.slug.as_str()),
    ) {
        return Err(DENIED);
    }
    let activation = module_id
        .as_deref()
        .map(|id| {
            let slug = id.strip_prefix("taomni-plugin-").ok_or(DENIED)?;
            state
                .plugins
                .link_activation(slug, tab.map(|tab| tab.kind.as_str()))
                .map_err(|_| DENIED)
        })
        .transpose()?;
    Ok(Admission {
        label: label.into(),
        generation: format!("{}:{epoch}", state.core._profile.generation.as_str()),
        module_id,
        activation,
        tab: lease.tab.clone(),
    })
}

fn preference(state: &AppState) -> Result<Preference, &'static str> {
    let db = state.core.db.lock().map_err(|_| UNAVAILABLE)?;
    link_choice::read(&db, &state.core.paths).map_err(|_| UNAVAILABLE)
}

fn effective(state: &AppState) -> Preference {
    preference(state).unwrap_or_else(|_| Preference {
        target: Link::Ask,
        revision: "unavailable".into(),
        warning: true,
    })
}

fn request(
    app: &AppHandle,
    window: &WebviewWindow,
    state: &AppState,
    lease: WindowLease,
    request: Request,
) -> Result<Value, &'static str> {
    let label = window.label();
    let epoch = live(app, window, state, &lease)?;
    let request = match request {
        Request::OpenBrowser { token } if super::browser::available(state) => Request::Decide {
            token,
            action: Action::Plugin,
        },
        Request::SaveBrowser { expected }
            if expected.starts_with("document:")
                && label == "main"
                && super::browser::available(state) =>
        {
            Request::Save {
                expected,
                target: Choice::QualifiedBrowser,
            }
        }
        other => other,
    };
    match request {
        Request::OpenBrowser { .. } | Request::SaveBrowser { .. } => Err(DENIED),
        Request::Read {} => {
            let saved = preference(state)?;
            let mut reply = json_reply(&saved)?;
            if saved.revision.starts_with("document:") && super::browser::available(state) {
                reply["browserReady"] = Value::Bool(true);
            }
            Ok(reply)
        }
        Request::ClaimBrowser { operation_id } => {
            let result = super::browser::claim(state, label, &operation_id)?;
            if live(app, window, state, &lease)? != epoch {
                return Err(STALE);
            }
            Ok(result)
        }
        Request::Save { expected, target } => {
            if label != "main" || expected.is_empty() || expected.len() > 200 {
                return Err(DENIED);
            }
            let saved = {
                let mut db = state.core.db.lock().map_err(|_| UNAVAILABLE)?;
                link_choice::save(&mut db, &state.core.paths, &expected, target)
                    .map_err(|_| UNAVAILABLE)?
            };
            if saved.accepted {
                // Notifications carry no URL, module, identity or preference data.
                let _ = app.emit("core://web-link-policy", ());
            }
            let mut reply = json_reply(&saved)?;
            if saved.preference.revision.starts_with("document:")
                && super::browser::available(state)
            {
                reply["preference"]["browserReady"] = Value::Bool(true);
            }
            Ok(reply)
        }
        Request::Prepare {
            href,
            request_id,
            source,
            module_id,
            target,
        } => {
            let caller = admission(state, &lease, label, epoch, &source, module_id)?;
            let choice = (target == Target::Default).then(|| effective(state));
            let proposal = Proposal {
                href,
                request_id,
                source,
                target,
            };
            if live(app, window, state, &lease)? != epoch {
                return Err(STALE);
            }
            let mut offer = json_reply(lease.ledger.prepare(
                proposal,
                caller,
                choice,
                Instant::now(),
            )?)?;
            if super::browser::available(state) {
                offer["browserReady"] = Value::Bool(true);
            }
            Ok(offer)
        }
        Request::Decide { token, action } => {
            let ticket = lease.ledger.take(&token, Instant::now())?;
            let result = (|| {
                if action == Action::Cancel {
                    return Ok(Value::Null);
                }
                let choice = ticket.preference.as_ref().map(|_| effective(state));
                let caller = admission(
                    state,
                    &lease,
                    label,
                    epoch,
                    &ticket.source,
                    ticket.caller.module_id.clone(),
                )?;
                ticket.authorize(&caller, choice.as_ref(), Instant::now())?;
                if live(app, window, state, &lease)? != epoch {
                    return Err(STALE);
                }
                match action {
                    Action::Plugin if ticket.target == Link::System => return Err(DENIED),
                    Action::Plugin => super::browser::deliver(app, state, &ticket, || {
                        let latest = ticket.preference.as_ref().map(|_| effective(state));
                        live(app, window, state, &lease) == Ok(epoch)
                            && admission(
                                state,
                                &lease,
                                label,
                                epoch,
                                &ticket.source,
                                ticket.caller.module_id.clone(),
                            )
                            .is_ok_and(|fresh| {
                                ticket
                                    .authorize(&fresh, latest.as_ref(), Instant::now())
                                    .is_ok()
                            })
                    })?,
                    Action::System => {
                        crate::filebrowser::open_core_web_link(
                            app.clone(),
                            ticket.href.clone(),
                            &ticket.source,
                        )
                        .map_err(|_| "LINK_SYSTEM_FAILED")?;
                    }
                    Action::Manage if label != "main" => {
                        let main = app.get_webview_window("main").ok_or(STALE)?;
                        if !crate::windowing::origin::main_shell_allowed(app, &main) {
                            return Err(STALE);
                        }
                        app.emit_to(EventTarget::labeled("main"), "core://web-link-modules", ())
                            .map_err(|_| STALE)?;
                        let _ = main.show();
                        let _ = main.set_focus();
                    }
                    // Copy happens in the original trusted document using
                    // its own clipboard helper, after this authorization.
                    Action::Manage | Action::Copy | Action::Cancel => {}
                }
                Ok(json!({ "main": label == "main" }))
            })();
            lease.ledger.finish(
                &ticket.request_id,
                result.is_ok() && action != Action::Cancel,
                Instant::now(),
            );
            result
        }
    }
}

#[tauri::command]
pub(crate) async fn core_web_link(
    app: AppHandle,
    window: WebviewWindow,
    request: Value,
) -> Result<Value, &'static str> {
    if !local_origin_allowed(&app, &window) {
        return Err(DENIED);
    }
    let operation = serde_json::from_value(request).map_err(|_| DENIED)?;
    let lease = WindowLease::acquire(&mut window.resources_table());
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        super::ipc::request(&app, &window, &state, lease, operation)
    })
    .await
    .map_err(|_| DENIED)?
}

#[cfg(test)]
mod tests;
