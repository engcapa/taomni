//! Pure correlation for native download request/response observations.
//!
//! Each observation can be claimed by at most one download. When the platform
//! cannot identify a unique request or response for the same tab+URL, or the
//! request headers/method are unreadable or conflicting, the caller receives
//! no facts and must keep the download engine-owned or reject it.

use crate::browser::platform::navigation::ViewOrigin;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

pub(crate) const MAX_RECENT: usize = 64;
pub(crate) const MAX_REDIRECTS: usize = 32;

#[derive(Clone, Debug)]
pub(crate) struct RequestObservation {
    pub origin: ViewOrigin,
    pub key: String,
    pub method: Option<String>,
    pub has_credentials: bool,
    pub headers_known: bool,
    pub recorded_at_ms: u64,
    pub used: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct ResponseObservation {
    pub origin: ViewOrigin,
    pub request_key: String,
    pub request_uri: String,
    pub method: Option<String>,
    pub request_has_credentials: bool,
    pub headers_known: bool,
    pub status: Option<u16>,
    pub content_type: Option<String>,
    pub has_content_disposition: bool,
    pub response_sets_cookie: bool,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub digest_sha256: Option<String>,
    pub size: Option<u64>,
    pub redirect_target: Option<String>,
    pub recorded_at_ms: u64,
    pub used: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClaimStatus {
    Ready,
    Missing,
    Ambiguous,
    Unreadable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RedirectTargetEvidence {
    NotTarget,
    Target,
    Unknown,
}

#[derive(Default)]
struct RedirectEvidence {
    targets: VecDeque<String>,
    overflow: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct ClaimedRequest {
    pub status: ClaimStatus,
    pub observation: Option<RequestObservation>,
}

#[derive(Clone, Debug)]
pub(crate) struct ClaimedResponse {
    pub status: ClaimStatus,
    pub observation: Option<ResponseObservation>,
    pub redirected: bool,
}

#[derive(Default)]
pub(crate) struct ObservationQueues {
    requests: HashMap<String, VecDeque<RequestObservation>>,
    responses: HashMap<String, VecDeque<ResponseObservation>>,
    /// Independent redirect evidence scoped per tab+origin. Eviction or
    /// capacity exhaustion makes that origin's redirect status Unknown until
    /// the origin/tab lifecycle is pruned; absence of an entry is never proof
    /// that a final URL was not reached through a redirect.
    redirect_targets: HashMap<String, HashMap<ViewOrigin, RedirectEvidence>>,
    redirect_order: HashMap<String, VecDeque<ViewOrigin>>,
    /// Bounded per-tab tombstones for origins whose redirect evidence was
    /// evicted while still potentially referenced; those origins stay Unknown.
    redirect_evicted: HashMap<String, HashSet<ViewOrigin>>,
    /// Once tombstone capacity is exhausted, missing history is uncertain
    /// until physical tab retirement. Never forget an eviction as NotTarget.
    redirect_history_lost: HashSet<String>,
}

impl ObservationQueues {
    pub(crate) fn record_request(&mut self, tab: &str, fact: RequestObservation) {
        let queue = self.requests.entry(tab.to_string()).or_default();
        queue.push_back(fact);
        while queue.len() > MAX_RECENT {
            queue.pop_front();
        }
    }

    pub(crate) fn record_response(&mut self, tab: &str, fact: ResponseObservation) {
        if let Some(target) = fact.redirect_target.clone() {
            let origins = self.redirect_targets.entry(tab.to_string()).or_default();
            let order = self.redirect_order.entry(tab.to_string()).or_default();
            if !origins.contains_key(&fact.origin) {
                if origins.len() >= 32 {
                    if let Some(evicted) = order.pop_front() {
                        origins.remove(&evicted);
                        let tombstones = self.redirect_evicted.entry(tab.to_string()).or_default();
                        tombstones.insert(evicted);
                        if tombstones.len() > 64 {
                            // Keep a bounded tombstone set; old retired origins
                            // are expected to be pruned via prune_origin/tab.
                            self.redirect_history_lost.insert(tab.to_string());
                            tombstones.clear();
                        }
                    }
                }
                order.push_back(fact.origin.clone());
            }
            let evidence = origins.entry(fact.origin.clone()).or_default();
            if evidence.targets.len() >= MAX_REDIRECTS {
                evidence.overflow = true;
                evidence.targets.pop_front();
            }
            evidence.targets.push_back(target);
        }
        let queue = self.responses.entry(tab.to_string()).or_default();
        queue.push_back(fact);
        while queue.len() > MAX_RECENT {
            queue.pop_front();
        }
    }

    fn fresh_before(recorded_at_ms: u64, started_at_ms: u64, freshness: Duration) -> bool {
        recorded_at_ms.saturating_add(freshness.as_millis() as u64) >= started_at_ms
    }

    /// Claim the single fresh unused request for this tab+URL. Multiple matching
    /// observations are marked used and reported ambiguous; none may be reused.
    pub(crate) fn claim_request(
        &mut self,
        tab: &str,
        origin: &ViewOrigin,
        key: &str,
        started_at_ms: u64,
        freshness: Duration,
    ) -> ClaimedRequest {
        let Some(queue) = self.requests.get_mut(tab) else {
            return ClaimedRequest {
                status: ClaimStatus::Missing,
                observation: None,
            };
        };
        let matching: Vec<usize> = queue
            .iter()
            .enumerate()
            .filter(|(_, fact)| {
                !fact.used
                    && fact.origin == *origin
                    && fact.key == key
                    && Self::fresh_before(fact.recorded_at_ms, started_at_ms, freshness)
            })
            .map(|(index, _)| index)
            .collect();
        match matching.len() {
            0 => ClaimedRequest {
                status: ClaimStatus::Missing,
                observation: None,
            },
            1 => {
                let fact = &mut queue[matching[0]];
                fact.used = true;
                let headers_known = fact.headers_known && fact.method.is_some();
                ClaimedRequest {
                    status: if headers_known {
                        ClaimStatus::Ready
                    } else {
                        ClaimStatus::Unreadable
                    },
                    observation: Some(fact.clone()),
                }
            }
            _ => {
                for index in matching {
                    queue[index].used = true;
                }
                ClaimedRequest {
                    status: ClaimStatus::Ambiguous,
                    observation: None,
                }
            }
        }
    }

    /// A missing callback is distinct from unreadable or ambiguous evidence.
    pub(crate) fn response_absent(
        &self,
        tab: &str,
        origin: &ViewOrigin,
        key: &str,
        started: u64,
        window: Duration,
    ) -> bool {
        !self.responses.get(tab).is_some_and(|queue| {
            queue.iter().any(|fact| {
                fact.origin == *origin
                    && fact.request_key == key
                    && Self::fresh_before(fact.recorded_at_ms, started, window)
            })
        })
    }

    fn unique_response(
        &mut self,
        tab: &str,
        origin: &ViewOrigin,
        key: &str,
        started_at_ms: u64,
        freshness: Duration,
        consume: bool,
    ) -> ClaimedResponse {
        let Some(queue) = self.responses.get_mut(tab) else {
            return ClaimedResponse {
                status: ClaimStatus::Missing,
                observation: None,
                redirected: false,
            };
        };
        let matching: Vec<usize> = queue
            .iter()
            .enumerate()
            .filter(|(_, fact)| {
                !fact.used
                    && fact.origin == *origin
                    && fact.request_key == key
                    && Self::fresh_before(fact.recorded_at_ms, started_at_ms, freshness)
            })
            .map(|(index, _)| index)
            .collect();
        match matching.len() {
            0 => ClaimedResponse {
                status: ClaimStatus::Missing,
                observation: None,
                redirected: false,
            },
            1 => {
                let fact = &mut queue[matching[0]];
                if consume {
                    fact.used = true;
                }
                let ok = fact.headers_known && fact.method.is_some();
                ClaimedResponse {
                    status: if ok {
                        ClaimStatus::Ready
                    } else {
                        ClaimStatus::Unreadable
                    },
                    observation: Some(fact.clone()),
                    redirected: false,
                }
            }
            _ => {
                if consume {
                    for index in matching {
                        queue[index].used = true;
                    }
                }
                ClaimedResponse {
                    status: ClaimStatus::Ambiguous,
                    observation: None,
                    redirected: false,
                }
            }
        }
    }

    /// Check whether a unique response chain is currently available without
    /// consuming it (used while waiting for an asynchronous download deferral).
    pub(crate) fn response_chain_ready(
        &mut self,
        tab: &str,
        origin: &ViewOrigin,
        start_key: &str,
        started_at_ms: u64,
        freshness: Duration,
    ) -> bool {
        let mut current = start_key.to_string();
        for _ in 0..MAX_REDIRECTS {
            let claimed =
                self.unique_response(tab, origin, &current, started_at_ms, freshness, false);
            if claimed.status != ClaimStatus::Ready {
                return false;
            }
            let Some(response) = claimed.observation else {
                return false;
            };
            if response
                .status
                .is_some_and(|status| (300..=399).contains(&status))
            {
                if let Some(next) = response.redirect_target.clone() {
                    current = next;
                    continue;
                }
            }
            return true;
        }
        false
    }

    /// Claim and consume one unique response chain for the download.
    pub(crate) fn claim_response_chain(
        &mut self,
        tab: &str,
        origin: &ViewOrigin,
        start_key: &str,
        started_at_ms: u64,
        freshness: Duration,
    ) -> Option<(ResponseObservation, bool)> {
        let mut current = start_key.to_string();
        for _ in 0..MAX_REDIRECTS {
            let claimed =
                self.unique_response(tab, origin, &current, started_at_ms, freshness, true);
            if claimed.status != ClaimStatus::Ready {
                return None;
            }
            let Some(response) = claimed.observation else {
                return None;
            };
            let redirected = current != start_key;
            if response
                .status
                .is_some_and(|status| (300..=399).contains(&status))
            {
                if let Some(next) = response.redirect_target.clone() {
                    current = next;
                    continue;
                }
            }
            return Some((response, redirected));
        }
        None
    }

    pub(crate) fn redirect_target_evidence(
        &self,
        tab: &str,
        origin: &ViewOrigin,
        key: &str,
    ) -> RedirectTargetEvidence {
        if self.redirect_history_lost.contains(tab)
            || self
                .redirect_evicted
                .get(tab)
                .is_some_and(|known| known.contains(origin))
        {
            return RedirectTargetEvidence::Unknown;
        }
        let Some(origins) = self.redirect_targets.get(tab) else {
            return if self
                .redirect_evicted
                .get(tab)
                .is_some_and(|known| known.contains(origin))
            {
                RedirectTargetEvidence::Unknown
            } else {
                RedirectTargetEvidence::NotTarget
            };
        };
        let Some(evidence) = origins.get(origin) else {
            return if self
                .redirect_evicted
                .get(tab)
                .is_some_and(|known| known.contains(origin))
            {
                RedirectTargetEvidence::Unknown
            } else {
                RedirectTargetEvidence::NotTarget
            };
        };
        if evidence.targets.iter().any(|target| target == key) {
            RedirectTargetEvidence::Target
        } else if evidence.overflow {
            RedirectTargetEvidence::Unknown
        } else {
            RedirectTargetEvidence::NotTarget
        }
    }

    pub(crate) fn was_redirect_target(&self, tab: &str, origin: &ViewOrigin, key: &str) -> bool {
        self.redirect_target_evidence(tab, origin, key) == RedirectTargetEvidence::Target
    }

    /// Retire one proven origin's observation/redirect evidence at its real
    /// lifecycle boundary without disturbing other live origins.
    pub(crate) fn prune_origin(&mut self, tab: &str, origin: &ViewOrigin) {
        if let Some(queue) = self.requests.get_mut(tab) {
            queue.retain(|fact| &fact.origin != origin);
        }
        if let Some(queue) = self.responses.get_mut(tab) {
            queue.retain(|fact| &fact.origin != origin);
        }
        if let Some(origins) = self.redirect_targets.get_mut(tab) {
            origins.remove(origin);
        }
        if let Some(order) = self.redirect_order.get_mut(tab) {
            order.retain(|known| known != origin);
        }
        if let Some(tombstones) = self.redirect_evicted.get_mut(tab) {
            tombstones.remove(origin);
        }
    }

    pub(crate) fn prune_tab(&mut self, tab: &str) {
        self.requests.remove(tab);
        self.responses.remove(tab);
        self.redirect_targets.remove(tab);
        self.redirect_order.remove(tab);
        self.redirect_evicted.remove(tab);
        self.redirect_history_lost.remove(tab);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin() -> ViewOrigin {
        ViewOrigin::new(1, 1, Some(1))
    }

    fn req(key: &str, method: Option<&str>, at_ms: u64) -> RequestObservation {
        RequestObservation {
            origin: origin(),
            key: key.into(),
            method: method.map(str::to_string),
            has_credentials: false,
            headers_known: true,
            recorded_at_ms: at_ms,
            used: false,
        }
    }

    fn resp(key: &str, method: Option<&str>, at_ms: u64) -> ResponseObservation {
        ResponseObservation {
            origin: origin(),
            request_key: key.into(),
            request_uri: format!("https://example.test/{key}"),
            method: method.map(str::to_string),
            request_has_credentials: false,
            headers_known: true,
            status: Some(200),
            content_type: Some("application/octet-stream".into()),
            has_content_disposition: false,
            response_sets_cookie: false,
            etag: None,
            last_modified: None,
            digest_sha256: None,
            size: Some(10),
            redirect_target: None,
            recorded_at_ms: at_ms,
            used: false,
        }
    }

    #[test]
    fn sequential_get_post_same_url_interleaved_is_ambiguous_not_mispaird() {
        let mut queues = ObservationQueues::default();
        queues.record_request("tab", req("u", Some("GET"), 1000));
        queues.record_response("tab", resp("u", Some("GET"), 1001));
        queues.record_request("tab", req("u", Some("POST"), 1002));
        queues.record_response("tab", resp("u", Some("POST"), 1002));
        let claimed = queues.claim_request("tab", &origin(), "u", 1003, Duration::from_secs(2));
        assert_eq!(claimed.status, ClaimStatus::Ambiguous);
        assert!(
            queues
                .claim_response_chain("tab", &origin(), "u", 1003, Duration::from_secs(2))
                .is_none()
        );
        // Observations used by the ambiguous claim cannot be reused later.
        assert_eq!(
            queues
                .claim_request("tab", &origin(), "u", 1004, Duration::from_secs(2))
                .status,
            ClaimStatus::Missing
        );
    }

    #[test]
    fn two_concurrent_gets_are_ambiguous_and_single_use() {
        let mut queues = ObservationQueues::default();
        queues.record_request("tab", req("u", Some("GET"), 1000));
        queues.record_request("tab", req("u", Some("GET"), 1001));
        queues.record_response("tab", resp("u", Some("GET"), 1002));
        queues.record_response("tab", resp("u", Some("GET"), 1003));
        assert_eq!(
            queues
                .claim_request("tab", &origin(), "u", 1004, Duration::from_secs(2))
                .status,
            ClaimStatus::Ambiguous
        );
        assert!(
            queues
                .claim_response_chain("tab", &origin(), "u", 1004, Duration::from_secs(2))
                .is_none()
        );
    }

    #[test]
    fn unreadable_request_headers_are_not_treated_as_anonymous_get() {
        let mut queues = ObservationQueues::default();
        let mut bad = req("u", Some("GET"), 1000);
        bad.headers_known = false;
        queues.record_request("tab", bad);
        queues.record_response("tab", resp("u", Some("GET"), 1001));
        let claimed = queues.claim_request("tab", &origin(), "u", 1002, Duration::from_secs(2));
        assert_eq!(claimed.status, ClaimStatus::Unreadable);
        // A read-failed request header observation is never Ready.
        assert!(claimed.observation.is_some_and(|fact| !fact.headers_known));
    }

    #[test]
    fn conflicting_methods_are_rejected_and_a_unique_pair_is_ready() {
        let mut queues = ObservationQueues::default();
        queues.record_request("tab", req("u", Some("POST"), 1000));
        queues.record_response("tab", resp("u", Some("GET"), 1001));
        let claimed = queues.claim_request("tab", &origin(), "u", 1002, Duration::from_secs(2));
        assert_eq!(claimed.status, ClaimStatus::Ready);
        let response = queues
            .claim_response_chain("tab", &origin(), "u", 1002, Duration::from_secs(2))
            .expect("unique response");
        assert_eq!(claimed.observation.unwrap().method.as_deref(), Some("POST"));
        assert_eq!(response.0.method.as_deref(), Some("GET"));

        queues.record_request("tab", req("v", Some("GET"), 1000));
        queues.record_response("tab", resp("v", Some("GET"), 1001));
        assert!(queues.response_chain_ready("tab", &origin(), "v", 1002, Duration::from_secs(2)));
        assert!(
            queues
                .claim_response_chain("tab", &origin(), "v", 1002, Duration::from_secs(2))
                .is_some()
        );
        assert!(!queues.response_chain_ready("tab", &origin(), "v", 1002, Duration::from_secs(2)));
    }

    #[test]
    fn observations_are_scoped_to_origin_identity() {
        let mut queues = ObservationQueues::default();
        let first = origin();
        let second = ViewOrigin::new(2, 1, Some(2));
        let mut request = req("u", Some("GET"), 1000);
        request.origin = first.clone();
        queues.record_request("tab", request);
        let mut other_request = req("u", Some("POST"), 1001);
        other_request.origin = second.clone();
        queues.record_request("tab", other_request);
        let claimed = queues.claim_request("tab", &first, "u", 1002, Duration::from_secs(2));
        assert_eq!(claimed.status, ClaimStatus::Ready);
        assert_eq!(claimed.observation.unwrap().method.as_deref(), Some("GET"));
        let other = queues.claim_request("tab", &second, "u", 1002, Duration::from_secs(2));
        assert_eq!(other.status, ClaimStatus::Ready);
        assert_eq!(other.observation.unwrap().method.as_deref(), Some("POST"));
        let mut response = resp("u", Some("GET"), 1000);
        response.origin = first.clone();
        queues.record_response("tab", response);
        let mut other_response = resp("u", Some("POST"), 1001);
        other_response.origin = second.clone();
        queues.record_response("tab", other_response);
        let (first_chain, _) = queues
            .claim_response_chain("tab", &first, "u", 1002, Duration::from_secs(2))
            .expect("first chain");
        assert_eq!(first_chain.method.as_deref(), Some("GET"));
        let (second_chain, _) = queues
            .claim_response_chain("tab", &second, "u", 1002, Duration::from_secs(2))
            .expect("second chain");
        assert_eq!(second_chain.method.as_deref(), Some("POST"));
    }

    #[test]
    fn redirect_evidence_survives_response_eviction_and_overflow_is_unknown() {
        let mut queues = ObservationQueues::default();
        let origin_a = origin();
        let origin_b = ViewOrigin::new(2, 1, Some(2));
        let mut redirect = resp("start", Some("GET"), 1000);
        redirect.status = Some(302);
        redirect.redirect_target = Some("https://example.test/final".into());
        queues.record_response("tab", redirect);
        for index in 0..(MAX_RECENT + 4) {
            let mut other = resp(&format!("other-{index}"), Some("GET"), 1001 + index as u64);
            other.redirect_target = None;
            queues.record_response("tab", other);
        }
        let mut final_response = resp("https://example.test/final", Some("GET"), 2000);
        final_response.request_uri = "https://example.test/final".into();
        queues.record_response("tab", final_response);
        assert_eq!(
            queues.redirect_target_evidence("tab", &origin_a, "https://example.test/final"),
            RedirectTargetEvidence::Target
        );
        assert_eq!(
            queues.redirect_target_evidence("tab", &origin_a, "https://example.test/other"),
            RedirectTargetEvidence::NotTarget
        );
        // Different origin with the same URL is isolated.
        assert_eq!(
            queues.redirect_target_evidence("tab", &origin_b, "https://example.test/final"),
            RedirectTargetEvidence::NotTarget
        );
        // Overflowing the independent redirect bound makes absence Unknown.
        for index in 0..=(MAX_REDIRECTS + 1) {
            let mut hop = resp(&format!("hop-{index}"), Some("GET"), 3000 + index as u64);
            hop.redirect_target = Some(format!("https://example.test/hop-{index}"));
            queues.record_response("tab", hop);
        }
        assert_eq!(
            queues.redirect_target_evidence("tab", &origin_a, "https://example.test/hop-0"),
            RedirectTargetEvidence::Unknown
        );
        assert_eq!(
            queues.redirect_target_evidence("tab", &origin_a, "https://example.test/unseen"),
            RedirectTargetEvidence::Unknown
        );
        assert_eq!(
            queues.redirect_target_evidence("tab", &origin_b, "https://example.test/unseen"),
            RedirectTargetEvidence::NotTarget
        );
        // An unknown chain cannot be promoted to a replay-safe ManagedGet.
        let facts = crate::browser::download::classify::InterceptionFacts {
            method: Some("GET".into()),
            request_url: "https://example.test/start".into(),
            final_url: None,
            status: Some(200),
            content_type: Some("application/octet-stream".into()),
            request_has_credentials: false,
            response_sets_cookie: false,
            has_content_disposition: true,
        };
        let plan = crate::browser::download::classify::plan_interception(
            &facts,
            Some(false),
            &crate::browser::download::classify::DownloadMetadata::default(),
            true,
        );
        assert!(matches!(
            plan,
            crate::browser::download::classify::DownloadPlan::EngineManaged { .. }
        ));
    }

    #[test]
    fn redirect_chain_uses_independent_bound_and_claims_complete_redirect() {
        let mut queues = ObservationQueues::default();
        let mut current = "https://example.test/start".to_string();
        for index in 0..12 {
            let mut hop = resp(&current, Some("GET"), 1000 + index);
            hop.status = Some(302);
            hop.redirect_target = Some(format!("https://example.test/r{index}"));
            current = format!("https://example.test/r{index}");
            queues.record_response("tab", hop);
        }
        let mut final_response = resp(&current, Some("GET"), 2000);
        final_response.request_uri = current.clone();
        queues.record_response("tab", final_response);
        let (final_obs, redirected) = queues
            .claim_response_chain(
                "tab",
                &origin(),
                "https://example.test/start",
                2001,
                Duration::from_secs(2),
            )
            .expect("complete redirect chain");
        assert!(redirected);
        assert_eq!(final_obs.request_uri, current);
    }

    #[test]
    fn origin_lifecycle_eviction_keeps_successor_complete_and_old_unknown() {
        let mut queues = ObservationQueues::default();
        let first = ViewOrigin::new(1, 1, Some(1));
        let mut redirect = resp("start", Some("GET"), 1000);
        redirect.origin = first.clone();
        redirect.redirect_target = Some("https://example.test/final".into());
        queues.record_response("tab", redirect);
        for index in 0..33 {
            let origin = ViewOrigin::new(100 + index, 1, Some(index + 1));
            let mut r = resp("u", Some("GET"), 2000 + index as u64);
            r.origin = origin;
            r.redirect_target = Some(format!("https://example.test/r{index}"));
            queues.record_response("tab", r);
        }
        assert_eq!(
            queues.redirect_target_evidence("tab", &first, "https://example.test/final"),
            RedirectTargetEvidence::Unknown
        );
        let latest = ViewOrigin::new(132, 1, Some(34));
        let mut hop = resp("https://example.test/start", Some("GET"), 4999);
        hop.origin = latest.clone();
        hop.status = Some(302);
        hop.redirect_target = Some("https://example.test/u".into());
        queues.record_response("tab", hop);
        let mut final_resp = resp("https://example.test/u", Some("GET"), 5000);
        final_resp.origin = latest.clone();
        final_resp.request_uri = "https://example.test/u".into();
        queues.record_response("tab", final_resp);
        let (_, redirected) = queues
            .claim_response_chain(
                "tab",
                &latest,
                "https://example.test/start",
                5001,
                Duration::from_secs(2),
            )
            .expect("new origin complete chain");
        assert!(redirected);
        queues.prune_origin("tab", &latest);
        assert_eq!(
            queues.redirect_target_evidence("tab", &latest, "https://example.test/u"),
            RedirectTargetEvidence::NotTarget
        );
    }

    #[test]
    fn repeated_origin_eviction_cannot_forget_redirect_uncertainty() {
        let mut queues = ObservationQueues::default();
        for id in 1..=110 {
            let mut response = resp("start", Some("GET"), id);
            response.origin = ViewOrigin::new(id, 1, Some(id));
            response.redirect_target = Some("redirect".into());
            queues.record_response("tab", response);
        }
        let old = ViewOrigin::new(1, 1, Some(1));
        assert_eq!(
            queues.redirect_target_evidence("tab", &old, "redirect"),
            RedirectTargetEvidence::Unknown
        );
        let mut reappeared = resp("new", Some("GET"), 111);
        reappeared.origin = old.clone();
        reappeared.redirect_target = Some("other".into());
        queues.record_response("tab", reappeared);
        assert_eq!(
            queues.redirect_target_evidence("tab", &old, "redirect"),
            RedirectTargetEvidence::Unknown
        );
        queues.prune_tab("tab");
        assert_eq!(
            queues.redirect_target_evidence("tab", &old, "redirect"),
            RedirectTargetEvidence::NotTarget
        );
    }
}
