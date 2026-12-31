//! Cross-source usage reconciliation, dispatch attribution backfill, and restart budget sync
//! extracted from `usage_ledger.rs` (R5-07 / R4-09).

use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use super::usage_ledger::CanonicalUsageInput;
use rusqlite::{Params, params};

#[path = "usage_attribution.rs"]
mod attribution;

pub(super) type UsageExistingRow = (
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn map_cross_source_row(
    r: &rusqlite::Row<'_>,
) -> rusqlite::Result<(String, String, UsageExistingRow)> {
    Ok((
        r.get::<_, String>(0)?,
        r.get::<_, String>(1)?,
        (
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
            r.get(6)?,
            r.get(7)?,
            r.get(8)?,
            r.get(9)?,
            r.get(10)?,
            r.get(11)?,
            r.get(12)?,
        ),
    ))
}

/// Never let SQLite's arbitrary first row resolve two possible observations
/// into one billable request. The caller's transaction stays unchanged on
/// ambiguity, including the file cursor; a later identity-backed repair can retry.
fn unique_match(
    conn: &rusqlite::Connection,
    sql: &str,
    args: impl Params,
) -> Result<Option<(String, String, UsageExistingRow)>, OrchestrationError> {
    let mut stmt = conn
        .prepare(sql)
        .map_err(|e| store_err("prepare usage match", e))?;
    let mut rows = stmt
        .query_map(args, map_cross_source_row)
        .map_err(|e| store_err("query usage match", e))?;
    let first = rows
        .next()
        .transpose()
        .map_err(|e| store_err("read usage match", e))?;
    if rows
        .next()
        .transpose()
        .map_err(|e| store_err("read usage match", e))?
        .is_some()
    {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.usageReconciliationAmbiguous",
        ));
    }
    Ok(first)
}

