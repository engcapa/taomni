//! Private Core-to-verified-host RPC. No type in this module is a WebView
//! launch request. Secrets and paths are excluded from proposals.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const VERSION: u32 = 3;
pub const TTL_SECS: u64 = 120;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RouteKind {
    NativeDirect,
    NativeProxy,
    AuthenticatedRelay,
    Blocked,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    Normal,
    Diagnostic,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Review {
    pub version: u32,
    pub launch_id: Uuid,
    pub package_digest: String,
    pub immediate: bool,
}

impl Review {
    pub fn valid(&self) -> bool {
        self.version == VERSION
            && self.launch_id.get_version_num() == 4
            && self.launch_id.get_variant() == uuid::Variant::RFC4122
            && self.package_digest.len() == 64
            && self
                .package_digest
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Proposal {
    pub review: Review,
    pub ticket: Uuid,
    pub policy_revision: u64,
    pub route_revision: u64,
    pub route: RouteKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_binding: Option<Uuid>,
    pub reuse: Option<Uuid>,
    pub ask: bool,
    pub diagnostic_blocked: Option<String>,
    pub identity_name: String,
}

impl Proposal {
    pub fn permits(&self, mode: Mode) -> bool {
        if !self.review.valid()
            || self.ticket.get_version_num() != 4
            || self.route == RouteKind::Blocked
            || self.proxy_binding.is_some_and(|key| {
                key.get_version_num() != 4 || self.route != RouteKind::AuthenticatedRelay
            })
            || self.route_revision > i32::MAX as u64
            || self.identity_name.len() > 512
            || self.identity_name.chars().any(char::is_control)
            || self
                .reuse
                .is_some_and(|id| id.is_nil() || self.ask || self.review.immediate)
        {
            return false;
        }
        match mode {
            Mode::Normal => !self.review.immediate,
            Mode::Diagnostic => {
                self.diagnostic_blocked.is_none()
                    && self.reuse.is_none()
                    && (self.review.immediate || self.ask)
                    && self.route != RouteKind::AuthenticatedRelay
            }
        }
    }
}

// Two one-shot proofs for a private, lifetime-bound loopback connection.
// The upstream username and password never leave Core.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RelayOffer {
    pub port: u16,
    pub server: Uuid,
    pub client: Uuid,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Grant {
    pub proposal: Proposal,
    pub mode: Mode,
    pub relay: Option<RelayOffer>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "camelCase", deny_unknown_fields)]
pub enum Exchange {
    ReviewBrowserLaunch(Review),
    StartBrowser(Grant),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_is_never_transferable_to_an_existing_or_authenticated_engine() {
        let mut proposal = Proposal {
            review: Review {
                version: VERSION,
                launch_id: Uuid::new_v4(),
                package_digest: "a".repeat(64),
                immediate: false,
            },
            ticket: Uuid::new_v4(),
            policy_revision: 8,
            route_revision: 9,
            route: RouteKind::NativeDirect,
            proxy_binding: None,
            reuse: None,
            ask: false,
            diagnostic_blocked: None,
            identity_name: "A".into(),
        };
        assert!(proposal.permits(Mode::Normal));
        assert!(!proposal.permits(Mode::Diagnostic));
        proposal.ask = true;
        assert!(proposal.permits(Mode::Diagnostic));
        proposal.reuse = Some(Uuid::new_v4());
        assert!(!proposal.permits(Mode::Diagnostic));
        proposal.reuse = None;
        proposal.route = RouteKind::AuthenticatedRelay;
        assert!(!proposal.permits(Mode::Diagnostic));
        proposal.route = RouteKind::Blocked;
        assert!(!proposal.permits(Mode::Normal));
        proposal.route = RouteKind::NativeProxy;
        proposal.review.immediate = true;
        assert!(proposal.permits(Mode::Diagnostic));
        assert!(!proposal.permits(Mode::Normal));
        proposal.review.version -= 1;
        assert!(!proposal.permits(Mode::Diagnostic));
    }
}
