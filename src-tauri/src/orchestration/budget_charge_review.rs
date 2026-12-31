//! Compare an earlier debit against the same authoritative turn cost
//! used for settlement. Reading a proposal must never reconcile the ledger.
use super::{OrchestrationError, OrchestrationStore, TurnCosts, invalid_ledger, parse_nano};
use crate::orchestration::{billing_admission, billing_identity};
use rusqlite::params;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

type Result<T> = std::result::Result<T, OrchestrationError>;

impl OrchestrationStore {
    pub(super) fn current_turn_cost(
        &self,
        dispatch: &str,
        turn: &str,
        costs: &TurnCosts,
        fenced: bool,
    ) -> Result<Option<u128>> {
        if fenced || self.has_statement(dispatch, turn)? {
            self.confirmed_turn_cost(dispatch, turn, costs, fenced)
        } else {
            Ok(costs.cost(turn))
        }
    }

    /// Only the initial, successfully settled attempt can be reused as
    /// evidence for a sibling. Release neither a disputed charge nor a hold.
    pub(in crate::orchestration) fn review_initial_charge(
        &self,
        dispatch: &str,
        run: &str,
        reserved: &str,
        at: i64,
        now: i64,
    ) -> Result<(u128, String)> {
        let run_scope = format!("run:{run}");
        let raw: String = self
            .conn
            .query_row(
                "SELECT settled_nano FROM budget_reservations
                 WHERE dispatch_id=?1 AND scope_key=?2 AND turn_id='turn-1' AND state='settled'
                   AND reserved_nano=?3 AND updated_at_ms BETWEEN ?4 AND ?5",
                params![dispatch, run_scope, reserved, at, now],
                |row| row.get(0),
            )
            .map_err(|_| invalid_ledger())?;
        let debit = parse_nano(&raw)?;
        if debit.to_string() != raw || raw.len() > 18 {
            return Err(invalid_ledger());
        }
        let identity = self.initial_pin(dispatch, at)?;
        let mut snapshots = Vec::new();
        let mut q = self
            .conn
            .prepare(
                "SELECT scope_key,limit_nano,reserved_nano,reset_at_ms,updated_at_ms,
                    state='settled' AND turn_id='turn-1' AND settled_nano=?2
                       AND updated_at_ms BETWEEN ?3 AND ?4
             FROM budget_reservations WHERE dispatch_id=?1 ORDER BY scope_key LIMIT 33",
            )
            .map_err(|_| invalid_ledger())?;
        let mut rows = q
            .query(params![dispatch, raw, at, now])
            .map_err(|_| invalid_ledger())?;
        while let Some(row) = rows.next().map_err(|_| invalid_ledger())? {
            let scope: String = row.get(0).map_err(|_| invalid_ledger())?;
            let limit: String = row.get(1).map_err(|_| invalid_ledger())?;
            let held: String = row.get(2).map_err(|_| invalid_ledger())?;
            let reset: Option<i64> = row.get(3).map_err(|_| invalid_ledger())?;
            let updated: i64 = row.get(4).map_err(|_| invalid_ledger())?;
            let matches: bool = row.get(5).map_err(|_| invalid_ledger())?;
            if !matches
                || snapshots.len() >= 32
                || (scope.starts_with("acct:") || scope.starts_with("account:"))
                    && identity
                        .as_ref()
                        .is_none_or(|(id, _)| !billing_admission::applies(&scope, &id.account))
            {
                return Err(invalid_ledger());
            }
            snapshots.push(json!([scope, limit, held, reset, updated]));
        }
        let costs = self.compute_dispatch_turn_costs(dispatch, false, now)?;
        let proof = self.initial_records(dispatch, costs.uses_initial_responses)?;
        if self.current_turn_cost(dispatch, "turn-1", &costs, false)? != Some(debit) {
            return Err(invalid_ledger());
        }
        let binding = json!([
            "taomni.delegated.initial-charge.v1",
            dispatch,
            run,
            raw,
            identity,
            snapshots,
            proof
        ]);
        Ok((debit, hex::encode(Sha256::digest(binding.to_string()))))
    }

