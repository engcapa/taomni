//! Publish the first 80% crossing of a policy period in the ledger transaction.
use super::budget_store::{BudgetScopeStatus, POLICY_KEY, invalid_ledger, parse_nano};
use super::contract::OrchestrationError;
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::params;
use serde_json::json;

impl OrchestrationStore {
    pub(super) fn check_budget_warning(
        &self,
        scope: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let status = self.query_budget_status(scope)?;
        self.publish_budget_warning(&status, parse_nano(&status.total_committed_nano)?, now)?;
        Ok(())
    }

    pub(super) fn publish_budget_warning(
        &self,
        status: &BudgetScopeStatus,
        committed: u128,
        now: i64,
    ) -> Result<bool, OrchestrationError> {
        let limit = parse_nano(&status.limit_nano)?;
        if status.warned_80 || limit == 0 || committed < limit - limit / 5 {
            return Ok(false);
        }
        let changed = self.conn.execute(
            "UPDATE budget_reservations SET warned_80=1,updated_at_ms=?3
             WHERE scope_key=?1 AND dispatch_id=?2 AND turn_id=?2 AND state='policy' AND warned_80=0",
            params![status.scope_key, POLICY_KEY, now],
        ).map_err(|e| store_err("mark budget warning", e))?;
        if changed != 1 {
            return Err(invalid_ledger());
        }
        self.append_event(
            None,
            &status.scope_key,
            1,
            "budget.warning_80",
            &json!({"scopeKey":status.scope_key,"projectedNano":committed.to_string(),
                "limitNano":status.limit_nano,"resetAtMs":status.reset_at_ms}),
            now,
        )
        .map_err(|e| store_msg_err(&e))?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::contract::AuthenticatedPrincipal;

    fn warnings(s: &OrchestrationStore) -> Vec<String> {
        s.conn
            .prepare(
                "SELECT json_extract(projection_json,'$.projectedNano')
            FROM events WHERE event_type='budget.warning_80' ORDER BY seq",
            )
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn r79_actual_cost_unknown_floor_and_lower_limit_warn_once_per_period() {
        let mut s = OrchestrationStore::open_in_memory("warning").unwrap();
        let scope = "source:codex";
        let owner = AuthenticatedPrincipal::desktop_human("main", 100);
        s.set_budget_policy(scope, 101, Some(200), 100).unwrap();
        s.reserve_budget_turn(scope, "a", "1", Some(1), true, 101)
            .unwrap();
        s.settle_budget_turn(scope, "a", "1", 80, "unknown", 102)
            .unwrap();
        assert!(warnings(&s).is_empty());
        s.settle_budget_turn(scope, "a", "1", 81, "unknown", 103)
            .unwrap();
        s.settle_budget_turn(scope, "a", "1", 90, "settled", 104)
            .unwrap();
        assert_eq!(warnings(&s), ["81"]);
        s.renew_budget_policy(&owner, scope, 200, 300, 100, 201)
            .unwrap();
        s.reserve_budget_turn(scope, "b", "1", Some(1), true, 202)
            .unwrap();
        s.settle_budget_turn(scope, "b", "1", 110, "settled", 203)
            .unwrap();
        assert!(s.query_budget_status(scope).unwrap().blocked);
        s.renew_budget_policy(&owner, scope, 300, 400, 100, 301)
            .unwrap();
        s.reserve_budget_turn(scope, "c", "1", Some(40), true, 302)
            .unwrap();
        s.set_budget_policy(scope, 50, None, 303).unwrap();
        s.set_budget_policy(scope, 40, None, 304).unwrap();
        assert_eq!(warnings(&s), ["81", "110", "40"]);
        assert_eq!(
            super::super::run_budget::status(&s, scope).unwrap()["warned80"],
            true
        );
    }

    #[test]
    fn r79_failed_notification_rolls_back_reservation_or_settlement_and_retries_once() {
        let mut s = OrchestrationStore::open_in_memory("warning-retry").unwrap();
        s.set_budget_policy("scope", 100, None, 10).unwrap();
        s.conn
            .execute_batch(
                "CREATE TRIGGER reject_warning BEFORE INSERT ON events
            WHEN NEW.event_type='budget.warning_80' BEGIN SELECT RAISE(ABORT,'fixture'); END;",
            )
            .unwrap();
        assert!(
            s.reserve_budget_turn("scope", "d", "t", Some(80), true, 11)
                .is_err()
        );
        assert_eq!(s.query_budget_status("scope").unwrap().reserved_nano, "0");
        s.reserve_budget_turn("scope", "d", "t", Some(10), true, 12)
            .unwrap();
        assert!(
            s.settle_budget_turn("scope", "d", "t", 90, "settled", 13)
                .is_err()
        );
        let status = s.query_budget_status("scope").unwrap();
        assert_eq!(status.reserved_nano, "10");
        assert!(!status.warned_80);
        s.conn.execute_batch("DROP TRIGGER reject_warning").unwrap();
        s.settle_budget_turn("scope", "d", "t", 90, "settled", 14)
            .unwrap();
        s.settle_budget_turn("scope", "d", "t", 90, "settled", 15)
            .unwrap();
        assert_eq!(warnings(&s), ["90"]);
    }

    #[test]
    fn r79_batch_checks_final_total_without_intermediate_warning() {
        use crate::orchestration::usage_ledger::CanonicalUsageInput;
        let mut s = OrchestrationStore::open_in_memory("batch").unwrap();
        s.set_budget_policy("scope", 100, None, 10).unwrap();
        for (turn, estimate, actual) in [("a", 1, 70), ("b", 50, 1)] {
            s.reserve_budget_turn("scope", "d", turn, Some(estimate), true, 11)
                .unwrap();
            let input = CanonicalUsageInput {
                record_key: turn.into(),
                source_kind: "realtime_provisional".into(),
                provider_instance: "claude-code".into(),
                account_scope: "acct".into(),
                model: "claude-sonnet-4".into(),
                session_id: "session".into(),
                turn_id: Some(turn.into()),
                request_id: Some(format!("req-{turn}")),
                dispatch_id: Some("d".into()),
                category: "primary".into(),
                non_cached_input: 0,
                cache_read: 0,
                cache_write_5m: 0,
                cache_write_1h: 0,
                output: 0,
                reasoning: 0,
                usage_quality: "confirmed".into(),
                reported_cost_nano: Some(actual),
                observed_at_ms: 12,
                correction_reason: None,
            };
            s.upsert_canonical_usage(&input, 12).unwrap();
        }
        s.settle_dispatch_budgets("d", "settled", 13).unwrap();
        assert_eq!(s.query_budget_status("scope").unwrap().settled_nano, "71");
        assert!(warnings(&s).is_empty());
    }
}
