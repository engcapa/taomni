//! A profile-wide exit transaction. Individual actors still own every native
//! leave probe, editor decision, lease and user-directed discard receipt.
use super::*;
use serde_json::{Value, json};
use std::collections::HashSet;
mod projection;
#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(super) struct Member {
    service: Arc<BrowserService>,
    tabs: HashSet<String>,
    private_keys: Vec<String>,
}
#[derive(Clone)]
pub(super) struct Batch {
    id: String,
    generation: String,
    main: String,
    private_approved: bool,
    members: Vec<Member>,
}
fn stale() -> BrowserError {
    BrowserError::stale_owner("close-stale")
}
impl Batch {
    fn cancel(&self) {
        for m in &self.members {
            let _ = m.service.exit_cancel(&self.id);
        }
    }
    fn matches(&self, r: &Registry, main: Option<&str>) -> bool {
        self.generation == r.generation
            && Some(self.main.as_str()) == main
            && self.members.len() == r.services.len()
            && self.members.iter().all(|m| {
                m.service
                    .scoped_id()
                    .and_then(|id| r.services.get(id))
                    .is_some_and(|s| Arc::ptr_eq(s, &m.service))
            })
    }
}
impl BrowserRuntime {
    pub(crate) fn has_exit_batch(&self, operation: &str) -> bool {
        self.exit_batch(operation).is_ok()
    }

