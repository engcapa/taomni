//! Prepare one trusted global proxy change over every live identity. Only the
//! active identity's ordinary leave labels appear in the shell. Inactive
//! views contribute anonymous impact counts, not history, URLs or tab IDs.
use super::*;
use crate::proxy::AppProxyConfig;
use std::{path::Path, time::Instant};
use taomni_browser_routing::change_review::ScopeSet;
fn collect(
    services: &[Arc<BrowserService>],
    guards: &[std::sync::MutexGuard<'_, Inner>],
    db: &Connection,
    planned: Option<&AppProxyConfig>,
    path: &Path,
    foreground: &str,
) -> Result<(ScopeSet, BrowserLeaveRequirement), BrowserError> {
    let mut set = vec![];
    let mut combined = BrowserLeaveRequirement {
        token: String::new(),
        state: "allowed".into(),
        items: vec![],
        rebuild_views: vec![],
        platform_leave_supported: true,
    };
    for (s, i) in services.iter().zip(guards) {
        let id = s
            .scoped_id()
            .ok_or_else(|| BrowserError::unavailable("identity-context"))?;
        let r = s
            .app_proxy_preflight_requirement(i, db, planned, Some(path))?
            .ok_or_else(|| BrowserError::stale_owner("proxy-preflight-stale"))?;
        set.push((id.to_string(), r.token));
        combined.platform_leave_supported &= r.platform_leave_supported;
        if r.state == "unknown" || (r.state == "needs-confirm" && combined.state != "unknown") {
            combined.state = r.state
        }
        if id == foreground {
            combined.items.extend(r.items);
            combined.rebuild_views.extend(r.rebuild_views)
        } else {
            for _ in r.items {
                combined.items.push(BrowserLeaveItem {
                    tab_id: format!("private-page-{}", combined.items.len()),
                    source: String::new(),
                });
            }
            for _ in r.rebuild_views {
                combined
                    .rebuild_views
                    .push(format!("private-view-{}", combined.rebuild_views.len()));
            }
        }
    }
    Ok((
        ScopeSet::new(set).ok_or_else(|| BrowserError::stale_owner("proxy-contexts"))?,
        combined,
    ))
}
fn ordered(reg: &Registry) -> Vec<Arc<BrowserService>> {
    let mut v = reg.services.values().cloned().collect::<Vec<_>>();
    v.sort_by(|a, b| a.scoped_id().cmp(&b.scoped_id()));
    v
}
impl BrowserRuntime {
    pub(crate) fn proxy_preflight_all(
        &self,
        caller: &str,
        db: &Connection,
        planned: Option<&AppProxyConfig>,
        expected: Option<&AppProxyConfig>,
        path: &Path,
    ) -> Result<Option<BrowserLeaveRequirement>, BrowserError> {
        if caller != MAIN_WINDOW {
            return Err(BrowserError::policy_denied("proxy-settings-owner"));
        }
        let _transition = self.transition.lock().unwrap_or_else(|p| p.into_inner());
        let active = self.service_for(caller)?;
        let foreground = active
            .scoped_id()
            .ok_or_else(|| BrowserError::unavailable("identity-context"))?;
        let current = AppProxyConfig::load_strict(&path.to_owned())
            .map_err(|_| BrowserError::storage("proxy-config-read"))?;
        if expected.is_some_and(|e| e != &current) {
            return Err(BrowserError::stale_owner("proxy-preflight-stale"));
        }
        let mut reg = self.registry.lock().unwrap_or_else(|p| p.into_inner());
        let services = ordered(&reg);
        let locks = services.iter().map(|s| s.lock()).collect::<Vec<_>>();
        let (set, mut impact) = collect(&services, &locks, db, planned, path, foreground)?;
        impact.token = reg.proxy_reviews.issue_or_reuse(
            identity::new_id("proxy-review"),
            caller,
            set,
            Instant::now(),
        );
        Ok(Some(impact))
    }
    pub(crate) fn save_proxy_all(
        &self,
        caller: &str,
        db: &Connection,
        config: &AppProxyConfig,
        path: &Path,
        token: Option<&str>,
    ) -> Result<bool, String> {
        if caller != MAIN_WINDOW {
            return Err("proxy-settings-owner".into());
        }
        let _transition = self.transition.lock().unwrap_or_else(|p| p.into_inner());
        self.save_proxy_locked(caller, db, config, path, token)
    }
    pub(crate) fn save_proxy_locked(
        &self,
        caller: &str,
        db: &Connection,
        config: &AppProxyConfig,
        path: &Path,
        token: Option<&str>,
    ) -> Result<bool, String> {
        if caller != MAIN_WINDOW {
            return Err("proxy-settings-owner".into());
        }
        let active = self.service_for(caller).map_err(|_| "identity-context")?;
        let foreground = active.scoped_id().ok_or("identity-context")?;
        let mut reg = self.registry.lock().unwrap_or_else(|p| p.into_inner());
        let services = ordered(&reg);
        let locks = services.iter().map(|s| s.lock()).collect::<Vec<_>>();
        let current = AppProxyConfig::load_strict(&path.to_owned())?;
        if config == &current {
            return Ok(false);
        }
        let (set, _) = collect(&services, &locks, db, Some(config), path, foreground)
            .map_err(|_| "proxy-preflight-stale".to_owned())?;
        if !reg.proxy_reviews.consume(
            token.ok_or("proxy-preflight-stale")?,
            caller,
            &set,
            Instant::now(),
        ) {
            return Err("proxy-preflight-stale".into());
        }
        config.save(&path.to_owned()).map_err(|e| e.to_string())?;
        Ok(true)
    }
}