impl OrchestrationStore {
    /// Strict cross-source reconciliation (`realtime_provisional` <-> confirmed JSONL) (R5-07):
    /// - Rule 1: When `input.request_id` is `Some(rid)`, match exact `request_id = rid` first.
    ///   NEVER collide with an existing row holding a different non-null `request_id`!
    ///   Only if no exact `request_id` exists, fall back to a legacy `request_id IS NULL` row
    ///   whose `turn_id` equals `rid` or `input.turn_id`.
    /// - Rule 2: When `input.request_id` is `None` and `input.turn_id` is `Some(tid)`, match only
    ///   a row whose `(turn_id = tid AND (request_id IS NULL OR request_id = tid))` or
    ///   `(turn_id IS NULL AND request_id = tid)` so multi-request turns never collapse into one.
    /// - Rule 3: When both `request_id` and `turn_id` are `None`, match only rows where both
    ///   `request_id IS NULL AND turn_id IS NULL` for the same model within 120s.
    pub(super) fn find_cross_source_usage_match(
        &self,
        input: &CanonicalUsageInput,
        match_confirmed: bool,
    ) -> Result<Option<(String, String, UsageExistingRow)>, OrchestrationError> {
        let source_filter = if match_confirmed {
            "usage_quality = 'confirmed' AND source_kind != 'realtime_provisional'"
        } else {
            "source_kind = 'realtime_provisional'"
        };
        if let Some(ref rid) = input.request_id {
            let exact_sql = format!(
                "SELECT record_key, source_kind, input_tokens, cache_read_tokens,
                        cache_write_5m_tokens, cache_write_1h_tokens, output_tokens,
                        reasoning_tokens, usage_quality, reported_cost_nano, dispatch_id,
                        turn_id, request_id
                 FROM usage_records
                 WHERE {source_filter}
                   AND provider_instance = ?1 AND account_scope = ?2
                   AND session_id = ?3 AND category = ?4 AND request_id = ?5
                 ORDER BY observed_at_ms DESC LIMIT 2"
            );
            if let Some(found) = unique_match(
                &self.conn,
                &exact_sql,
                params![
                    input.provider_instance,
                    input.account_scope,
                    input.session_id,
                    input.category,
                    rid
                ],
            )? {
                return Ok(Some(found));
            }
            // Legacy fallback: only match an existing row that has NO provider request_id (`request_id IS NULL`)
            // and whose turn_id matches this request/turn (preserves R4-09 fixtures without merging distinct requests!).
            let legacy_sql = format!(
                "SELECT record_key, source_kind, input_tokens, cache_read_tokens,
                        cache_write_5m_tokens, cache_write_1h_tokens, output_tokens,
                        reasoning_tokens, usage_quality, reported_cost_nano, dispatch_id,
                        turn_id, request_id
                 FROM usage_records
                 WHERE {source_filter}
                   AND provider_instance = ?1 AND account_scope = ?2
                   AND session_id = ?3 AND category = ?4
                   AND request_id IS NULL
                   AND (turn_id = ?5 OR (?6 IS NOT NULL AND turn_id = ?6))
                 ORDER BY observed_at_ms DESC LIMIT 2"
            );
            return unique_match(
                &self.conn,
                &legacy_sql,
                params![
                    input.provider_instance,
                    input.account_scope,
                    input.session_id,
                    input.category,
                    rid,
                    input.turn_id
                ],
            );
        }

        if let Some(ref tid) = input.turn_id {
            let turn_sql = format!(
                "SELECT record_key, source_kind, input_tokens, cache_read_tokens,
                        cache_write_5m_tokens, cache_write_1h_tokens, output_tokens,
                        reasoning_tokens, usage_quality, reported_cost_nano, dispatch_id,
                        turn_id, request_id
                 FROM usage_records
                 WHERE {source_filter}
                   AND provider_instance = ?1 AND account_scope = ?2
                   AND session_id = ?3 AND category = ?4
                   AND ((turn_id = ?5 AND (request_id IS NULL OR request_id = ?5))
                        OR (turn_id IS NULL AND request_id = ?5))
                 ORDER BY observed_at_ms DESC LIMIT 2"
            );
            return unique_match(
                &self.conn,
                &turn_sql,
                params![
                    input.provider_instance,
                    input.account_scope,
                    input.session_id,
                    input.category,
                    tid
                ],
            );
        }

        let session_sql = format!(
            "SELECT record_key, source_kind, input_tokens, cache_read_tokens,
                    cache_write_5m_tokens, cache_write_1h_tokens, output_tokens,
                    reasoning_tokens, usage_quality, reported_cost_nano, dispatch_id,
                    turn_id, request_id
             FROM usage_records
             WHERE {source_filter}
               AND provider_instance = ?1 AND account_scope = ?2
               AND session_id = ?3 AND category = ?4 AND model = ?5
               AND request_id IS NULL AND turn_id IS NULL
               AND ABS(observed_at_ms - ?6) <= 120000
             ORDER BY ABS(observed_at_ms - ?6) ASC LIMIT 2"
        );
        unique_match(
            &self.conn,
            &session_sql,
            params![
                input.provider_instance,
                input.account_scope,
                input.session_id,
                input.category,
                input.model,
                input.observed_at_ms
            ],
        )
    }

