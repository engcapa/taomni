//! Worker language history is factual metadata, not a new owner review,
//! source read or result claim. Require the exact original receipts before
//! depicting a selected unfinished symbol operation as active.
use super::*;
use crate::orchestration::worker_sessions::Scope;

pub(super) fn scope(action: &str) -> Option<Scope> {
    Scope::from_action(action).filter(|scope| scope.language())
}

pub(super) struct Witness<'a> {
    pub operation: &'a str,
    pub task: &'a str,
    pub dispatch: &'a str,
    pub epoch: i64,
    pub scope: Scope,
    pub state: &'a str,
    pub started: i64,
    pub updated: i64,
    pub expires: i64,
    pub recipe: &'a str,
    pub exit: Option<u8>,
}

impl Witness<'_> {
    pub(super) fn verify(&self, s: &OrchestrationStore) -> Result<Option<&'static str>> {
        let recipe = match self.scope {
            Scope::Definition => "cpp-definition",
            Scope::References => "cpp-references",
            Scope::Rename => "cpp-rename-preview",
            _ => return Err(denied()),
        };
        let legal = match self.state {
            "reading" => self.updated == self.started && self.exit.is_none(),
            "ready" => {
                self.started <= self.updated && self.updated < self.expires && self.exit == Some(0)
            }
            // Cancellation can legitimately follow expiry during local
            // retirement. It never has a completed language result.
            "cancelling" => self.started <= self.updated && self.exit.is_none(),
            _ => false,
        };
        if self.recipe != recipe
            || !legal
            || self.updated > now_ms()
            || !self
                .expires
                .checked_sub(self.started)
                .is_some_and(|n| (1..=90_000).contains(&n))
        {
            return Err(denied());
        }
        let view = self.original_view(s)?;
        self.events(s, view)?;
        Ok(view)
    }

    fn original_view(&self, s: &OrchestrationStore) -> Result<Option<&'static str>> {
        // Count the complete master audit rather than the matching subset.
        // Owner-line decisions use independent suffixed operation IDs.
        let mut q = s
            .conn
            .prepare(
                "SELECT CASE WHEN actor='desktop:main' AND decision='confirmed'
                  AND result=?2 AND typeof(created_at)='integer' AND created_at=?3
                  THEN policy END
             FROM audit_log WHERE operation_id=?1 LIMIT 2",
            )
            .map_err(|_| denied())?;
        let policies = q
            .query_map(params![self.operation, self.state, self.started], |r| {
                r.get::<_, String>(0)
            })
            .map_err(|_| denied())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|_| denied())?;
        let [policy] = policies.as_slice() else {
            return Err(denied());
        };
        if policy == self.scope.policy() {
            return Ok(None);
        }
        match (self.scope, policy.as_str()) {
            (Scope::Definition, "worker.language.header.definition.v1")
            | (Scope::References, "worker.language.header.references.v1") => {
                Ok(Some("publicHeader"))
            }
            (Scope::Definition, "worker.language.headers.definition.v1")
            | (Scope::References, "worker.language.headers.references.v1") => {
                Ok(Some("publicHeaders"))
            }
            (Scope::Rename, "worker.language.headers.rename-preview.v1") => {
                Ok(Some("publicRename"))
            }
            _ => Err(denied()),
        }
    }

    fn event_body(&self, state: &str, view: Option<&str>) -> String {
        // Same shape and insertion order as Operation::event, including
        // exact omission of the view for an ordinary single-file review.
        let mut event =
            json!({"operationId":self.operation,"state":state,"action":self.scope.action()});
        if let Some(view) = view {
            event["view"] = json!(view);
        }
        event.to_string()
    }

    fn events(&self, s: &OrchestrationStore, view: Option<&str>) -> Result<()> {
        let run: String = s
            .conn
            .query_row("SELECT run_id FROM tasks WHERE id=?1", [self.task], |r| {
                r.get(0)
            })
            .map_err(|_| denied())?;
        // The events are keyed by dispatch, but operation ID binds the
        // receipt. Check all matching current-generation events to detect
        // an independent contradictory dispatch/epoch/view. Limit output,
        // not the scanned prefix; a valid operation has at most two
        // events while nonterminal. Bound JSON decoding before extraction.
        let mut q=s.conn.prepare(
            "SELECT seq,run_id,entity_id,revision,created_at,projection_json
             FROM events WHERE generation=?1 AND event_type='domain.session.operation'
               AND (CASE WHEN length(CAST(projection_json AS BLOB)) BETWEEN 1 AND 65536
                    THEN CASE WHEN json_valid(projection_json) THEN json_extract(projection_json,'$.operationId') END END)=?2
             ORDER BY seq LIMIT 3"
        ).map_err(|_|denied())?;
        let mut rows = q
            .query(params![s.generation(), self.operation])
            .map_err(|_| denied())?;
        let mut previous = 0i64;
        let mut expected = vec![("reading", self.started)];
        if self.state != "reading" {
            expected.push((self.state, self.updated));
        }
        for (phase, at) in expected {
            let row = rows.next().map_err(|_| denied())?.ok_or_else(denied)?;
            let seq: i64 = row.get(0).map_err(|_| denied())?;
            let owner: Option<String> = row.get(1).map_err(|_| denied())?;
            let dispatch: String = row.get(2).map_err(|_| denied())?;
            let epoch: i64 = row.get(3).map_err(|_| denied())?;
            let time: i64 = row.get(4).map_err(|_| denied())?;
            let body: String = row.get(5).map_err(|_| denied())?;
            if seq <= previous
                || owner.as_deref() != Some(run.as_str())
                || dispatch != self.dispatch
                || epoch != self.epoch
                || time != at
                || body != self.event_body(phase, view)
            {
                return Err(denied());
            }
            previous = seq;
        }
        if rows.next().map_err(|_| denied())?.is_some() {
            return Err(denied());
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "language_history_evidence_tests.rs"]
mod tests;
