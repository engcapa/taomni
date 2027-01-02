//! Two-phase admission is available only to native Core on browser/openPage.
//! The proposal owns no sockets. The second call consumes it before opening
//! the renderer pairing port. The actual engine must also match at pairing.
use super::{Admission, Request, rejected};
use crate::{
    Session,
    local_policy::{SandboxPrompt, stale},
};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use taomni_browser_routing::{
    launch::{Exchange, Grant, Mode, Proposal, RelayOffer, RouteKind, TTL_SECS},
    portable::Network,
};
use taomni_plugin_api::{ErrorCode, RpcError};
use uuid::Uuid;

struct Pending {
    request: Request,
    identity: Uuid,
    proposal: Proposal,
    until: Instant,
}

#[derive(Default)]
pub(crate) struct Book(HashMap<Uuid, Pending>);

pub(super) struct Start {
    pub launch: Uuid,
    pub expected: Option<Uuid>,
    pub relay: Option<RelayOffer>,
    pub mode: Mode,
}

impl Book {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    fn record(
        &mut self,
        request: &Request,
        identity: Uuid,
        proposal: Proposal,
        now: Instant,
    ) -> Result<(), RpcError> {
        self.0.retain(|_, item| {
            item.until > now && item.request.owner.window_instance != request.owner.window_instance
        });
        if self.0.len() >= 64 || self.0.contains_key(&proposal.review.launch_id) {
            return Err(stale());
        }
        self.0.insert(
            proposal.review.launch_id,
            Pending {
                request: request.clone(),
                identity,
                proposal,
                until: now + Duration::from_secs(TTL_SECS),
            },
        );
        Ok(())
    }

    fn take(
        &mut self,
        request: &Request,
        grant: Grant,
        policy: u64,
        now: Instant,
    ) -> Result<(Uuid, Start), RpcError> {
        let proposal = grant.proposal;
        let launch = proposal.review.launch_id;
        let pending = self.0.remove(&launch).ok_or_else(stale)?;
        let needs_relay =
            proposal.route == RouteKind::AuthenticatedRelay && proposal.reuse.is_none();
        if !proposal.permits(grant.mode)
            || pending.proposal != proposal
            || &pending.request != request
            || policy != proposal.policy_revision
            || pending.until <= now
            || needs_relay != grant.relay.is_some()
        {
            return Err(stale());
        }
        Ok((
            pending.identity,
            Start {
                launch,
                expected: proposal.reuse,
                relay: grant.relay,
                mode: grant.mode,
            },
        ))
    }
}

