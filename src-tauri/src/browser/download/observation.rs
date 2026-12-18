//! Pure correlation for native download request/response observations.
//!
//! Each observation can be claimed by at most one download. When the platform
//! cannot identify a unique request or response for the same tab+URL, or the
//! request headers/method are unreadable or conflicting, the caller receives
//! no facts and must keep the download engine-owned or reject it.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

pub(crate) const MAX_RECENT: usize = 64;
pub(crate) const MAX_REDIRECTS: usize = 32;

#[derive(Clone, Debug)]
pub(crate) struct RequestObservation {
    pub key: String,
    pub method: Option<String>,
    pub has_credentials: bool,
    pub headers_known: bool,
    pub recorded_at_ms: u64,
    pub used: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct ResponseObservation {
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
    redirect_targets: HashMap<String, VecDeque<String>>,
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
            let targets = self.redirect_targets.entry(tab.to_string()).or_default();
            targets.push_back(target);
            while targets.len() > MAX_REDIRECTS {
                targets.pop_front();
            }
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
        key: &str,
        started: u64,
        window: Duration,
    ) -> bool {
        !self.responses.get(tab).is_some_and(|queue| {
            queue.iter().any(|fact| {
                fact.request_key == key && Self::fresh_before(fact.recorded_at_ms, started, window)
            })
        })
    }

    fn unique_response(
        &mut self,
        tab: &str,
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
        start_key: &str,
        started_at_ms: u64,
        freshness: Duration,
    ) -> bool {
        let mut current = start_key.to_string();
        for _ in 0..8 {
            let claimed = self.unique_response(tab, &current, started_at_ms, freshness, false);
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
        start_key: &str,
        started_at_ms: u64,
        freshness: Duration,
    ) -> Option<(ResponseObservation, bool)> {
        let mut current = start_key.to_string();
        for _ in 0..8 {
            let claimed = self.unique_response(tab, &current, started_at_ms, freshness, true);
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

    pub(crate) fn was_redirect_target(&self, tab: &str, key: &str) -> bool {
        self.redirect_targets
            .get(tab)
            .is_some_and(|queue| queue.iter().any(|target| target == key))
    }

    pub(crate) fn prune_tab(&mut self, tab: &str) {
        self.requests.remove(tab);
        self.responses.remove(tab);
        self.redirect_targets.remove(tab);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(key: &str, method: Option<&str>, at_ms: u64) -> RequestObservation {
        RequestObservation {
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
        let claimed = queues.claim_request("tab", "u", 1003, Duration::from_secs(2));
        assert_eq!(claimed.status, ClaimStatus::Ambiguous);
        assert!(
            queues
                .claim_response_chain("tab", "u", 1003, Duration::from_secs(2))
                .is_none()
        );
        // Observations used by the ambiguous claim cannot be reused later.
        assert_eq!(
            queues
                .claim_request("tab", "u", 1004, Duration::from_secs(2))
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
                .claim_request("tab", "u", 1004, Duration::from_secs(2))
                .status,
            ClaimStatus::Ambiguous
        );
        assert!(
            queues
                .claim_response_chain("tab", "u", 1004, Duration::from_secs(2))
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
        let claimed = queues.claim_request("tab", "u", 1002, Duration::from_secs(2));
        assert_eq!(claimed.status, ClaimStatus::Unreadable);
        // A read-failed request header observation is never Ready.
        assert!(claimed.observation.is_some_and(|fact| !fact.headers_known));
    }

    #[test]
    fn conflicting_methods_are_rejected_and_a_unique_pair_is_ready() {
        let mut queues = ObservationQueues::default();
        queues.record_request("tab", req("u", Some("POST"), 1000));
        queues.record_response("tab", resp("u", Some("GET"), 1001));
        let claimed = queues.claim_request("tab", "u", 1002, Duration::from_secs(2));
        assert_eq!(claimed.status, ClaimStatus::Ready);
        let response = queues
            .claim_response_chain("tab", "u", 1002, Duration::from_secs(2))
            .expect("unique response");
        assert_eq!(claimed.observation.unwrap().method.as_deref(), Some("POST"));
        assert_eq!(response.0.method.as_deref(), Some("GET"));

        queues.record_request("tab", req("v", Some("GET"), 1000));
        queues.record_response("tab", resp("v", Some("GET"), 1001));
        assert!(queues.response_chain_ready("tab", "v", 1002, Duration::from_secs(2)));
        assert!(
            queues
                .claim_response_chain("tab", "v", 1002, Duration::from_secs(2))
                .is_some()
        );
        assert!(!queues.response_chain_ready("tab", "v", 1002, Duration::from_secs(2)));
    }
}
