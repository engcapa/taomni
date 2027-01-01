//! Resolve request and turn evidence together. A session label is an
//! operator correlation hint. It is neither a login proof nor a tie-breaker.
use super::{
    CanonicalUsageInput, ErrorCode, OrchestrationError, OrchestrationStore, params, store_err,
};
use std::collections::BTreeSet;

type Result<T> = std::result::Result<T, OrchestrationError>;

#[derive(Default)]
struct Matches {
    candidates: i64,
    positive: bool,
    count: i64,
    first: Option<String>,
    contains_owner: bool,
}

impl Matches {
    fn contradicts(&self) -> bool {
        self.positive && !self.contains_owner
    }
    fn unique(self) -> Option<String> {
        (self.count == 1).then_some(self.first).flatten()
    }
}

// Both freshly observed inputs and old rows are evaluated by this expression.
// Session-only fallback is retained solely for an unbound singleton.
// Any signed login needs a request or turn link even with a unique label.
// Every SQL string in this module is static. Values are bound or read from u.
const ELIGIBILITY: &str = "candidates AS (
               SELECT DISTINCT s.dispatch_id AS did,
                 (NULLIF(x.rid,'') IS NOT NULL AND EXISTS(
                   SELECT 1 FROM reservation_request_links l WHERE l.dispatch_id=s.dispatch_id AND l.provider_request_id=x.rid
                   UNION ALL SELECT 1 FROM reservation_turn_links l WHERE l.dispatch_id=s.dispatch_id AND l.native_request_id=x.rid
                 )) AS request_hit,
                 (NULLIF(x.tid,'') IS NOT NULL AND EXISTS(
                   SELECT 1 FROM reservation_request_links l WHERE l.dispatch_id=s.dispatch_id AND (l.native_turn_id=x.tid OR l.local_turn_id=x.tid)
                   UNION ALL SELECT 1 FROM reservation_turn_links l WHERE l.dispatch_id=s.dispatch_id AND l.native_turn_id=x.tid
                 )) AS turn_hit
               FROM evidence_input x JOIN sessions s ON s.provider=x.provider AND s.profile_ref=x.scope AND s.native_session_ref=x.sid),
             evidence AS (
               SELECT count(*) AS n,coalesce(max(request_hit),0) AS by_request,
                 coalesce(max(turn_hit),0) AS by_turn FROM candidates),
             eligible AS (
               SELECT did FROM candidates,evidence
               WHERE (NOT by_request OR request_hit) AND (NOT by_turn OR turn_hit)
                 AND (by_request OR by_turn OR (n=1
                   AND NOT EXISTS(SELECT 1 FROM billing_identities i WHERE i.dispatch_id=did)
                   AND NOT EXISTS(SELECT 1 FROM dispatch_billing_pins p WHERE p.dispatch_id=did))))";

