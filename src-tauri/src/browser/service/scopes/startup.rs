use super::*;
use taomni_browser_routing::startup::{Effect, StartupMode, decide};
pub(super) struct Boot {
    pub(super) id: String,
    pub(super) mode: StartupMode,
    pub(super) done: bool,
}
impl BrowserRuntime {
    pub(crate) fn run_startup(
        &self,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        lease: &str,
        epoch: u64,
        dismiss: bool,
    ) -> Result<String, BrowserError> {
        let _transition = self.transition.lock().unwrap_or_else(|p| p.into_inner());
        let service = self.service_for(MAIN_WINDOW)?;
        let snapshot = service.browser_snapshot(MAIN_WINDOW, lease, epoch)?;
        let (mode, ordinary) = {
            let mut reg = self.registry.lock().unwrap_or_else(|p| p.into_inner());
            let Some(boot) = reg.startup.as_mut() else {
                return Ok("none".into());
            };
            if boot.done {
                return Ok("none".into());
            }
            if dismiss || service.scoped_id() != Some(boot.id.as_str()) {
                boot.done = true;
                return Ok("none".into());
            }
            (boot.mode, snapshot.group.window_label == MAIN_WINDOW)
        };
        let i = service.lock();
        let ready = matches!(i.route, RouteState::Ready(_))
            && !i.site_clear_pending
            && !i.down
            && !i.exiting;
        let isolation = i
            .driver
            .as_ref()
            .is_some_and(|d| d.caps().isolated && d.caps().persistent_sites);
        let unlocked = !i.vault_locked
            && vault
                .status()
                .is_ok_and(|v| matches!(v.state, crate::vault::VaultStateKind::Unlocked));
        let pending = snapshot
            .pending_restore
            .as_ref()
            .filter(|p| p.total_restorable > 0);
        let blank = snapshot
            .group
            .tabs
            .iter()
            .all(|tab| tab.phase == TabPhase::Blank && tab.kind == TabKind::Web);
        let effect = decide(
            mode,
            ordinary,
            blank,
            pending.is_some(),
            unlocked,
            isolation,
            ready,
        );
        drop(i);
        match effect {
            Effect::Choose => return Ok("choose".into()),
            Effect::Blocked => return Ok("blocked".into()),
            Effect::Restore | Effect::Defer => {
                let action = if effect == Effect::Restore {
                    BrowserAction::SessionRestore {
                        generation: pending.map(|p| p.generation),
                    }
                } else {
                    BrowserAction::SessionDefer
                };
                let r = service.apply_action(
                    app,
                    db,
                    vault,
                    MAIN_WINDOW,
                    lease,
                    epoch,
                    &identity::new_id("startup"),
                    snapshot.revision,
                    action,
                )?;
                if !r.accepted {
                    return Ok("blocked".into());
                }
            }
            Effect::None => {}
        }
        if let Some(boot) = self
            .registry
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .startup
            .as_mut()
        {
            boot.done = true
        }
        Ok("none".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::tests::harness::Harness;
    #[test]
    fn choice_applies_to_the_next_process_and_never_reopens_another_identity() {
        let h = Harness::new();
        let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
        let a = rt
            .open_window(
                None,
                &h.db,
                &h.vault,
                MAIN_WINDOW,
                "boot-a",
                None,
                None,
                None,
            )
            .unwrap();
        let dir = rt
            .service_for(MAIN_WINDOW)
            .unwrap()
            .identity_list()
            .unwrap();
        let changed = rt
            .apply_directory(
                None,
                MAIN_WINDOW,
                "set-boot",
                dir.revision,
                identity::IdentityAction::SetStartup {
                    mode: StartupMode::ChooseIdentity,
                },
            )
            .unwrap();
        assert!(changed.accepted);
        assert_eq!(
            rt.run_startup(None, &h.db, &h.vault, &a.lease_id, a.epoch, false)
                .unwrap(),
            "none"
        );
        let next = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
        let b = next
            .open_window(
                None,
                &h.db,
                &h.vault,
                MAIN_WINDOW,
                "boot-b",
                None,
                None,
                None,
            )
            .unwrap();
        assert!(
            next.run_startup(None, &h.db, &h.vault, "obsolete", b.epoch, false)
                .is_err()
        );
        assert_eq!(
            next.run_startup(None, &h.db, &h.vault, &b.lease_id, b.epoch, false)
                .unwrap(),
            "choose"
        );
        assert_eq!(
            next.run_startup(None, &h.db, &h.vault, &b.lease_id, b.epoch, true)
                .unwrap(),
            "none"
        );
        assert_eq!(
            next.run_startup(None, &h.db, &h.vault, &b.lease_id, b.epoch, false)
                .unwrap(),
            "none"
        );
        assert_eq!(next.all_services().len(), 1);
        let snapshot = next
            .service_for(MAIN_WINDOW)
            .unwrap()
            .browser_snapshot(MAIN_WINDOW, &b.lease_id, b.epoch)
            .unwrap();
        assert!(
            snapshot
                .group
                .tabs
                .iter()
                .all(|t| t.phase == TabPhase::Blank)
        );
    }
}