    fn attribute_pending(
        &mut self,
        session: Option<&str>,
        target: Option<&str>,
        now: i64,
    ) -> Result<usize, OrchestrationError> {
        // A new link should not scan every unrelated unassigned transcript.
        // On startup advance past unresolved records too. Bound memory even
        // when an entire imported archive cannot yet be attributed.
        let filter = if session.is_some() {
            "AND u.session_id=?2 AND EXISTS(SELECT 1 FROM sessions s WHERE s.dispatch_id=?3
              AND s.provider=u.provider_instance AND s.profile_ref=u.account_scope
              AND s.native_session_ref=u.session_id)"
        } else {
            "AND ?2 IS NULL AND ?3 IS NULL"
        };
        let sql = format!("SELECT u.rowid,u.record_key,u.provider_instance,u.account_scope,u.session_id,u.request_id,u.turn_id
            FROM usage_records u WHERE u.dispatch_id IS NULL AND u.rowid>=?1 {filter}
              AND u.usage_quality NOT IN ('ambiguous','unallocated','snapshot')
            ORDER BY u.rowid LIMIT 128");
        let mut count = 0;
        let mut start = i64::MIN;
        loop {
            let rows = self
                .conn
                .prepare_cached(&sql)
                .and_then(|mut stmt| {
                    stmt.query_map(params![start, session, target], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                            r.get::<_, String>(4)?,
                            r.get::<_, Option<String>>(5)?,
                            r.get::<_, Option<String>>(6)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()
                })
                .map_err(|e| store_err("read pending usage", e))?;
            let Some(last) = rows.last().map(|r| r.0) else {
                break;
            };
            for (_, key, provider, account, sid, rid, tid) in rows {
                let Some(did) = self.scoped_dispatch(
                    &provider,
                    &account,
                    &sid,
                    rid.as_deref(),
                    tid.as_deref(),
                )?
                else {
                    continue;
                };
                if target.is_some_and(|d| d != did) {
                    continue;
                }
                count += self
                    .conn
                    .execute(
                        "UPDATE usage_records SET dispatch_id=?1,updated_at_ms=?2
                     WHERE record_key=?3 AND dispatch_id IS NULL",
                        params![did, now, key],
                    )
                    .map_err(|e| store_err("attribute pending usage", e))?;
            }
            let Some(next) = last.checked_add(1) else {
                break;
            };
            start = next;
        }
        Ok(count)
    }

    pub fn backfill_usage_dispatch_attribution(
        &mut self,
        session: &str,
        dispatch: &str,
        now: i64,
    ) -> Result<usize, OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| s.backfill_usage_dispatch_attribution(session, dispatch, now));
        }
        let count = self.attribute_pending(Some(session), Some(dispatch), now)?;
        let mut affected = self.usage_peers(dispatch)?;
        if count > 0 {
            affected.insert(dispatch.to_owned());
        }
        if !affected.is_empty() {
            self.reconcile_dispatch_batch(affected.iter().map(String::as_str), now)?;
        }
        Ok(count)
    }

    pub(crate) fn reconcile_all_settled_dispatch_budgets(
        &mut self,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| s.reconcile_all_settled_dispatch_budgets(now));
        }
        self.attribute_pending(None, None, now)?;
        let settled_dispatches: Vec<String> = self
            .conn
            .prepare(
                "SELECT DISTINCT d.id FROM dispatches d
                 WHERE (d.state = 'settled' AND (EXISTS(SELECT 1 FROM usage_records u WHERE u.dispatch_id=d.id)
                         OR EXISTS(SELECT 1 FROM billing_turn_statements b WHERE b.dispatch_id=d.id)))
                    OR (d.state='fenced' AND EXISTS(SELECT 1 FROM budget_reservations b WHERE b.dispatch_id=d.id))",
            )
            .and_then(|mut s| {
                s.query_map([], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .map_err(|e| store_err("read settled usage", e))?;
        self.reconcile_dispatch_batch(settled_dispatches.iter().map(String::as_str), now)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_candidate_observations_are_not_arbitrarily_merged() {
        let mut store = OrchestrationStore::open_in_memory("ambiguous-usage").unwrap();
        let mut row = CanonicalUsageInput {
            record_key: "rt-a".into(),
            source_kind: "realtime_provisional".into(),
            provider_instance: "codex".into(),
            account_scope: "account".into(),
            model: "gpt-5-codex".into(),
            session_id: "session".into(),
            turn_id: None,
            request_id: Some("request".into()),
            dispatch_id: None,
            category: "primary".into(),
            non_cached_input: 80,
            cache_read: 0,
            cache_write_5m: 0,
            cache_write_1h: 0,
            output: 20,
            reasoning: 0,
            usage_quality: "provisional".into(),
            reported_cost_nano: None,
            observed_at_ms: 10,
            correction_reason: None,
        };
        store.upsert_canonical_usage(&row, 10).unwrap();
        row.record_key = "rt-b".into();
        store.upsert_canonical_usage(&row, 11).unwrap();
        row.source_kind = "codex_jsonl".into();
        row.record_key = "confirmed".into();
        row.usage_quality = "confirmed".into();
        let error = store
            .atomic(|store| store.upsert_canonical_usage(&row, 12))
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::Conflict);
        assert_eq!(error.message_key, "orch.error.usageReconciliationAmbiguous");
        let count: i64 = store
            .conn
            .query_row("SELECT count(*) FROM usage_records", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 2);
        let pending: i64 = store
            .conn
            .query_row(
                "SELECT count(*) FROM usage_records WHERE source_kind='realtime_provisional'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(pending, 2);
    }
}