    fn exit_batch(&self, op: &str) -> Result<Batch, BrowserError> {
        let r = self.registry.lock().unwrap_or_else(|p| p.into_inner());
        r.exit
            .as_ref()
            .filter(|b| b.id == op && b.matches(&r, self.selected(MAIN_WINDOW).as_deref()))
            .cloned()
            .ok_or_else(stale)
    }
    fn drop_batch(&self, op: &str) {
        let b = {
            let mut r = self.registry.lock().unwrap_or_else(|p| p.into_inner());
            if r.exit.as_ref().is_some_and(|b| b.id == op) {
                r.exit.take()
            } else {
                None
            }
        };
        if let Some(b) = b {
            b.cancel();
        }
    }
    pub(crate) fn exit_prepare(
        &self,
        app: Option<&AppHandle>,
        docs: &[LocalDocSnapshot],
    ) -> Result<BrowserApplyResult, BrowserError> {
        let _switch = self.transition.lock().unwrap_or_else(|p| p.into_inner());
        let main = self.service_for(MAIN_WINDOW)?;
        let mut actors = self.all_services();
        actors.sort_by(|a, b| a.scoped_id().cmp(&b.scoped_id()));
        let old = self
            .registry
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .exit
            .take();
        if let Some(old) = old {
            old.cancel();
        }
        let mut b = Batch {
            id: new_id("exit"),
            main: main.scoped_id().ok_or_else(stale)?.to_owned(),
            generation: self.current_generation(),
            private_approved: true,
            members: Vec::new(),
        };
        let mut results = vec![];
        let result = (|| {
            let mut unique = HashSet::new();
            for s in actors {
                let owns = Arc::ptr_eq(&s, &main);
                if let Some(a) = app {
                    s.attach_app(a);
                }
                let prepared = s.exit_prepare_scoped(docs, Some(&b.id), owns)?;
                let mut payload = prepared.result.ok_or_else(stale)?;
                if s.paths.private_browser() {
                    // A private context can have an engine-generated main placeholder,
                    // never a real main editor. Do not project even its title or tab ID.
                    if projection::list(&payload, "items")
                        .iter()
                        .any(|v| v.get("local").is_some() || v["phase"] != "blank")
                    {
                        let _ = s.exit_cancel(&b.id);
                        return Err(BrowserError::unavailable("exit-window-unavailable"));
                    }
                    for field in ["items", "dirty", "tabIds", "leave"] {
                        payload[field] = json!([]);
                    }
                    payload["destructive"] = json!(false);
                }
                let ids = projection::list(&payload, "tabIds")
                    .iter()
                    .map(|v| v.as_str().ok_or_else(stale).map(str::to_owned))
                    .collect::<Result<HashSet<_>, _>>()?;
                let private_keys = if s.paths.private_browser() {
                    BrowserService::private_exit_keys(&s.lock())
                } else {
                    vec![]
                };
                if !private_keys.is_empty() {
                    b.private_approved = false;
                }
                b.members.push(Member {
                    service: s,
                    tabs: ids.clone(),
                    private_keys,
                });
                if ids.iter().any(|id| !unique.insert(id.clone())) {
                    return Err(stale());
                }
                results.push((owns, prepared.revision, payload));
            }
            let mut out = projection::prepare(results)?;
            out.result.as_mut().ok_or_else(stale)?["privatePending"] = json!(
                b.members
                    .iter()
                    .map(|m| m.private_keys.len())
                    .sum::<usize>()
            );
            let mut r = self.registry.lock().unwrap_or_else(|p| p.into_inner());
            if !b.matches(&r, self.selected(MAIN_WINDOW).as_deref()) || r.shutting_down {
                return Err(stale());
            }
            r.exit = Some(b.clone());
            Ok(out)
        })();
        if result.is_err() {
            b.cancel();
        }
        result
    }
    /// The native IPC calls this only after the trusted whole-app dialog.
    pub(crate) fn confirm_private_exit(&self, op: &str) -> Result<(), BrowserError> {
        let _switch = self.transition.lock().unwrap_or_else(|p| p.into_inner());
        let batch = self.exit_batch(op)?;
        if batch.members.iter().any(|m| {
            m.service.paths.private_browser()
                && BrowserService::private_exit_keys(&m.service.lock()) != m.private_keys
        }) {
            return Err(stale());
        }
        let mut r = self.registry.lock().unwrap_or_else(|p| p.into_inner());
        r.exit
            .as_mut()
            .filter(|b| b.id == op)
            .ok_or_else(stale)?
            .private_approved = true;
        Ok(())
    }
    pub(crate) fn exit_commit(
        &self,
        op: &str,
        decisions: &[LocalDocDecision],
        leave: &[String],
    ) -> Result<BrowserApplyResult, BrowserError> {
        let _switch = self.transition.lock().unwrap_or_else(|p| p.into_inner());
        let result = (|| {
            let b = self.exit_batch(op)?;
            if decisions
                .iter()
                .any(|v| !b.members.iter().any(|m| m.tabs.contains(&v.tab_id)))
                || leave
                    .iter()
                    .any(|id| !b.members.iter().any(|m| m.tabs.contains(id)))
            {
                return Err(BrowserError::policy_denied("close-decision-target"));
            }
            // The sorted physical actor locks cover BOTH passes. No confirmed actor
            // can release its guard if a later actor is pending, stale or cancelled.
            let mut guards = b
                .members
                .iter()
                .map(|m| m.service.lock())
                .collect::<Vec<_>>();
            let mut frozen = Vec::new();
            let mut result = None;
            for (m, inner) in b.members.iter().zip(&mut guards) {
                if !b.private_approved
                    || (m.service.paths.private_browser()
                        && BrowserService::private_exit_keys(inner) != m.private_keys)
                {
                    return Err(stale());
                }
                let own = decisions
                    .iter()
                    .filter(|v| m.tabs.contains(&v.tab_id))
                    .cloned()
                    .collect::<Vec<_>>();
                let confirm = leave
                    .iter()
                    .filter(|id| m.tabs.contains(*id))
                    .cloned()
                    .collect::<Vec<_>>();
                let out = m
                    .service
                    .inspect_exit_commit(inner, op, &own, &confirm, false)?;
                if out.result.as_ref().and_then(|r| r["mode"].as_str()) != Some("confirmed") {
                    return Ok(out);
                }
                frozen.push(m.service.freeze_exit_batch(op).ok_or_else(stale)?);
                if m.service.scoped_id() == Some(b.main.as_str()) {
                    result = Some(out);
                }
            }
            let result = result.ok_or_else(stale)?;
            for ((m, inner), batch) in b.members.iter().zip(&mut guards).zip(&frozen) {
                m.service.seal_exit_batch(inner, batch);
            }
            Ok(result)
        })();
        // Flush cancellation events after releasing all physical actor locks.
        for s in self.all_services() {
            s.flush();
        }
        if result.is_err()
            || result
                .as_ref()
                .is_ok_and(|r| r.result.as_ref().is_some_and(|p| p["cancelled"] == true))
        {
            self.drop_batch(op);
        }
        result
    }
    pub(crate) fn exit_cancel(
        &self,
        caller: &str,
        op: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let _switch = self.transition.lock().unwrap_or_else(|p| p.into_inner());
        let s = self.service_for(caller)?;
        if caller != MAIN_WINDOW && !s.participates_in_exit(caller, op) {
            return Err(BrowserError::policy_denied("exit-owner"));
        }
        let rev = s.lock().session.revision;
        self.drop_batch(op);
        Ok(BrowserApplyResult::with_result(
            rev,
            json!({"operationId":op,"cancelled":true,"closedTabs":[]}),
        ))
    }
    pub(crate) async fn recheck_exit(&self, op: &str) -> Result<(), String> {
        let b = self.exit_batch(op).map_err(|_| "browser-exit-stale")?;
        let checks = b.members.iter().map(|m| m.service.recheck_exit(op));
        if let Err(e) = futures::future::try_join_all(checks).await {
            self.drop_batch(op);
            return Err(e);
        }
        Ok(())
    }
    pub(crate) fn prepare_for_exit(&self, app: &AppHandle, op: Option<&str>) -> Result<(), String> {
        let _switch = self.transition.lock().unwrap_or_else(|p| p.into_inner());
        let (mut actors, batch) = {
            let mut r = self.registry.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(id) = op
                && !r.exit.as_ref().is_some_and(|b| {
                    b.id == id && b.matches(&r, self.selected(MAIN_WINDOW).as_deref())
                })
            {
                return Err("browser-exit-stale".into());
            }
            if r.shutting_down {
                return Err("browser-exit-busy".into());
            }
            r.shutting_down = true;
            (
                r.services.values().cloned().collect::<Vec<_>>(),
                r.exit.clone(),
            )
        };
        actors.sort_by(|a, b| a.scoped_id().cmp(&b.scoped_id()));
        let freeze = (|| {
            let mut guards = actors.iter().map(|s| s.lock()).collect::<Vec<_>>();
            for (s, i) in actors.iter().zip(&guards) {
                if let Some(b) = batch.as_ref().filter(|_| op.is_some())
                    && s.paths.private_browser()
                    && (!b.private_approved
                        || !b.members.iter().any(|m| {
                            Arc::ptr_eq(s, &m.service)
                                && m.private_keys == BrowserService::private_exit_keys(i)
                        }))
                {
                    return Err("browser-exit-stale".into());
                }
                if let Some(id) = op {
                    let f = i.exit_finalize.as_ref().ok_or("browser-exit-stale")?;
                    if f.operation_id != id
                        || f.phase != ExitFinalizePhase::Checking
                        || !f.pending.is_empty()
                        || f.leases != BrowserService::exit_leases(i)
                        || f.revision != i.session.revision
                    {
                        return Err("browser-exit-stale".to_string());
                    }
                } else if has_exit_risk(i)
                    || (s.paths.private_browser()
                        && !BrowserService::private_exit_keys(i).is_empty())
                {
                    return Err("browser-exit-approval-required".to_string());
                }
            }
            for i in &mut guards {
                i.exiting = true;
            }
            Ok(())
        })();
        let result = freeze.and_then(|_| {
            for s in &actors {
                s.attach_app(app);
                s.prepare_exit_inner()?;
            }
            Ok(())
        });
        if let Err(e) = result {
            self.resume_after_refused_exit();
            if let Some(id) = op {
                self.drop_batch(id);
            }
            return Err(e);
        }
        Ok(())
    }
    pub(crate) fn ensure_unguarded_safe(&self) -> Result<(), String> {
        if self.all_services().iter().any(|s| {
            let i = s.lock();
            has_exit_risk(&i)
                || (s.paths.private_browser() && !BrowserService::private_exit_keys(&i).is_empty())
        }) {
            Err("browser-exit-approval-required".into())
        } else {
            Ok(())
        }
    }
    pub(crate) fn resume_after_refused_exit(&self) {
        for s in self.all_services() {
            s.resume_after_refused_exit();
        }
        self.registry
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .shutting_down = false;
    }
    pub(crate) fn finalize_actors(&self) -> Vec<(Arc<BrowserService>, String)> {
        self.all_services()
            .into_iter()
            .filter_map(|s| s.request_exit_finalize().map(|id| (s, id)))
            .collect()
    }
}

fn has_exit_risk(i: &Inner) -> bool {
    i.session.groups.iter().any(|g| {
        g.tabs.iter().any(|t| {
            t.local.is_some()
                || matches!(
                    t.phase,
                    TabPhase::Ready | TabPhase::Loading | TabPhase::Stopped
                )
        })
    })
}
