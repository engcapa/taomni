//! A settings review freezes identity IDs, categories, bounds and any broader
//! engine effect. Execution consumes the opaque ticket, never an edited list
//! of targets. Failed pairs alone receive a fresh, independently expiring retry.
use super::*;
use crate::browser::{
    download::DownloadManager, history::HistoryStore, paths, platform::site::SitePaths,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use taomni_browser_routing::clear_scope::{Category, Frozen, Pair, Range};
const TTL: Duration = Duration::from_secs(120);
fn policy(s: &str) -> BrowserError {
    BrowserError::policy_denied(s)
}
fn stale() -> BrowserError {
    BrowserError::stale_owner("clear-review")
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Selection {
    pub revision: u64,
    pub identities: Vec<String>,
    pub categories: Vec<Category>,
    pub range: Range,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Review {
    pub token: String,
    pub pairs: Vec<Pair>,
    pub range: Range,
    pub since: u64,
    pub until: u64,
    pub broader: bool,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Failure {
    pub pair: Pair,
    pub reason: String,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Outcome {
    pub cleared: Vec<Pair>,
    pub failed: Vec<Failure>,
    pub retry: Option<Review>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Targets {
    pub revision: u64,
    pub current: String,
    pub identities: Vec<(String, String)>,
}
pub(super) struct Slot {
    owner: String,
    token: String,
    frozen: Frozen,
    expires: Instant,
}
impl BrowserRuntime {
    fn source(
        &self,
        owner: &str,
    ) -> Result<(Arc<BrowserService>, identity::IdentityDirectorySnapshot), BrowserError> {
        if owner != MAIN_WINDOW {
            return Err(policy("clear-ordinary-settings"));
        }
        let s = self.service_for(owner)?;
        let reg = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        if reg.vault_locked || reg.shutting_down || s.paths.private_browser() {
            return Err(policy("clear-unavailable"));
        }
        drop(reg);
        let d = s.identity_list()?;
        Ok((s, d))
    }
    pub(crate) fn privacy_targets(&self, owner: &str) -> Result<Targets, BrowserError> {
        let _t = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let (s, d) = self.source(owner)?;
        let current = s.scoped_id().ok_or_else(stale)?.to_string();
        Ok(Targets {
            revision: d.revision,
            current,
            identities: d.identities.into_iter().map(|i| (i.id, i.name)).collect(),
        })
    }
    fn reserve_clear(&self, owner: &str, frozen: Frozen) -> Review {
        let token = crate::browser::session::new_id("clear-review");
        let out = Review {
            token: token.clone(),
            pairs: frozen.pairs.clone(),
            range: frozen.range,
            since: frozen.since,
            until: frozen.until,
            broader: frozen.broader,
        };
        self.registry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear = Some(Slot {
            owner: owner.into(),
            token,
            frozen,
            expires: Instant::now() + TTL,
        });
        out
    }
    pub(crate) fn privacy_review(&self, owner: &str, q: Selection) -> Result<Review, BrowserError> {
        let _t = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let (_, d) = self.source(owner)?;
        if d.revision != q.revision {
            return Err(stale());
        }
        let visible = d
            .identities
            .iter()
            .map(|i| i.id.clone())
            .collect::<Vec<_>>();
        let f = Frozen::new(
            self.current_generation(),
            d.revision,
            &visible,
            q.identities,
            q.categories,
            q.range,
            crate::browser::store::now_ms(),
        )
        .map_err(BrowserError::policy_denied)?;
        Ok(self.reserve_clear(owner, f))
    }
    pub(crate) fn privacy_apply(
        &self,
        app: Option<&AppHandle>,
        owner: &str,
        token: &str,
        accept_broader: bool,
    ) -> Result<Outcome, BrowserError> {
        let _t = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let (_, d) = self.source(owner)?;
        let f = {
            let mut r = self.registry.lock().unwrap_or_else(|e| e.into_inner());
            let b = r
                .clear
                .as_ref()
                .filter(|b| {
                    b.owner == owner
                        && b.token == token
                        && b.expires > Instant::now()
                        && b.frozen.generation == r.generation
                        && b.frozen.revision == d.revision
                })
                .ok_or_else(stale)?;
            if b.frozen.broader && !accept_broader {
                return Err(policy("clear-wider-consent"));
            }
            r.clear.take().ok_or_else(stale)?.frozen
        };
        let mut cleared = Vec::new();
        let mut failed = Vec::new();
        let mut native: BTreeMap<String, Result<(), BrowserError>> = BTreeMap::new();
        for pair in &f.pairs {
            let result = self.scope(&pair.identity_id).and_then(|s| {
                if pair.category.native() {
                    native
                        .entry(pair.identity_id.clone())
                        .or_insert_with(|| s.privacy_engine(app))
                        .clone()
                } else {
                    s.privacy_metadata(pair.category, f.since, f.until)
                }
            });
            match result {
                Ok(()) => cleared.push(pair.clone()),
                Err(e) => failed.push(Failure {
                    pair: pair.clone(),
                    reason: e.detail_id.unwrap_or_else(|| "clear-failed".into()),
                }),
            }
        }
        let left = failed.iter().map(|e| e.pair.clone()).collect::<Vec<_>>();
        let retry = f.failed_only(&left).map(|f| self.reserve_clear(owner, f));
        Ok(Outcome {
            cleared,
            failed,
            retry,
        })
    }
}
impl BrowserService {
    fn privacy_engine(self: &Arc<Self>, app: Option<&AppHandle>) -> Result<(), BrowserError> {
        let init = self.lock().init_lock.clone();
        let _single = init.lock().unwrap_or_else(|e| e.into_inner());
        let mut i = self.lock();
        Self::ensure_accepting_locked(&i)?;
        crate::browser::session_ops::ensure_not_vault_locked(&i)?;
        #[cfg(test)]
        if let Some(e) = self.test.lock().unwrap().clear_site_error.clone() {
            return Err(e);
        }
        // Cleanup of an unopened ordinary actor must not mount a page, apply
        // a proxy, open a network connection, or consume its pending checkpoint.
        if let Some(driver) = i.driver.as_ref() {
            self.clear_driver_site_data(driver)?;
        } else if let Some(app) = app {
            let d = crate::browser::driver::Driver::new(self.paths.clone());
            d.attach(app.clone(), Arc::new(|_, _| {}));
            d.clear_site_data()?;
        } else {
            SitePaths::for_profile(&self.paths).remove()?;
        }
        i.session.bump();
        self.push_snapshots_for_leases(&mut i);
        drop(i);
        self.flush();
        Ok(())
    }
    fn privacy_metadata(
        self: &Arc<Self>,
        cat: Category,
        since: u64,
        until: u64,
    ) -> Result<(), BrowserError> {
        let init = self.lock().init_lock.clone();
        let _single = init.lock().unwrap_or_else(|e| e.into_inner());
        let mut i = self.lock();
        Self::ensure_accepting_locked(&i)?;
        crate::browser::session_ops::ensure_not_vault_locked(&i)?;
        match cat {
            Category::History | Category::Restore => {
                let operation = |h: &mut HistoryStore| {
                    if cat == Category::History {
                        h.clear_history_range(since, until)?;
                        Ok(false)
                    } else {
                        h.clear_restore_range(since, until)
                    }
                };
                let removed = if let Some(h) = i.history.as_mut() {
                    operation(h)?
                } else {
                    let dir = paths::private_dir(&self.paths);
                    if !paths::ensure_beneath(&self.paths.data, &dir, false)? {
                        return Ok(());
                    }
                    let db = paths::browsing_db_path(&self.paths);
                    match std::fs::symlink_metadata(db) {
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                        Ok(m) if m.is_file() && !crate::plugin::data_contract::is_link(&m) => {
                            operation(&mut HistoryStore::open_for_clear(&self.paths)?)?
                        }
                        _ => return Err(BrowserError::storage("history-open")),
                    }
                };
                if cat == Category::History {
                    i.history_cleared(since, until);
                }
                if removed {
                    i.pending = None;
                    i.prompt_dismissed = false;
                }
            }
            Category::DownloadRecords => {
                if let Some(d) = &i.download {
                    d.clear_completed_range(since, until)?
                } else {
                    DownloadManager::clear_cold_range(&self.paths, since, until)?
                }
            }
            Category::SitePermissions | Category::ExternalApps => {
                self.clear_site_rule_category(&mut i, since, until, cat == Category::ExternalApps)?
            }
            Category::ProjectGrants => {
                self.clear_projects(&mut i, since, until)?;
            }
            Category::Cookies | Category::Cache => return Err(policy("clear-engine-review")),
        }
        i.session.bump();
        self.push_snapshots_for_leases(&mut i);
        drop(i);
        self.flush();
        Ok(())
    }
}
#[cfg(test)]
mod tests;