pub(super) fn exchange(
    session: &mut Session,
    request: &mut Request,
    page: &mut Admission,
    selected: &Network,
) -> Result<Option<Proposal>, RpcError> {
    let command = request.launch.take().ok_or_else(rejected)?;
    let now = Instant::now();
    let policy = session.local.revision();
    let authenticated =
        session
            .routes
            .authenticated(&session.settings, &request.owner.identity_id, selected);
    let route = match page.network {
        Network::Direct if !authenticated => RouteKind::NativeDirect,
        Network::Manual { .. } if authenticated => RouteKind::AuthenticatedRelay,
        Network::Manual { .. } => RouteKind::NativeProxy,
        _ => return Err(stale()),
    };
    let pages = &session.pages;
    let platform = pages.qualified().ok_or_else(stale)?;
    match command {
        Exchange::ReviewBrowserLaunch(review) => {
            if review.immediate != (request.address == "about:blank")
                || !review.valid()
                || request.settings_revision.is_none()
                || request.application_route.is_some()
                || request.app_snapshot.is_none()
            {
                return Err(rejected());
            }
            let id = &request.owner.identity_id;
            let reuse = if !page.ephemeral && !review.immediate && pages.count(id) > 0 {
                Some(
                    pages
                        .owners
                        .existing(&page.owner)
                        .map_err(|_| stale())?
                        .ok_or_else(|| {
                            RpcError::new(ErrorCode::InvalidState, super::Pages::SETTLING)
                        })?,
                )
            } else {
                None
            };
            let reason = if session.local.repair_required {
                Some("local-policy-unreadable")
            } else if authenticated {
                Some("authenticated-route")
            } else {
                platform.diagnostic_blocked(&page.network)
            };
            let proposal = Proposal {
                review,
                route,
                proxy_binding: if authenticated && *selected == Network::Reconfigure {
                    Some(*session.settings.bindings.get(id).ok_or_else(stale)?)
                } else {
                    None
                },
                ticket: Uuid::new_v4(),
                policy_revision: policy,
                route_revision: page.owner.route_revision,
                reuse,
                ask: reuse.is_none() && session.local.prompt() == SandboxPrompt::AskEachLaunch,
                diagnostic_blocked: reason.map(str::to_string),
                identity_name: session
                    .settings
                    .profile
                    .identities
                    .iter()
                    .find(|item| item.id == *id)
                    .map_or_else(String::new, |item| item.name.clone()),
            };
            let mode = if proposal.review.immediate {
                Mode::Diagnostic
            } else {
                Mode::Normal
            };
            if !proposal.permits(mode) {
                return Err(stale());
            }
            session
                .launches
                .record(request, page.owner.identity, proposal.clone(), now)?;
            Ok(Some(proposal))
        }
        Exchange::StartBrowser(grant) => {
            if grant.proposal.route != route
                || grant.proposal.route_revision != page.owner.route_revision
                || grant.mode == Mode::Diagnostic
                    && platform.diagnostic_blocked(&page.network).is_some()
            {
                return Err(stale());
            }
            let (identity, start) = session.launches.take(request, grant, policy, now)?;
            if !page.ephemeral && identity != page.owner.identity {
                return Err(stale());
            }
            page.owner.identity = identity;
            page.start = Some(start);
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taomni_browser_routing::launch::{Review, VERSION};

    fn proposal() -> Proposal {
        Proposal {
            review: Review {
                version: VERSION,
                launch_id: Uuid::new_v4(),
                package_digest: "0".repeat(64),
                immediate: false,
            },
            route: RouteKind::NativeDirect,
            proxy_binding: None,
            ticket: Uuid::new_v4(),
            policy_revision: 2,
            route_revision: 1,
            ask: true,
            reuse: None,
            diagnostic_blocked: None,
            identity_name: "Test".into(),
        }
    }

    #[test]
    fn late_wrong_owner_and_wrong_package_never_redeem_the_same_grant_twice() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::open(&dir.path().canonicalize().unwrap()).unwrap();
        let request: Request =
            serde_json::from_value(super::super::tests::request(&session)).unwrap();
        let now = Instant::now();
        for wrong in 0..10 {
            let mut book = Book::default();
            let plan = proposal();
            book.record(&request, Uuid::new_v4(), plan.clone(), now)
                .unwrap();
            let valid = Grant {
                proposal: plan,
                mode: Mode::Diagnostic,
                relay: None,
            };
            let mut attempt = valid.clone();
            let mut claimed = request.clone();
            let mut policy = 2;
            let mut at = now;
            match wrong {
                0 => claimed.owner.generation = Uuid::new_v4().to_string(),
                1 => claimed.owner.identity_id = Uuid::new_v4().to_string(),
                2 => claimed.owner.window_instance = Uuid::new_v4().to_string(),
                3 => claimed.owner.route_revision += 1,
                4 => claimed.address.push_str("different"),
                5 => attempt.proposal.review.package_digest = "b".repeat(64),
                6 => attempt.proposal.ticket = Uuid::new_v4(),
                7 => policy += 1,
                8 => at += Duration::from_secs(TTL_SECS),
                _ => (),
            }
            assert_eq!(book.take(&claimed, attempt, policy, at).is_ok(), wrong == 9);
            assert!(book.take(&request, valid, 2, now).is_err());
        }
    }
}
