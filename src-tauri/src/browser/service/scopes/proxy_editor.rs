//! Only the actual active physical actor supplies an editor's partition.
//! The registered book is lost at lock, shutdown, generation or identity change.
use super::*;
use crate::proxy::{
    AppProxyConfig,
    editor::{Area, Book, Owner},
};
use rusqlite::Connection;
impl BrowserRuntime {
    pub(crate) fn with_editor<R>(
        &self,
        window: &str,
        db: &Connection,
        area: Area,
        mutating: bool,
        f: impl FnOnce(&mut Book, Owner, &AppProxyConfig, bool) -> Result<R, String>,
    ) -> Result<R, String> {
        let _t = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        self.with_editor_locked(window, db, area, mutating, f)
    }
    pub(crate) fn proxy_transition(&self) -> std::sync::MutexGuard<'_, ()> {
        self.transition.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Caller holds proxy_transition for the entire validate/materialize/write
    /// operation. Do not acquire it recursively while formatting the response.
    pub(crate) fn with_editor_locked<R>(
        &self,
        window: &str,
        db: &Connection,
        area: Area,
        mutating: bool,
        f: impl FnOnce(&mut Book, Owner, &AppProxyConfig, bool) -> Result<R, String>,
    ) -> Result<R, String> {
        let service = self
            .service_for(window)
            .map_err(|_| "proxy-editor-window")?;
        let base = match area {
            Area::Application => {
                AppProxyConfig::load_strict(&crate::proxy::default_app_proxy_path())?
            }
            Area::Web | Area::LocalHtml => {
                let prefs = service
                    .settings(db, crate::browser::preferences::read_preferences)
                    .map_err(|_| "proxy-settings-unavailable")?;
                if area == Area::Web {
                    prefs.network.custom
                } else {
                    prefs.local_html.network.custom
                }
            }
        };
        let r = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        let allowed = window == MAIN_WINDOW
            && !service.paths.private_browser()
            && !service.paths.remote_browser()
            && !r.vault_locked
            && !r.shutting_down;
        if mutating && !allowed {
            return Err("proxy-editor-owner".into());
        }
        let owner = Owner {
            area,
            window: window.into(),
            identity: service.scoped_id().ok_or("proxy-editor-identity")?.into(),
            generation: r.generation.clone(),
        };
        // Registry -> shared Core book, preserving the existing owner/transition
        // serialization with profile generation and Vault lock.
        let mut book = self.proxy_editor.lock();
        f(&mut book, owner, &base, allowed)
    }
}
