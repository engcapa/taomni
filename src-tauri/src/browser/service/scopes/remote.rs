//! Fixed native-only remote browser actor. Its identifier cannot be an
//! ordinary identity, a renderer mount, a module grant target or a backup row.
use super::*;
use crate::browser::{
    model::{BrowserAction, BrowserRect, LayoutAction},
    session_ops::ensure_not_vault_locked,
};
use tauri::Manager;
pub(crate) const LABEL: &str = "mobile-remote-browser";
const ID: &str = "remote:desktop";
#[cfg(any(target_os = "linux", windows))]
pub(crate) struct RemoteInputTarget {
    actor: Arc<BrowserService>,
    driver: Arc<Driver>,
    tab: String,
    view_epoch: u64,
    nav_id: u64,
}

#[cfg(any(target_os = "linux", windows))]
impl RemoteInputTarget {
    fn matches(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.actor, &other.actor)
            && Arc::ptr_eq(&self.driver, &other.driver)
            && self.tab == other.tab
            && self.view_epoch == other.view_epoch
            && self.nav_id == other.nav_id
    }
}

impl BrowserRuntime {
    /// Input must never create a new actor or follow a reused window label.
    #[cfg(any(target_os = "linux", windows))]
    pub(crate) fn remote_input_target(&self) -> Result<RemoteInputTarget, BrowserError> {
        use crate::browser::model::{TabKind, TabPhase};
        let missing = || BrowserError::stale_owner("remote-input");
        let actor = {
            let r = self.registry.lock().unwrap_or_else(|e| e.into_inner());
            if r.shutting_down || r.vault_locked || r.exit.is_some() {
                return Err(missing());
            }
            r.services.get(ID).cloned().ok_or_else(missing)?
        };
        if !actor.owns_event_window(LABEL) || actor.scoped_id() != Some(ID) {
            return Err(missing());
        }
        let i = actor.lock();
        BrowserService::ensure_accepting_locked(&i)?;
        ensure_not_vault_locked(&i)?;
        let tab = i
            .session
            .group_for_window(LABEL)
            .filter(|g| g.layout.as_ref().is_some_and(|layout| layout.visible))
            .and_then(|g| g.active_tab())
            .filter(|t| t.kind == TabKind::Web && t.view_ready && t.phase == TabPhase::Ready)
            .ok_or_else(missing)?;
        Ok(RemoteInputTarget {
            actor: actor.clone(),
            driver: i.driver.clone().ok_or_else(missing)?,
            tab: tab.id.clone(),
            view_epoch: tab.view_epoch,
            nav_id: tab.nav_id,
        })
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(crate) fn focus_remote_input(&self, target: RemoteInputTarget) -> Result<(), BrowserError> {
        let verify = || {
            if !target.matches(&self.remote_input_target()?) {
                return Err(BrowserError::stale_owner("remote-input"));
            }
            Ok(())
        };
        verify()?;
        target.driver.focus(LABEL, Some(&target.tab))?;
        verify()
    }

    pub(crate) fn remote_actor(
        &self,
        fresh_window: bool,
    ) -> Result<Arc<BrowserService>, BrowserError> {
        let _t = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let mut r = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        if r.shutting_down || r.vault_locked || r.exit.is_some() {
            return Err(BrowserError::unavailable("remote-browser-locked"));
        }
        if !fresh_window && let Some(s) = r.services.get(ID) {
            return Ok(s.clone());
        }
        // If a new OS window reused the label before a delayed Destroyed
        // callback, retire the original actor and native leases first.
        if let Some(old) = r.services.remove(ID) {
            drop(r);
            old.retire_service();
            r = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        }
        let mut p = self.paths.clone();
        let dir = p.data.join("browser/remote-sessions/desktop");
        crate::browser::paths::ensure_beneath(&p.data, &dir, true)?;
        p.browser_partition = Some(dir);
        let mut s = BrowserService::new(p, r.generation.clone());
        s.scope = Some(Scope {
            id: ID.into(),
            owners: self.owners.clone(),
        });
        s.directory_gate = self.directory_gate.clone();
        let s = Arc::new(s);
        r.services.insert(ID.into(), s.clone());
        self.owners
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(LABEL.into(), ID.into());
        Ok(s)
    }
    pub(crate) fn remote_closed(&self, expected: &Arc<BrowserService>) {
        let _t = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let mut r = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        if !r.services.get(ID).is_some_and(|s| Arc::ptr_eq(s, expected)) {
            return;
        }
        let s = r.services.remove(ID);
        self.owners
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(LABEL);
        drop(r);
        if let Some(s) = s {
            s.retire_service()
        }
    }
}
impl BrowserService {
    pub(crate) fn remote_navigate(
        self: &Arc<Self>,
        app: &AppHandle,
        w: &tauri::WebviewWindow,
        url: &str,
    ) -> Result<bool, BrowserError> {
        if w.label() != LABEL || self.scoped_id() != Some(ID) || !self.owns_event_window(LABEL) {
            return Err(BrowserError::stale_owner("remote-window"));
        }
        let validated = crate::browser::policy::validate_web_url(url)?;
        RemoteOpenStage::MeasuringHost.record(app);
        let (width, height) = remote_size(w)?;
        RemoteOpenStage::AcquiringApplicationDatabase.record(app);
        let state = app.state::<crate::AppState>();
        let db = state
            .core
            .db
            .lock()
            .map_err(|_| BrowserError::storage("db-unavailable"))?;
        // The bound shell is inert. Neither the remote client nor the website ever
        // receives the mount, a desktop confirmation ticket, or general browser IPC.
        RemoteOpenStage::MountingIsolatedActor.record(app);
        let mount = self.browser_open(
            Some(app),
            &db,
            &state.core.vault,
            LABEL,
            &new_id("remote-mount"),
            None,
            None,
            None,
        )?;
        RemoteOpenStage::ActorMounted.record(app);
        if !mount.caps.isolated {
            return Err(BrowserError::unavailable("remote-isolation-unavailable"));
        }
        let tab = mount
            .snapshot
            .group
            .active_tab_id
            .ok_or_else(|| BrowserError::stale_owner("remote-tab"))?;
        let rect = BrowserRect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
        let ts = crate::browser::store::now_ms();
        RemoteOpenStage::ApplyingLayout.record(app);
        let layout = self.apply_action(
            Some(app),
            &db,
            &state.core.vault,
            LABEL,
            &mount.lease_id,
            mount.epoch,
            &new_id("remote-layout"),
            mount.snapshot.revision,
            BrowserAction::Layout(LayoutAction {
                rect,
                visible: true,
                layout_seq: ts,
            }),
        )?;
        if !layout.accepted {
            return Err(BrowserError::stale_owner("remote-layout"));
        }
        RemoteOpenStage::NavigatingControlledContent.record(app);
        let response = self.apply_action(
            Some(app),
            &db,
            &state.core.vault,
            LABEL,
            &mount.lease_id,
            mount.epoch,
            &new_id("remote-nav"),
            layout.revision,
            BrowserAction::Navigate {
                tab_id: tab,
                url: validated.to_string(),
            },
        )?;
        if !response.accepted {
            return Err(BrowserError::stale_owner("remote-navigation"));
        }
        RemoteOpenStage::CoreAcceptedNavigation.record(app);
        Ok(self.caps().persistent_sites)
    }
    pub(crate) fn remote_resize(&self, w: &tauri::WebviewWindow) -> Result<(), BrowserError> {
        if w.label() != LABEL || !self.owns_event_window(LABEL) || self.scoped_id() != Some(ID) {
            return Err(BrowserError::stale_owner("remote-window"));
        }
        let (width, height) = remote_size(w)?;
        let mut i = self.lock();
        Self::ensure_accepting_locked(&i)?;
        ensure_not_vault_locked(&i)?;
        let layout = i.session.group_for_window(LABEL).map(|g| g.id.clone());
        if let Some(id) = layout
            && let Some(l) = i.session.group_mut(&id).and_then(|g| g.layout.as_mut())
        {
            l.rect = BrowserRect {
                x: 0.0,
                y: 0.0,
                width,
                height,
            };
            let rect = l.rect.clone();
            if let Some(d) = &i.driver {
                d.set_window_layout(LABEL, rect, true)?
            }
        }
        Ok(())
    }
}
fn remote_size(w: &tauri::WebviewWindow) -> Result<(f64, f64), BrowserError> {
    let fail = || BrowserError::unavailable("remote-window-size");
    let scale = w.scale_factor().map_err(|_| fail())?;
    if !scale.is_finite() || scale <= 0. {
        return Err(fail());
    }
    let sz = w.inner_size().map_err(|_| fail())?.to_logical::<f64>(scale);
    if sz.width <= 0. || sz.height <= 0. {
        return Err(fail());
    }
    Ok((sz.width, sz.height))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::{platform::site::SitePaths, tests::harness::Harness};
    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn remote_input_cannot_follow_a_replaced_actor_view_or_navigation() {
        let h = Harness::new();
        let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
        let actor = rt.remote_actor(true).unwrap();
        let driver = Arc::new(Driver::new(actor.paths.clone()));
        let original = || RemoteInputTarget {
            actor: actor.clone(),
            driver: driver.clone(),
            tab: "remote-tab".into(),
            view_epoch: 3,
            nav_id: 7,
        };
        let pinned = original();
        assert!(pinned.matches(&original()));
        let changed = [
            RemoteInputTarget {
                nav_id: 8,
                ..original()
            },
            RemoteInputTarget {
                view_epoch: 4,
                ..original()
            },
            RemoteInputTarget {
                tab: "other".into(),
                ..original()
            },
            RemoteInputTarget {
                driver: Arc::new(Driver::new(actor.paths.clone())),
                ..original()
            },
            RemoteInputTarget {
                actor: rt.remote_actor(true).unwrap(),
                ..original()
            },
        ];
        for next in changed {
            assert!(!pinned.matches(&next));
        }
        assert!(rt.focus_remote_input(pinned).is_err());
    }

    #[test]
    fn remote_is_not_a_shell_identity_or_private_store_and_late_close_cannot_retire_a_new_actor() {
        let h = Harness::new();
        let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
        #[cfg(any(target_os = "linux", windows))]
        {
            assert!(rt.remote_input_target().is_err());
            assert!(!rt.registry.lock().unwrap().services.contains_key(ID));
        }
        let ordinary = rt.service_for(MAIN_WINDOW).unwrap();
        let first = rt.remote_actor(true).unwrap();
        assert!(first.paths.remote_browser());
        assert!(!first.paths.private_browser());
        assert!(rt.service_for(LABEL).is_err());
        assert!(!crate::browser::service::is_trusted_shell_label(LABEL));
        assert_ne!(
            SitePaths::for_profile(&ordinary.paths),
            SitePaths::for_profile(&first.paths)
        );
        assert!(
            !ordinary
                .identity_list()
                .unwrap()
                .identities
                .iter()
                .any(|i| i.id == ID)
        );
        assert!(
            first
                .browser_open(
                    None,
                    &h.db,
                    &h.vault,
                    MAIN_WINDOW,
                    "wrong",
                    None,
                    None,
                    None
                )
                .is_err()
        );
        let mount = first
            .browser_open(
                None,
                &h.db,
                &h.vault,
                LABEL,
                "remote-real",
                None,
                None,
                None,
            )
            .unwrap();
        #[cfg(any(target_os = "linux", windows))]
        assert!(rt.remote_input_target().is_err(), "blank remote page");
        let context = mount.binding.unwrap().context;
        assert_eq!(
            context.kind,
            crate::browser::identity::BrowserContextKind::Remote
        );
        assert!(context.identity_id.is_none());
        let stored = SitePaths::for_profile(&first.paths);
        let second = rt.remote_actor(true).unwrap();
        rt.remote_closed(&first);
        assert!(Arc::ptr_eq(&rt.remote_actor(false).unwrap(), &second));
        assert_eq!(stored, SitePaths::for_profile(&second.paths));
        assert!(
            first
                .browser_snapshot(LABEL, &mount.lease_id, mount.epoch)
                .is_err()
        );
        rt.remote_closed(&second);
        assert!(Arc::ptr_eq(
            &ordinary,
            &rt.service_for(MAIN_WINDOW).unwrap()
        ));
    }
}