    fn initial_pin(
        &self,
        dispatch: &str,
        at: i64,
    ) -> Result<Option<(billing_identity::Identity, Value)>> {
        let (count, epoch, encoded): (i64, Option<i64>, Option<String>) = self.conn.query_row(
            "SELECT count(*),min(epoch),min(identity_json) FROM dispatch_billing_pins WHERE dispatch_id=?1",
            [dispatch], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
        ).map_err(|_| invalid_ledger())?;
        if count == 0 {
            return Ok(None);
        }
        if count != 1 || epoch != Some(1) {
            return Err(invalid_ledger());
        }
        let id: billing_identity::Identity =
            serde_json::from_str(&encoded.ok_or_else(invalid_ledger)?)
                .map_err(|_| invalid_ledger())?;
        self.check_login_generation(&id)?;
        let key = billing_admission::proof_key(&id)?;
        let binding = billing_identity::reservation_witness(self, dispatch, &id, at, &key)?
            .ok_or_else(invalid_ledger)?;
        Ok(Some((id, binding)))
    }

    // Bind even a same-price correction. Return only a local digest. Never
    // disclose provider request identifiers, source records or account names.
    fn initial_records(&self, dispatch: &str, include_responses: bool) -> Result<String> {
        let mut hash = Sha256::new();
        let base = [
            "SELECT json_array(record_key,source_kind,provider_instance,account_scope,model,session_id,turn_id,
             request_id,category,input_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_1h_tokens,
             output_tokens,reasoning_tokens,usage_quality,price_quality,reported_cost_nano,estimated_cost_nano,
             pricing_version,pricing_window_id,observed_at_ms,updated_at_ms,correction_reason,cache_write_basis,
             messages_tier,messages_speed,messages_thinking_at)
             FROM usage_records WHERE dispatch_id=?1 ORDER BY record_key LIMIT 257",
            "SELECT json_array(reservation_turn_id,native_turn_id,native_request_id)
             FROM reservation_turn_links WHERE dispatch_id=?1 ORDER BY 1 LIMIT 257",
            "SELECT json_array(reservation_turn_id,local_turn_id,native_turn_id,provider_request_id)
             FROM reservation_request_links WHERE dispatch_id=?1 ORDER BY 1 LIMIT 257",
            "SELECT json_array(reservation_turn_id,provider_instance,native_session_ref,native_turn_id,
             receipt_id,revision,amount_nano,confirmed_at_ms)
             FROM fenced_turn_final_costs WHERE dispatch_id=?1 ORDER BY 1 LIMIT 257",
        ];
        // Append measurements only for a newly corroborated cost. Other
        // settlement paths retain their existing authorization fingerprints.
        let measurements = include_responses.then_some(
            "SELECT json_array(m.operation_id,m.response_ref,m.epoch,m.profile_generation,m.input_tokens,
                m.output_tokens,m.cache_read,m.codex_writes,m.codex_writes_30m,m.codex_writes_12h,
                m.reasoning,m.codex_service_tier,e.kind,e.target_ref,e.state,e.created_at,e.updated_at)
             FROM model_response_usage m LEFT JOIN effects e ON e.operation_id=m.operation_id
             WHERE m.dispatch_id=?1 AND m.provider='codex' ORDER BY m.seq LIMIT 257",
        );
        for sql in base.into_iter().chain(measurements) {
            let mut q = self.conn.prepare(sql).map_err(|_| invalid_ledger())?;
            let entries = q
                .query_map([dispatch], |r| r.get::<_, String>(0))
                .map_err(|_| invalid_ledger())?;
            hash.update([0]);
            for (index, entry) in entries.enumerate() {
                let raw = entry.map_err(|_| invalid_ledger())?;
                if index >= 256 || raw.len() > 16 * 1024 {
                    return Err(invalid_ledger());
                }
                hash.update([1]);
                hash.update(Sha256::digest(raw));
            }
        }
        Ok(hex::encode(hash.finalize()))
    }
}
