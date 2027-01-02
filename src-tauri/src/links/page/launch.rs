//! Bind a signed host's short-lived proposal to a live native WebView.
//! A renderer can cancel a pending request but cannot return a decision.
use super::{AppState, DENIED, STALE, Value, application, json, prompt, relay};
use serde::Deserialize;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use taomni_browser_routing::launch::{
    Exchange, Grant, Mode, Proposal, Review, RouteKind, TTL_SECS, VERSION,
};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(
    tag = "intent",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Intent {
    #[cfg(target_os = "linux")]
    SyncPreedit {
        window_instance: Uuid,
    },
    #[cfg(windows)]
    FocusDevTools {
        surface_id: Uuid,
        document: u32,
        request: u32,
    },
    Download(super::download::Request),
    IndependentProxy(super::proxy_editor::Request),
    DraftChannel {
        handoff: Uuid,
    },
    Cancel {
        request_id: Uuid,
    },
    Diagnostic {
        request_id: Uuid,
        identity_id: String,
        host_instance: String,
        revision: u64,
        route_revision: u64,
        language: prompt::Language,
    },
}

#[derive(Default)]
pub(in crate::links) struct Launches(Mutex<Option<(Uuid, Active)>>);

#[derive(Clone)]
pub(super) struct Active {
    revoked: Arc<AtomicBool>,
    deadline: Instant,
}

impl Active {
    pub(super) fn current(&self) -> bool {
        Instant::now() < self.deadline && !self.revoked.load(Ordering::Acquire)
    }
}

pub(super) struct Pending(pub Active);

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.revoked.store(true, Ordering::Release)
    }
}

impl Pending {
    pub fn current(&self) -> bool {
        self.0.current()
    }
}

impl Launches {
    pub(super) fn begin(&self, id: Uuid) -> Result<Pending, &'static str> {
        let mut active = self.0.lock().map_err(|_| DENIED)?;
        if active.as_ref().is_some_and(|(_, value)| value.current()) {
            return Err(STALE);
        }
        let state = Active {
            revoked: Arc::new(AtomicBool::new(false)),
            deadline: Instant::now() + Duration::from_secs(TTL_SECS),
        };
        *active = Some((id, state.clone()));
        Ok(Pending(state))
    }
    pub(super) fn cancel(&self, id: Uuid) {
        if let Ok(active) = self.0.lock()
            && let Some((target, state)) = &*active
            && id == *target
        {
            state.revoked.store(true, Ordering::Release);
        }
    }
}

pub(super) fn review(params: &mut Value, package_digest: String, immediate: bool) -> Review {
    let review = Review {
        version: VERSION,
        launch_id: Uuid::new_v4(),
        package_digest,
        immediate,
    };
    params["launch"] = json!(Exchange::ReviewBrowserLaunch(review.clone()));
    review
}

pub(super) fn validate(
    value: Value,
    review: Review,
    revision: Option<u64>,
) -> Result<Proposal, &'static str> {
    let proposal: Proposal = serde_json::from_value(value).map_err(|_| DENIED)?;
    let mode = if review.immediate {
        Mode::Diagnostic
    } else {
        Mode::Normal
    };
    if proposal.review != review
        || Some(proposal.route_revision) != revision
        || !proposal.permits(mode)
    {
        return Err(STALE);
    }
    Ok(proposal)
}

pub(super) fn approve(
    state: &AppState,
    params: &mut Value,
    proposal: Proposal,
    mode: Mode,
) -> Result<(), &'static str> {
    let expected = super::snapshot(state, params);
    if !proposal.permits(mode) || params["appSnapshot"] != expected {
        return Err(STALE);
    }
    let relay = if proposal.route == RouteKind::AuthenticatedRelay && proposal.reuse.is_none() {
        let snapshot = if let Some(binding) = proposal.proxy_binding {
            let identity = serde_json::from_value(params["owner"]["identityId"].clone())
                .map_err(|_| DENIED)?;
            let key = super::independent::Key { identity, binding };
            let proxy = key.read(state)?.resolve(state, key)?;
            if expected["independent"][binding.to_string()] != proxy.value {
                return Err(STALE);
            }
            proxy
        } else {
            let app = application::Snapshot::read(state, params);
            let mut projection = expected;
            projection
                .as_object_mut()
                .ok_or(STALE)?
                .remove("independent");
            if projection != app.value {
                return Err(STALE);
            }
            app
        };
        Some(relay::prepare(snapshot, proposal.review.launch_id)?)
    } else {
        None
    };
    params["launch"] = json!(Exchange::StartBrowser(Grant {
        proposal,
        mode,
        relay
    }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_live_window_can_cancel_and_no_renderer_can_confirm() {
        let a = Launches::default();
        let b = Launches::default();
        let id = Uuid::new_v4();
        let prompt = a.begin(id).unwrap();
        assert!(a.begin(id).is_err());
        b.cancel(id);
        a.cancel(Uuid::new_v4());
        assert!(prompt.current());
        a.cancel(id);
        assert!(!prompt.current());
        let next = a.begin(Uuid::new_v4()).unwrap();
        drop(prompt);
        assert!(next.current());
        let mut value = json!({"intent":"diagnostic","requestId":id,"identityId":id,
            "revision":0,"routeRevision":0,"hostInstance":id,"language":"en"});
        assert!(serde_json::from_value::<Intent>(value.clone()).is_ok());
        for key in [
            "approved",
            "address",
            "noSandbox",
            "path",
            "grant",
            "credentials",
            "owner",
            "arguments",
        ] {
            value[key] = true.into();
            assert!(serde_json::from_value::<Intent>(value.clone()).is_err());
            value.as_object_mut().unwrap().remove(key);
        }
    }
}
