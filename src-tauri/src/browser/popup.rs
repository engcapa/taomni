//! Windows native popups never pass through the GET-only URL replay path.
use super::crypto::LocalCipher;
use super::driver::ViewSpec;
use super::model::TabPhase;
use super::model::{BrowserApplyResult, BrowserError};
use super::service::{BrowserService, Inner};
use super::session::TabState;
use super::session_ops::{ActionCtx, ensure_unlocked, locate_owned_tab, policy, require_route};
use super::session_tabs::sync_visible_tab;
use std::{collections::BTreeSet, io::Write, sync::Arc};

const CONTEXT: &str = "browser-popup-origins-v1";

pub(super) fn context(inner: &Inner, tab: &str) -> Option<ActionCtx> {
    let window = inner.session.tab_window(tab)?;
    let lease = inner.session.active_lease_for(&window)?;
    locate_owned_tab(inner, &lease.group_id, tab).ok()?;
    Some(ActionCtx {
        window,
        group_id: lease.group_id.clone(),
        lease_id: lease.lease_id.clone(),
        epoch: lease.epoch,
    })
}

fn storage() -> BrowserError {
    BrowserError::storage("popup-permissions")
}

impl BrowserService {
    // Serialized with browser mutations and site-data clearing by the service lock.
    fn permissions(&self) -> Result<BTreeSet<String>, BrowserError> {
        let path = super::paths::private_dir(&self.paths).join(CONTEXT);
        let data = match std::fs::read(path) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
            Err(_) => return Err(storage()),
        };
        let decoded = LocalCipher::open(&self.paths)?.open_bytes(CONTEXT, &data)?;
        serde_json::from_slice(&decoded).map_err(|_| storage())
    }

    pub(super) fn clear_popup_permissions(&self) -> Result<(), BrowserError> {
        match std::fs::remove_file(super::paths::private_dir(&self.paths).join(CONTEXT)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(storage()),
        }
    }

    fn save_permissions(&self, sites: &BTreeSet<String>) -> Result<(), BrowserError> {
        if sites.is_empty() {
            return self.clear_popup_permissions();
        }
        let dir = super::paths::ensure_private_dir(&self.paths, None)?;
        let data = serde_json::to_vec(sites).map_err(|_| storage())?;
        let bytes = LocalCipher::open(&self.paths)?.seal_bytes(CONTEXT, &data)?;
        let mut temp = tempfile::NamedTempFile::new_in(&dir).map_err(|_| storage())?;
        temp.write_all(&bytes).map_err(|_| storage())?;
        temp.persist(dir.join(CONTEXT)).map_err(|_| storage())?;
        Ok(())
    }

    pub(super) fn popup_permissions(
        &self,
        revoke: Option<String>,
    ) -> Result<Vec<String>, BrowserError> {
        let inner = self.lock();
        super::session_ops::ensure_not_vault_locked(&inner)?;
        let mut sites = self.permissions()?;
        if let Some(origin) = revoke
            && sites.remove(&origin)
        {
            self.save_permissions(&sites)?;
        }
        Ok(sites.into_iter().collect())
    }

    pub(super) fn popup_requested(
        self: &Arc<Self>,
        inner: &mut Inner,
        tab: &str,
        request: String,
        origin: String,
        gesture: bool,
        protocol: Option<String>,
    ) {
        let Some(ctx) = context(inner, tab) else {
            return;
        };
        if let Some(scheme) = protocol {
            self.push_notice(
                inner,
                &ctx.window,
                Some(tab),
                "external-protocol",
                Some(&request),
                Some(&format!("protocol:{scheme}")),
                Some(&origin),
            );
        } else if gesture
            || self
                .permissions()
                .is_ok_and(|sites| sites.contains(&origin))
        {
            if self
                .answer_popup(inner, &ctx, tab, request, "once")
                .is_err()
            {
                self.push_notice(
                    inner,
                    &ctx.window,
                    Some(tab),
                    "popup-blocked",
                    None,
                    None,
                    None,
                );
            }
        } else {
            self.push_notice(
                inner,
                &ctx.window,
                Some(tab),
                "popup-blocked",
                Some(&request),
                Some("popup-consent"),
                Some(&origin),
            );
        }
    }

    pub(super) fn answer_popup(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
        source: &str,
        request: String,
        decision: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        locate_owned_tab(inner, &ctx.group_id, source)?;
        ensure_unlocked(inner, source)?;
        if !matches!(decision, "once" | "always" | "deny") {
            return Err(policy("popup"));
        }
        if decision != "deny" {
            require_route(inner)?;
        }
        let mut tab = TabState::web(None, String::new(), TabPhase::Loading, false, 1.0);
        let spec = ViewSpec {
            tab_id: tab.id.clone(),
            window_label: ctx.window.clone(),
            url: String::new(),
            zoom: tab.zoom,
            view_epoch: tab.view_epoch,
        };
        let driver = inner
            .driver
            .as_ref()
            .ok_or_else(|| BrowserError::unavailable("driver"))?;
        if let Some(origin) =
            driver.answer_popup(request, source.into(), spec, decision != "deny")?
        {
            tab.view_ready = true;
            let id = tab.id.clone();
            let group = inner
                .session
                .group_mut(&ctx.group_id)
                .expect("owned source group");
            group.active_tab_id = Some(id.clone());
            group.tabs.push(tab);
            inner.session.touch_active(&ctx.group_id, Some(id.clone()));
            inner.session.bump();
            sync_visible_tab(inner, &ctx.window, &ctx.group_id, Some(&id));
            self.push_snapshot(inner, &ctx.window);
            if decision == "always" {
                let saved = self.permissions().and_then(|mut sites| {
                    sites.insert(origin);
                    self.save_permissions(&sites)
                });
                if saved.is_err() {
                    self.push_notice(
                        inner,
                        &ctx.window,
                        Some(source),
                        "STORAGE_FAILED",
                        Some("popup-permissions"),
                        None,
                        None,
                    );
                }
            }
        }
        Ok(BrowserApplyResult::accepted(inner.session.revision))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::checkpoint::CheckpointTab;
    use crate::browser::session::checkpoint_tab;

    #[test]
    fn popup_post_and_unidentified_requests_are_never_restored_as_get() {
        for method in ["UNKNOWN", "POST"] {
            let mut tab = TabState::web(
                Some("https://example.org/pay".into()),
                String::new(),
                TabPhase::Loading,
                false,
                1.0,
            );
            tab.begin_navigation_known(Some(method.into()), method == "POST");
            assert!(!tab.is_navigation_get());
            assert!(matches!(
                checkpoint_tab(&tab),
                Some(CheckpointTab::Unrestorable { .. })
            ));
        }
    }
}
