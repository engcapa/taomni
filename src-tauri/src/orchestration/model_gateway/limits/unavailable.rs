//! A gateway outage leaves the previous effect unresolved. Block another
//! send on this account, even if the upstream supplied no useful deadline.
use super::*;
use axum::http::HeaderMap;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Notice {
    status: u16,
    seen_at_ms: i64,
}

impl Notice {
    pub(super) fn valid(self, source: &str, observed: i64) -> bool {
        self.seen_at_ms > 0 && self.seen_at_ms <= observed && recognized(source, self.status)
    }
}

fn recognized(source: &str, status: u16) -> bool {
    match source {
        "messages" => matches!(status, 503 | 529),
        "responses" | "generateContent" | "chatCompletions" => status == 503,
        _ => false,
    }
}

// This value can only originate in the response status and headers from
// the pinned transport. The error body never supplies an admission signal.
pub(in crate::orchestration::model_gateway) struct Outage {
    notice: Notice,
    after: Option<i64>,
}

impl Scope {
    pub(in crate::orchestration::model_gateway) fn outage(
        &self,
        status: u16,
        headers: &HeaderMap,
        now: i64,
    ) -> Option<Outage> {
        recognized(self.source, status).then(|| Outage {
            notice: Notice {
                status,
                seen_at_ms: now,
            },
            after: signal::service_delay(headers, self.source == "responses", now),
        })
    }

    pub(in crate::orchestration::model_gateway) fn unavailable(
        &self,
        store: &OrchestrationStore,
        outage: Outage,
    ) -> Result<()> {
        let now = outage.notice.seen_at_ms;
        if !outage.notice.valid(self.source, now) || outage.after.is_some_and(|at| at <= now) {
            return Err(denied());
        }
        let prior = self.hold(store)?.filter(|h| !h.expired(now));
        let mut hold = prior.unwrap_or_else(|| Hold {
            revision: Uuid::new_v4().to_string(),
            observed: now,
            retry_at: None,
            cause: Kind::Unknown,
            manual: true,
            trial: None,
            google_reads: Default::default(),
            outage: None,
        });
        // Supersede the outstanding trial. Its late success may reconcile
        // that individual request but cannot clear a newer restriction.
        hold.trial = None;
        hold.manual = true;
        hold.observed = hold.observed.max(now);
        hold.retry_at = hold
            .retry_at
            .max(outage.after)
            .filter(|t| *t > hold.observed);
        if hold.outage.is_none_or(|issue| issue.seen_at_ms <= now) {
            hold.outage = Some(outage.notice);
        }
        hold.google_reads.retain(|_, expires| *expires > now);
        hold.bump();
        remove(store, &self.permit())?;
        save(store, &self.key(), hold, now)?;
        self.event(store, now)
    }
}

#[cfg(test)]
#[path = "unavailable_tests.rs"]
mod tests;
