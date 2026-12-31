//! Replace a lapsed prospective account ceiling only after re-verifying
//! the old issuance and every intervening signed period. Both the retirement
//! and the new restriction are inside one writer transaction.
use super::{Change, Entry, Identity, OrchestrationStore, Participant, Result, changed, invalid};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

const REPLACED: &str = "budget.direct.replace.v1";

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::orchestration::billing_receipts::entitlement) struct Previous {
    issued_at_ms: i64,
    reset_at_ms: i64,
    limit_nano: String,
    start_ms: i64,
    end_ms: i64,
    revision: String,
}

pub(super) fn present<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> std::result::Result<Option<Previous>, D::Error> {
    Previous::deserialize(input).map(Some)
}

impl Previous {
    pub(super) fn participant(&self, current: &Participant) -> Participant {
        Participant {
            end_ms: self.end_ms,
            revision: self.revision.clone(),
            ..current.clone()
        }
    }

    pub(super) fn issued(&self) -> i64 {
        self.issued_at_ms
    }

    /// All rows come exclusively from the verified, gap-free snapshot.
    /// The original audit bound the reporting period, not its most recent
    /// revision. Use only the latest verified revision of that period.
    pub(super) fn resolve(
        store: &OrchestrationStore,
        run: &str,
        identity: &Identity,
        row: &Value,
        now: i64,
    ) -> Result<(Entry, Self)> {
        let current = Participant::active(row)?;
        let (at, reset) = Entry::original_times(store, identity, run)?;
        if at <= 0 || reset <= at || reset > now || current.end_ms <= now {
            return Err(changed());
        }
        let mut source = None;
        let mut last = None;
        let periods = row["reports"].as_array().ok_or_else(changed)?;
        if !(1..=32).contains(&periods.len()) {
            return Err(changed());
        }
        for period in periods {
            let start = period["startMs"].as_i64().ok_or_else(changed)?;
            let end = period["endMs"].as_i64().ok_or_else(changed)?;
            if last.is_some_and(|t| t != start) || start < 0 || start >= end || start > now {
                return Err(changed());
            }
            if (start..end).contains(&at) {
                if reset > end || source.is_some() {
                    return Err(changed());
                }
                let revision = period["revision"].as_str().ok_or_else(changed)?.to_owned();
                source = Some((start, end, revision));
            }
            last = Some(end);
        }
        if last != Some(current.end_ms) {
            return Err(changed());
        }
        let (start_ms, end_ms, revision) = source.ok_or_else(changed)?;
        let original = Participant {
            end_ms,
            revision: revision.clone(),
            ..current
        };
        let entry = Entry::inspect(
            store,
            run,
            identity.clone(),
            &original,
            &Change::Withdraw {},
            now,
        )?;
        if entry.reset != reset || entry.issued_at() != Some(at) {
            return Err(changed());
        }
        let previous = Self {
            issued_at_ms: at,
            reset_at_ms: reset,
            limit_nano: entry.amount.clone(),
            start_ms,
            end_ms,
            revision,
        };
        Ok((entry, previous))
    }

    pub(super) fn replace(
        &self,
        s: &mut OrchestrationStore,
        original: &Entry,
        current: &Participant,
        change: &Change,
        now: i64,
    ) -> Result<String> {
        let Change::Replace {
            limit_nano,
            reset_at_ms,
        } = change
        else {
            return Err(invalid());
        };
        if s.conn.is_autocommit()
            || original.issued_at() != Some(self.issued_at_ms)
            || original.reset != self.reset_at_ms
            || original.amount != self.limit_nano
            || self.reset_at_ms > now
            || *reset_at_ms <= now
            || *reset_at_ms > current.end_ms
        {
            return Err(changed());
        }
        original.vacancy(s, *reset_at_ms)?;
        let former = self.participant(current);
        let removed = original.apply(s, &former, &Change::Withdraw {}, now)?;
        let create = Change::Set {
            limit_nano: limit_nano.clone(),
            reset_at_ms: *reset_at_ms,
        };
        let next = original.successor(s, current, &create, now)?;
        let issued = next.apply(s, current, &create, now)?;
        let operation = Uuid::new_v4().to_string();
        let linked = json!({"withdrawal":removed,"issuance":issued}).to_string();
        if s.conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
            VALUES(?1,'desktop:main',?2,'replace',?3,?4)",
                params![operation, REPLACED, linked, now],
            )
            .map_err(|_| changed())?
            != 1
        {
            return Err(changed());
        }
        let event = json!({"operationId":operation,"action":"replace"});
        s.append_event(
            Some(&original.run),
            &operation,
            1,
            "budget.independent_limit",
            &event,
            now,
        )
        .map_err(|_| changed())?;
        let exact:bool=s.conn.query_row(
            "SELECT (SELECT COUNT(*) FROM audit_log WHERE operation_id IN (?1,?2,?3))=3
              AND (SELECT COUNT(*) FROM events WHERE entity_id IN (?1,?2,?3))=3
              AND (SELECT COUNT(*) FROM audit_log a JOIN events e ON a.operation_id=e.entity_id
                 WHERE a.operation_id IN (?1,?2,?3) AND a.actor='desktop:main' AND a.created_at=?4
                  AND e.event_type='budget.independent_limit' AND e.created_at=?4 AND e.generation=?5
                  AND e.run_id=?6 AND e.revision=1 AND (
                   (a.operation_id=?1 AND a.policy=?7 AND a.decision='replace' AND a.result=?8 AND e.projection_json=?9)
                   OR (a.operation_id=?2 AND a.policy='budget.direct.limit.v1' AND a.decision='withdraw'
                     AND json_extract(a.result,'$.reverses')=?10 AND e.projection_json=?11)
                   OR (a.operation_id=?3 AND a.policy='budget.direct.limit.v1' AND a.decision='set'
                     AND e.projection_json=?12)))=3",
            params![operation,removed,issued,now,s.generation(),original.run,REPLACED,linked,event.to_string(),
                original.original_operation()?, json!({"operationId":removed,"action":"withdraw"}).to_string(),
                json!({"operationId":issued,"action":"set"}).to_string()],
            |r|r.get(0)).map_err(|_|changed())?;
        if !exact
            || !original.retired(s)?
            || original
                .successor(s, current, &Change::Withdraw {}, now)?
                .original_operation()?
                != issued
        {
            return Err(changed());
        }
        Ok(operation)
    }
}

// Build a historical local ceiling with the same production storage
// checks and audit records. No test needs to change the machine clock.
#[cfg(test)]
pub(in crate::orchestration::billing_receipts) fn issue_test_limit(
    s: &mut OrchestrationStore,
    run: &str,
    identity: Identity,
    period: &Value,
    reset: i64,
    issued: i64,
    amount: &str,
) -> Result<String> {
    let who: Participant = serde_json::from_value(period.clone()).map_err(|_| invalid())?;
    let create = Change::Set {
        limit_nano: amount.to_owned(),
        reset_at_ms: reset,
    };
    Entry::inspect(s, run, identity, &who, &create, issued)?.apply(s, &who, &create, issued)
}