impl OrchestrationStore {
    fn usage_matches(
        &self,
        provider: &str,
        account: &str,
        session: &str,
        request: Option<&str>,
        turn: Option<&str>,
        owner: Option<&str>,
    ) -> Result<Matches> {
        if session.trim().is_empty() {
            return Ok(Matches::default());
        }
        // If both dimensions match at least one dispatch, require the
        // intersection. A generic repeated local turn can still intersect a
        // unique request. A request on A and a native turn on B cannot.
        self.conn.prepare_cached(
            &format!("WITH evidence_input(provider,scope,sid,rid,tid) AS (VALUES(?1,?2,?3,?4,?5)), {ELIGIBILITY}
             SELECT n,by_request OR by_turn,(SELECT count(*) FROM eligible),
                    (SELECT min(did) FROM eligible),EXISTS(SELECT 1 FROM eligible WHERE did=?6)
             FROM evidence")
        ).and_then(|mut stmt|stmt.query_row(
            params![provider,account,session,request,turn,owner],
            |r|Ok(Matches{candidates:r.get(0)?,positive:r.get(1)?,count:r.get(2)?,first:r.get(3)?,contains_owner:r.get(4)?})
        )).map_err(|e|store_err("check request and turn ownership",e))
    }

    pub(super) fn scoped_dispatch(
        &self,
        provider: &str,
        account: &str,
        session: &str,
        request: Option<&str>,
        turn: Option<&str>,
    ) -> Result<Option<String>> {
        Ok(self
            .usage_matches(provider, account, session, request, turn, None)?
            .unique())
    }

    pub(in crate::orchestration) fn resolve_usage_owner(
        &self,
        input: &CanonicalUsageInput,
        prior: Option<&str>,
        request: Option<&str>,
        turn: Option<&str>,
        previous: Option<&(Option<String>, Option<String>)>,
    ) -> Result<Option<String>> {
        // Anonymous counter boundaries never prove a task, even when
        // a historical session currently has exactly one eligible owner.
        if matches!(
            input.usage_quality.as_str(),
            "ambiguous" | "unallocated" | "snapshot"
        ) {
            return Ok(None);
        }
        let lookup = |rid: Option<&str>, tid: Option<&str>, owner: Option<&str>| {
            self.usage_matches(
                &input.provider_instance,
                &input.account_scope,
                &input.session_id,
                rid,
                tid,
                owner,
            )
        };
        let combined = lookup(request, turn, prior)?;
        let reject = |key: &'static str| OrchestrationError::new(ErrorCode::Conflict, false, key);
        // A duplicate record key must not erase an earlier contradiction
        // by replacing both IDs in an otherwise plausible correction.
        if let Some((old_req, old_turn)) = previous {
            let old = (old_req.as_deref(), old_turn.as_deref());
            if old != (request, turn) {
                let candidate = prior.or_else(|| {
                    (combined.count == 1)
                        .then_some(combined.first.as_deref())
                        .flatten()
                });
                let existing = lookup(old.0, old.1, candidate)?;
                if existing.positive
                    && (existing.count == 0 || (candidate.is_some() && !existing.contains_owner))
                {
                    return Err(reject("orch.error.usageAttributionMismatch"));
                }
            }
        }
        let Some(owner) = prior else {
            return Ok(combined.unique());
        };
        // Inherit only compatible evidence. A transcript without a dispatch
        // must not overwrite the earlier row by keeping its dispatch_id while
        // supplying a conflicting request or native turn.
        if combined.contradicts() {
            return Err(reject("orch.error.usageAttributionMismatch"));
        }
        let incoming = if (request, turn) == (input.request_id.as_deref(), input.turn_id.as_deref())
        {
            combined
        } else {
            lookup(input.request_id.as_deref(), input.turn_id.as_deref(), prior)?
        };
        if incoming.contradicts() {
            return Err(reject("orch.error.usageAttributionMismatch"));
        }
        if input.dispatch_id.is_none() && (incoming.count != 1 || !incoming.contains_owner) {
            // A detached historical synthetic event may predate sessions.
            // Such a fallback cannot supply proof for a signed account.
            let protected = incoming.candidates > 0
                || self
                    .conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM billing_identities WHERE dispatch_id=?1
                     UNION ALL SELECT 1 FROM dispatch_billing_pins WHERE dispatch_id=?1)",
                        [owner],
                        |r| r.get::<_, bool>(0),
                    )
                    .map_err(|e| store_err("verify prior usage account", e))?;
            if protected {
                return Err(reject("orch.error.usageReconciliationAmbiguous"));
            }
        }
        Ok(Some(owner.to_owned()))
    }

    // The JSONL scanners have no explicit dispatch. A formerly unique match
    // can become ambiguous without excluding the old owner. Recheck the same
    // uniqueness condition as a fresh import, including session-only fallback.
    // Direct events retain their explicit owner unless positively contradicted.
    // Preserve the original row and its conservative hold in either dispute.
    // On an unshared session the outer index lookup skips the CTE entirely.
    pub(in crate::orchestration) fn disputed_usage_sql() -> String {
        format!("CASE WHEN u.dispatch_id IS NULL THEN 0
            WHEN u.source_kind='codex_jsonl' AND u.usage_quality IN ('ambiguous','unallocated','snapshot') THEN 1
            WHEN trim(u.session_id)='' THEN 0
            WHEN EXISTS(SELECT 1 FROM sessions x WHERE x.provider=u.provider_instance
              AND x.profile_ref=u.account_scope AND x.native_session_ref=u.session_id
              AND x.dispatch_id!=u.dispatch_id)
            THEN (WITH evidence_input(provider,scope,sid,rid,tid) AS
              (VALUES(u.provider_instance,u.account_scope,u.session_id,u.request_id,u.turn_id)), {ELIGIBILITY}
              SELECT CASE WHEN u.source_kind IN ('codex_jsonl','claude_jsonl')
                THEN (SELECT count(*)!=1 OR min(did)!=u.dispatch_id FROM eligible)
                ELSE (by_request OR by_turn) AND NOT EXISTS(SELECT 1 FROM eligible WHERE did=u.dispatch_id)
              END
              FROM evidence) ELSE 0 END")
    }

    // A new link can resolve a pending import or expose a previous
    // dispatch's contradictory observation under the same provider, label
    // and session. Recheck the relevant scopes as one budget batch.
    pub(in crate::orchestration) fn reconcile_usage_link(
        &mut self,
        dispatch: &str,
        now: i64,
    ) -> Result<()> {
        let sessions=self.conn.prepare("SELECT DISTINCT native_session_ref FROM sessions WHERE dispatch_id=?1 AND native_session_ref IS NOT NULL")
            .and_then(|mut stmt|stmt.query_map([dispatch],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>())
            .map_err(|e|store_err("read native usage sessions",e))?;
        for session in sessions {
            self.attribute_pending(Some(&session), Some(dispatch), now)?;
        }
        let mut relevant = self.usage_peers(dispatch)?;
        relevant.insert(dispatch.to_owned());
        self.reconcile_dispatch_batch(relevant.iter().map(String::as_str), now)?;
        Ok(())
    }

    pub(super) fn usage_peers(&self, dispatch: &str) -> Result<BTreeSet<String>> {
        let disputed = Self::disputed_usage_sql();
        self.conn.prepare(&format!(
            "SELECT DISTINCT u.dispatch_id FROM sessions s JOIN usage_records u
               ON u.provider_instance=s.provider AND u.account_scope=s.profile_ref AND u.session_id=s.native_session_ref
             WHERE s.dispatch_id=?1 AND u.dispatch_id IS NOT NULL AND u.dispatch_id!=?1
               AND EXISTS(SELECT 1 FROM budget_reservations r WHERE r.dispatch_id=u.dispatch_id AND r.state IN ('settled','released'))
               AND ({disputed})"
        )).and_then(|mut stmt|stmt.query_map([dispatch],|r|r.get::<_,String>(0))?.collect())
            .map_err(|e|store_err("read related budget owners",e))
    }
}
