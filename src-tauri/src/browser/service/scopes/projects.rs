//! Bind OS consent to the real physical actor and, for an open document,
//! its existing mount, foreground tab and exact live resource generation.
use super::*;
use crate::browser::{
    local::{
        LocalOpened, LocalService,
        project::{Authority, Row},
    },
    session_ops,
};
use serde::Deserialize;
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Subject {
    pub tab_id: String,
    pub token: String,
    pub lease_id: String,
    pub epoch: u64,
}
pub(crate) struct Review {
    pub service: Arc<BrowserService>,
    pub generation: String,
    pub name: String,
    pub private: bool,
}
impl BrowserRuntime {
    fn project_actor(
        &self,
        owner: &str,
        subject: Option<&Subject>,
    ) -> Result<Review, BrowserError> {
        if subject.is_none() && owner != MAIN_WINDOW {
            return Err(BrowserError::policy_denied("project-settings-window"));
        }
        let s = self.service_for(owner)?;
        let reg = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        if reg.shutting_down || reg.vault_locked {
            return Err(BrowserError::unavailable("project-scope"));
        }
        let generation = reg.generation.clone();
        drop(reg);
        let private = s.paths.private_browser();
        let id = s
            .scoped_id()
            .ok_or_else(|| BrowserError::stale_owner("project-identity"))?;
        let name = if private {
            if subject.is_none() {
                return Err(BrowserError::policy_denied("project-private-settings"));
            }
            String::new()
        } else {
            s.identity_list()?
                .identities
                .into_iter()
                .find(|i| i.id == id)
                .ok_or_else(|| BrowserError::stale_owner("project-identity"))?
                .name
        };
        let i = s.lock();
        BrowserService::ensure_accepting_locked(&i)?;
        session_ops::ensure_not_vault_locked(&i)?;
        if let Some(q) = subject {
            let mount = session_ops::validate_lease(&i.session, owner, &q.lease_id, q.epoch)?;
            let local = i
                .session
                .group(&mount.group_id)
                .filter(|g| g.active_tab_id.as_deref() == Some(q.tab_id.as_str()))
                .and_then(|g| g.tabs.iter().find(|t| t.id == q.tab_id))
                .and_then(|t| t.local.as_ref())
                .filter(|l| {
                    !l.needs_open
                        && !matches!(l.source.as_str(), "mail-attachment" | "remote-temp")
                        && l.preview.as_ref().is_some_and(|p| p.token == q.token)
                });
            if local.is_none() {
                return Err(BrowserError::stale_owner("project-document"));
            }
            session_ops::ensure_unlocked(&i, &q.tab_id)?;
        }
        drop(i);
        Ok(Review {
            service: s,
            generation,
            name,
            private,
        })
    }
    pub(crate) fn project_review(
        &self,
        owner: &str,
        subject: Option<&Subject>,
    ) -> Result<Review, BrowserError> {
        let _t = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        self.project_actor(owner, subject)
    }
    pub(crate) fn add_project(
        &self,
        owner: &str,
        subject: Option<&Subject>,
        review: &Review,
        authority: Authority,
    ) -> Result<(), BrowserError> {
        let _t = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let current = self.project_actor(owner, subject)?;
        if !Arc::ptr_eq(&current.service, &review.service)
            || current.generation != review.generation
            || current.name != review.name
        {
            return Err(BrowserError::stale_owner("project-review"));
        }
        let s = current.service;
        let local = s.local_service();
        let mut i = s.lock();
        if let Some(q) = subject {
            let lease = session_ops::validate_lease(&i.session, owner, &q.lease_id, q.epoch)?;
            let group = i
                .session
                .group(&lease.group_id)
                .ok_or_else(|| BrowserError::stale_owner("project-document"))?;
            if group.active_tab_id.as_deref() != Some(q.tab_id.as_str()) {
                return Err(BrowserError::stale_owner("project-document"));
            }
            session_ops::ensure_unlocked(&i, &q.tab_id)?;
        }
        let change = local.add_project(
            owner,
            subject.map(|q| (q.tab_id.as_str(), q.token.as_str())),
            authority,
        )?;
        if let Some(c) = change {
            s.project_snapshot(&mut i, [c]);
        }
        drop(i);
        s.flush();
        Ok(())
    }
    pub(crate) fn preview_network_origin(
        &self,
        owner: &str,
        q: &Subject,
        review: &Review,
        origin: Option<&str>,
    ) -> Result<(), BrowserError> {
        let _t = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let curr = self.project_actor(owner, Some(q))?;
        if !Arc::ptr_eq(&curr.service, &review.service)
            || curr.generation != review.generation
            || curr.name != review.name
        {
            return Err(BrowserError::stale_owner("preview-network-subject"));
        }
        let s = curr.service;
        let local = s.local_service();
        let mut i = s.lock();
        let lease = session_ops::validate_lease(&i.session, owner, &q.lease_id, q.epoch)?;
        if i.session
            .group(&lease.group_id)
            .and_then(|g| g.active_tab_id.as_deref())
            != Some(q.tab_id.as_str())
        {
            return Err(BrowserError::stale_owner("preview-network-subject"));
        }
        session_ops::ensure_unlocked(&i, &q.tab_id)?;
        let updated = local.set_development_origin(owner, &q.tab_id, &q.token, origin)?;
        s.project_snapshot(&mut i, [updated]);
        drop(i);
        s.flush();
        Ok(())
    }
    pub(crate) fn project_rows(&self, owner: &str) -> Result<Vec<Row>, BrowserError> {
        let _t = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        self.project_actor(owner, None)?
            .service
            .local_service()
            .project_rows()
    }
    pub(crate) fn revoke_project(&self, owner: &str, id: &str) -> Result<(), BrowserError> {
        let _t = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let s = self.project_actor(owner, None)?.service;
        let l = s.local_service();
        let mut i = s.lock();
        let changes = l.remove_projects(|r| r.id == id)?;
        s.project_snapshot(&mut i, changes);
        drop(i);
        s.flush();
        Ok(())
    }
}
impl BrowserService {
    pub(super) fn project_snapshot(
        &self,
        i: &mut Inner,
        changes: impl IntoIterator<Item = LocalOpened>,
    ) {
        for c in changes {
            if let Some(t) = i.session.tab_mut(&c.tab_id)
                && let Some(l) = &mut t.local
            {
                l.apply_opened(&c, None, None);
                t.nav_id = t.nav_id.saturating_add(1);
            }
        }
        i.session.bump();
        self.push_snapshots_for_leases(i);
    }
    pub(super) fn clear_projects(
        &self,
        i: &mut Inner,
        since: u64,
        until: u64,
    ) -> Result<(), BrowserError> {
        let local = i
            .local
            .get_or_insert_with(|| Arc::new(LocalService::new(self.paths.clone())))
            .clone();
        let changes = local.remove_projects(|r| r.since >= since && r.since <= until)?;
        self.project_snapshot(i, changes);
        Ok(())
    }
}
