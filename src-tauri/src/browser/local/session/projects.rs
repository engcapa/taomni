//! Serialize project changes with tab token replacement and pending grants.
use super::*;
use crate::browser::local::{
    project::{self, Authority, Row},
    runtime::SessionRoot,
};
use crate::browser::model::BrowserError;
struct Replacement {
    opened: LocalOpened,
    previous: Option<Arc<LocalSession>>,
}

impl Replacement {
    fn finish(self) -> LocalOpened {
        if let Some(old) = self.previous {
            old.cancel_network();
        }
        self.opened
    }
}

fn rekey(i: &mut ServiceInner, s: &LocalSession, root: Arc<SessionRoot>) -> Replacement {
    replace_scope(i, s, root, s.network.as_ref().map(Network::renew))
}
fn replace_scope(
    i: &mut ServiceInner,
    s: &LocalSession,
    root: Arc<SessionRoot>,
    network: Option<Network>,
) -> Replacement {
    let next = Arc::new(LocalSession {
        token: new_token(),
        nonce: new_token(),
        document_generation: next_generation(i),
        tab_id: s.tab_id.clone(),
        owner_window: s.owner_window.clone(),
        profile_generation: s.profile_generation.clone(),
        entry_path: s.entry_path.clone(),
        entry_name: s.entry_name.clone(),
        entry_display: s.entry_display.clone(),
        entry_identity: s.entry_identity.clone(),
        base_root: s.base_root.clone(),
        root,
        associated: Default::default(),
        source: s.source,
        read_only_reason: s.read_only_reason.clone(),
        allow_scripts: s.allow_scripts,
        allow_network: s.allow_network,
        proxy_mode: s.proxy_mode.clone(),
        network,
    });
    Replacement {
        previous: i.install(&s.tab_id, next.clone()),
        opened: opened_from_session(&next),
    }
}
impl LocalService {
    /// Never enlarge a temporary attachment grant, revive a retired token or
    /// attach a new exception to work still using the prior subject.
    pub(crate) fn set_development_origin(
        &self,
        owner: &str,
        tab: &str,
        token: &str,
        raw: Option<&str>,
    ) -> Result<LocalOpened, BrowserError> {
        let mut i = self.scope.active()?;
        let s = current_tab(&i, tab, owner)?;
        if s.token != token || s.source.is_temp() || !s.allow_network {
            return Err(grant::stale("preview-network-subject"));
        }
        let net = s
            .network
            .as_ref()
            .ok_or_else(|| grant::stale("preview-network-subject"))?;
        let origin = raw
            .map(crate::browser::local::network_scope::development_origin)
            .transpose()
            .map_err(|_| grant::policy("preview-network-origin"))?;
        let network = net.with_origin(origin);
        let replaced = replace_scope(&mut i, &s, s.root.clone(), Some(network));
        drop(i);
        Ok(replaced.finish())
    }

    pub(crate) fn project_rows(&self) -> Result<Vec<Row>, BrowserError> {
        let i = self.scope.active()?;
        let mut rows = project::load(&self.paths)?
            .iter()
            .map(Authority::row)
            .collect::<Vec<_>>();
        for s in i.sessions.values() {
            if let SessionRoot::Project { scope, .. } = s.root.as_ref()
                && !scope.remember
            {
                rows.push(scope.row())
            }
        }
        rows.sort_by(|a, b| a.path.cmp(&b.path).then(a.id.cmp(&b.id)));
        Ok(rows)
    }
    pub(crate) fn add_project(
        &self,
        owner: &str,
        tab: Option<(&str, &str)>,
        mut scope: Authority,
    ) -> Result<Option<LocalOpened>, BrowserError> {
        let mut i = self.scope.active()?;
        let paths = &self.paths;
        let current = tab
            .map(|(id, token)| {
                let s = current_tab(&i, id, owner)?;
                if s.token != token || s.source.is_temp() {
                    return Err(grant::stale("project-document"));
                }
                Ok(s)
            })
            .transpose()?;
        if !scope.remember && current.is_none() {
            return Err(grant::policy("project-once-needs-document"));
        }
        scope.reopen(paths)?;
        let mut rows = if scope.remember {
            project::load(paths)?
        } else {
            vec![]
        };
        if let Some(r) = rows
            .iter()
            .find(|r| r.row().path == scope.row().path && r.reopen(paths).is_ok())
        {
            scope = r.clone()
        }
        let root = current
            .as_ref()
            .map(|s| scope.root(paths, &s.entry_path, &s.entry_identity))
            .transpose()?;
        if scope.remember && !rows.iter().any(|r| r.id == scope.id) {
            rows.retain(|r| r.row().path != scope.row().path);
            rows.push(scope);
            project::save(paths, &rows)?;
        }
        let replaced = current
            .zip(root)
            .map(|(s, r)| rekey(&mut i, &s, Arc::new(r)));
        drop(i);
        Ok(replaced.map(Replacement::finish))
    }
    pub(crate) fn remove_projects(
        &self,
        selected: impl Fn(&Row) -> bool,
    ) -> Result<Vec<LocalOpened>, BrowserError> {
        let mut i = self.scope.active()?;
        let mut rows = project::load(&self.paths)?;
        let before = rows.len();
        rows.retain(|r| !selected(&r.row()));
        if rows.len() != before {
            project::save(&self.paths, &rows)?
        }
        let affected = i.sessions.values()
            .filter(|s| matches!(s.root.as_ref(), SessionRoot::Project { scope, .. } if selected(&scope.row())))
            .cloned().collect::<Vec<_>>();
        let replaced = affected
            .into_iter()
            .map(|s| rekey(&mut i, &s, s.base_root.clone()))
            .collect::<Vec<_>>();
        drop(i);
        Ok(replaced.into_iter().map(Replacement::finish).collect())
    }
}
