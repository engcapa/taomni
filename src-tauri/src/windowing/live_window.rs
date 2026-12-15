use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

pub(crate) const LIVE_WINDOW_REATTACHED_TITLE: &str = "taomni-live-window-reattached";
const LIVE_WINDOW_LABEL_PREFIX: &str = "live-";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LiveWindowDecision {
    AllowDetach { label: String },
    Deny,
}

#[derive(Default, Clone)]
pub(crate) struct LiveWindowRegistry {
    children: Arc<Mutex<HashSet<String>>>,
}

impl LiveWindowRegistry {
    pub(crate) fn register(&self, label: String) {
        if let Ok(mut guard) = self.children.lock() {
            guard.insert(label);
        }
    }

    pub(crate) fn unregister(&self, label: &str) -> bool {
        self.children
            .lock()
            .map(|mut guard| guard.remove(label))
            .unwrap_or(false)
    }

    pub(crate) fn drain(&self) -> Vec<String> {
        self.children
            .lock()
            .map(|mut guard| guard.drain().collect())
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.children.lock().map(|g| g.len()).unwrap_or(0)
    }
}

/// Default-deny policy for WebView `window.open` / `on_new_window`.
/// Only trusted `about:blank` detach requests originating from the owning main window are allowed.
pub(crate) fn decide_new_window(url: &str, origin_is_main: bool) -> LiveWindowDecision {
    if !origin_is_main {
        return LiveWindowDecision::Deny;
    }
    if url.trim() == "about:blank" {
        LiveWindowDecision::AllowDetach {
            label: format!("{LIVE_WINDOW_LABEL_PREFIX}{}", uuid::Uuid::new_v4()),
        }
    } else {
        LiveWindowDecision::Deny
    }
}

/// Keep the blank portal and permit its signed, sandboxed Office frame.
/// WebKit delivers the iframe navigation through this callback as well.
pub(crate) fn allow_child_navigation(url: &str) -> bool {
    url.trim() == "about:blank" || crate::plugin::protocol::is_office_sandbox(url)
}

pub(crate) fn destroy_registered_children(app: &AppHandle, registry: &LiveWindowRegistry) {
    for label in registry.drain() {
        if let Some(window) = app.get_webview_window(&label) {
            let _ = window.destroy();
        }
    }
}

pub(crate) fn configure_main_window_live_detach<'a>(
    app: &AppHandle,
    builder: WebviewWindowBuilder<'a, tauri::Wry, AppHandle>,
    registry: LiveWindowRegistry,
) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let live_app = app.clone();
    let open_registry = registry.clone();
    let reload_app = app.clone();
    let reload_registry = registry;

    builder
        .on_page_load(move |_window, payload| {
            // Crash-recovery or full page reload tears down prior JS-owned child portals.
            if matches!(payload.event(), PageLoadEvent::Started) {
                destroy_registered_children(&reload_app, &reload_registry);
            }
        })
        .on_new_window(move |url, features| {
            let LiveWindowDecision::AllowDetach { label } = decide_new_window(url.as_str(), true)
            else {
                return NewWindowResponse::Deny;
            };

            let child_label = label.clone();
            let child_builder =
                WebviewWindowBuilder::new(&live_app, &label, WebviewUrl::External(url))
                    .window_features(features)
                    .title("Taomni")
                    .inner_size(1150.0, 780.0)
                    .enable_clipboard_access()
                    .on_navigation(|nav_url| allow_child_navigation(nav_url.as_str()))
                    .on_new_window(|_sub_url, _sub_features| NewWindowResponse::Deny)
                    .on_document_title_changed(move |window, title| {
                        if title == LIVE_WINDOW_REATTACHED_TITLE {
                            // Keep the child registered until Destroyed so teardown can
                            // retry if this request fails or window destruction is deferred.
                            if let Err(error) = window.destroy() {
                                log::warn!(
                                    "Failed to destroy reattached child {}: {error}",
                                    window.label()
                                );
                            }
                        } else {
                            let _ = window.set_title(&title);
                        }
                    });
            let child_builder = crate::webview_environment::configure(&live_app, child_builder);
            let child_builder = crate::qa_driver::configure(&live_app, child_builder);

            match child_builder.build() {
                Ok(window) => {
                    open_registry.register(child_label.clone());
                    let destroy_registry = open_registry.clone();
                    window.on_window_event(move |event| {
                        if matches!(event, WindowEvent::Destroyed) {
                            destroy_registry.unregister(&child_label);
                        }
                    });
                    NewWindowResponse::Create { window }
                }
                Err(_) => NewWindowResponse::Deny,
            }
        })
}

