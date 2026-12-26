use super::*;
use serde::Serialize;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
const MAX_ROUTED: usize = 256;
const MAX_PENDING: usize = 10;
#[derive(Clone)]
struct Ticket {
    token: String,
    caller: String,
    request: BrowserOpenRequest,
    created: Instant,
}
#[derive(Default)]
pub(super) struct RoutingState {
    pending: VecDeque<Ticket>,
    completed: VecDeque<(String, BrowserOpenRequest, BrowserOpenResult)>,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RouteChoice {
    pub token: String,
    pub host: String,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RouteNotice {
    pub previous_lease_id: String,
    pub activation: IdentityActivateResult,
}
impl RoutingState {
    fn prune(&mut self) {
        self.pending
            .retain(|t| t.created.elapsed() < Duration::from_secs(120));
    }
    fn cached(
        &mut self,
        caller: &str,
        r: &BrowserOpenRequest,
    ) -> Result<Option<BrowserOpenResult>, BrowserError> {
        self.prune();
        if let Some((_, earlier, result)) = self
            .completed
            .iter()
            .find(|(c, req, _)| c == caller && req.request_id == r.request_id)
        {
            return if earlier == r {
                Ok(Some(result.clone()))
            } else {
                Err(BrowserError::policy_denied("request-reuse"))
            };
        }
        if let Some(ticket) = self
            .pending
            .iter()
            .find(|t| t.caller == caller && t.request.request_id == r.request_id)
        {
            return if ticket.request == *r {
                Ok(Some(queued(r)))
            } else {
                Err(BrowserError::policy_denied("request-reuse"))
            };
        }
        Ok(None)
    }
}
fn queued(r: &BrowserOpenRequest) -> BrowserOpenResult {
    BrowserOpenResult {
        operation_id: r.request_id.clone(),
        disposition: OpenDisposition::Queued,
        tab_id: None,
    }
}
impl BrowserRuntime {
    pub(crate) fn route_choices(&self) -> Vec<RouteChoice> {
        let mut r = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        r.routing.prune();
        r.routing
            .pending
            .iter()
            .filter_map(|t| {
                let OpenResource::Web { url } = &t.request.resource else {
                    return None;
                };
                let uri = crate::browser::policy::validate_web_url(url).ok()?;
                Some(RouteChoice {
                    token: t.token.clone(),
                    host: uri.host_str()?.to_owned(),
                })
            })
            .collect()
    }
    pub(crate) fn reopen_tab(
        &self,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        caller: &str,
        lease: &str,
        epoch: u64,
        tab_id: &str,
        target: &str,
        request_id: &str,
    ) -> Result<BrowserOpenResult, BrowserError> {
        identity::validate_request_id(request_id)?;
        let _switch = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let source = self.service_for(caller)?;
        let url = {
            let i = source.lock();
            let group = i
                .session
                .active_lease_for(caller)
                .filter(|l| l.lease_id == lease && l.epoch == epoch && epoch == i.session.epoch)
                .and_then(|l| i.session.group(&l.group_id))
                .ok_or_else(|| BrowserError::stale_owner("lease"))?;
            let tab = group
                .tabs
                .iter()
                .find(|t| t.id == tab_id)
                .ok_or_else(|| BrowserError::stale_owner("tab"))?;
            if tab.kind != TabKind::Web
                || !tab.committed_method_known
                || tab
                    .committed_method
                    .as_deref()
                    .is_some_and(|m| !m.eq_ignore_ascii_case("GET"))
            {
                return Err(BrowserError::policy_denied("identity-reopen-url-only"));
            }
            crate::browser::policy::validate_web_url(
                tab.committed_url
                    .as_deref()
                    .ok_or_else(|| BrowserError::policy_denied("identity-reopen-url-only"))?,
            )?
            .to_string()
        };
        if !source
            .identity_list()?
            .identities
            .iter()
            .any(|i| i.id == target && i.state == IdentityState::Active)
        {
            return Err(BrowserError::policy_denied("identity-route-choose"));
        }
        let request = BrowserOpenRequest {
            request_id: request_id.into(),
            source: "identity-reopen".into(),
            resource: OpenResource::Web { url },
        };
        if let Some(done) = self
            .registry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .routing
            .cached(caller, &request)?
        {
            return Ok(done);
        }
        self.open_routed_locked(app, db, vault, caller, request, target)
    }
    pub(crate) fn request_routed(
        &self,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        caller: &str,
        request: BrowserOpenRequest,
        explicit: Option<&str>,
        verified_module: Option<&str>,
    ) -> Result<BrowserOpenResult, BrowserError> {
        let OpenResource::Web { url } = &request.resource else {
            return self
                .service_for(caller)?
                .request_open(app, db, vault, caller, request);
        };
        // Renderer source text is descriptive only; it never authenticates a module.
        identity::validate_request_id(&request.request_id)?;
        if request.source.trim().is_empty() || request.source.len() > 128 {
            return Err(BrowserError::policy_denied("source"));
        }
        if explicit.is_some() && caller != MAIN_WINDOW {
            return Err(BrowserError::policy_denied("identity-choice-owner"));
        }
        let _switch = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(done) = self
            .registry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .routing
            .cached(caller, &request)?
        {
            return Ok(done);
        }
        let dir = self.service_for(caller)?.identity_list()?;
        let own = self.selected(caller);
        let explicit = explicit.or(if is_detached_label(caller) {
            own.as_deref()
        } else {
            None
        });
        match identity::routes::select(
            &dir.identities,
            &dir.rules,
            &dir.default_id,
            explicit,
            url,
            verified_module,
        ) {
            Ok(target) => self.open_routed_locked(app, db, vault, caller, request, target),
            Err(e) if e.detail_id.as_deref() == Some("identity-route-choose") => {
                let result = queued(&request);
                {
                    let mut r = self.registry.lock().unwrap_or_else(|e| e.into_inner());
                    if r.routing.pending.len() >= MAX_PENDING {
                        return Err(BrowserError::policy_denied("identity-route-busy"));
                    }
                    r.routing.pending.push_back(Ticket {
                        token: identity::new_id("route"),
                        caller: caller.into(),
                        request,
                        created: Instant::now(),
                    });
                }
                if let Some(app) = app {
                    let _ = app.emit_to(
                        tauri::EventTarget::labeled(MAIN_WINDOW),
                        "browser://route-choice",
                        (),
                    );
                }
                Ok(result)
            }
            Err(e) => Err(e),
        }
    }
    pub(crate) fn answer_route(
        &self,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        token: &str,
        target: Option<&str>,
    ) -> Result<Option<BrowserOpenResult>, BrowserError> {
        let _switch = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let ticket = {
            let mut r = self.registry.lock().unwrap_or_else(|e| e.into_inner());
            r.routing.prune();
            r.routing
                .pending
                .iter()
                .find(|t| t.token == token)
                .cloned()
                .ok_or_else(|| BrowserError::stale_owner("identity-route-expired"))?
        };
        let result = if let Some(id) = target {
            let directory = self.service_for(MAIN_WINDOW)?.identity_list()?;
            if !directory
                .identities
                .iter()
                .any(|i| i.id == id && i.state == IdentityState::Active)
            {
                return Err(BrowserError::policy_denied("identity-route-choose"));
            }
            Some(self.open_routed_locked(
                app,
                db,
                vault,
                &ticket.caller,
                ticket.request.clone(),
                id,
            )?)
        } else {
            None
        };
        self.registry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .routing
            .pending
            .retain(|t| t.token != token);
        Ok(result)
    }
    fn open_routed_locked(
        &self,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        caller: &str,
        request: BrowserOpenRequest,
        target: &str,
    ) -> Result<BrowserOpenResult, BrowserError> {
        let current = self.service_for(caller)?;
        let destination = if current.scoped_id() == Some(target) {
            current
        } else {
            let main = self.service_for(MAIN_WINDOW)?;
            let binding = { main.lock().identity.binding_for(MAIN_WINDOW).cloned() };
            if let Some(previous) = binding {
                if main.scoped_id() != Some(target) {
                    let result = self.activate_locked(
                        app,
                        db,
                        vault,
                        MAIN_WINDOW,
                        &identity::new_id("routing"),
                        target,
                        &previous.mount_id,
                    )?;
                    if let Some(app) = app {
                        let _ = app.emit_to(
                            tauri::EventTarget::labeled(MAIN_WINDOW),
                            "browser://identity-rebind",
                            RouteNotice {
                                previous_lease_id: previous.lease_id,
                                activation: result,
                            },
                        );
                    }
                }
            } else {
                let _target = self.scope(target)?;
                self.remember_regular(target)?;
                self.owners
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(MAIN_WINDOW.into(), target.into());
            }
            self.scope(target)?
        };
        let result = destination.request_open(app, db, vault, caller, request.clone())?;
        let mut registry = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        let completed = &mut registry.routing.completed;
        completed.push_back((caller.into(), request, result.clone()));
        if completed.len() > MAX_ROUTED {
            completed.pop_front();
        }
        Ok(result)
    }
}