pub(crate) fn install_main_window_cleanup(
    main_window: &WebviewWindow,
    registry: LiveWindowRegistry,
) {
    let app = main_window.app_handle().clone();
    main_window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            destroy_registered_children(&app, &registry);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denies_non_blank_urls_and_sub_popups_while_allowing_main_detach() {
        assert_eq!(
            decide_new_window("https://example.com", true),
            LiveWindowDecision::Deny
        );
        assert_eq!(
            decide_new_window("http://localhost:8080", true),
            LiveWindowDecision::Deny
        );
        assert_eq!(
            decide_new_window("javascript:alert(1)", true),
            LiveWindowDecision::Deny
        );
        assert_eq!(
            decide_new_window("file:///etc/passwd", true),
            LiveWindowDecision::Deny
        );
        assert_eq!(
            decide_new_window("about:blank", false),
            LiveWindowDecision::Deny
        );

        match decide_new_window("about:blank", true) {
            LiveWindowDecision::AllowDetach { label } => {
                assert!(label.starts_with(LIVE_WINDOW_LABEL_PREFIX));
            }
            LiveWindowDecision::Deny => panic!("expected main about:blank detach to be allowed"),
        }
    }

    #[test]
    fn restricts_child_navigation_to_the_portal_and_office_sandbox() {
        let path = "/__taomni_plugins__/taoffice-word/1.2.3/frontend/craft-editor.sandbox.html";
        for origin in [
            "tauri://localhost",
            "http://tauri.localhost",
            "https://tauri.localhost",
        ] {
            assert!(allow_child_navigation(&format!("{origin}{path}")));
        }
        let pdf = path.replace("taoffice-word", "taoffice-pdf");
        assert!(allow_child_navigation(&format!(
            "tauri://localhost{pdf}#workspace"
        )));
        for url in [
            format!("tauri://localhost{path}#workspace"),
            format!("tauri://localhost{pdf}#other"),
            format!("https://example.com{path}"),
            format!("tauri://localhost{path}?file=1"),
            format!("tauri://localhost{path}#fragment"),
            format!("tauri://localhost{}", path.replace("taoffice-word", "mail")),
            format!(
                "tauri://localhost{}",
                path.replace("craft-editor.sandbox.html", "index.js")
            ),
        ] {
            assert!(!allow_child_navigation(&url), "{url}");
        }
        assert!(allow_child_navigation("about:blank"));
        assert!(!allow_child_navigation("https://example.com"));
        assert!(!allow_child_navigation("tauri://localhost"));
        assert!(!allow_child_navigation("data:text/html,hi"));
    }

    #[test]
    fn registry_tracks_and_drains_owned_children_idempotently() {
        let registry = LiveWindowRegistry::default();
        registry.register("live-1".into());
        registry.register("live-2".into());
        assert_eq!(registry.len(), 2);
        assert!(registry.unregister("live-1"));
        assert!(!registry.unregister("live-1"));
        let remaining = registry.drain();
        assert_eq!(remaining, vec!["live-2".to_string()]);
        assert_eq!(registry.len(), 0);
        assert!(registry.drain().is_empty());
    }
}
