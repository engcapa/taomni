//! A signed request-count ceiling is an admission bound, not proof that
//! all funded requests have been metered. Keep an interrupted or unmetered
//! original request funded until its authoritative charge is verified.
use super::{OrchestrationError, OrchestrationStore};
use crate::orchestration::scheduler::store_err;
use rusqlite::params;
use std::collections::{BTreeSet, HashMap};

impl OrchestrationStore {
    pub(super) fn unresolved_signed_model_turns(
        &self,
        dispatch: &str,
        known_records: &HashMap<String, String>,
    ) -> Result<BTreeSet<String>, OrchestrationError> {
        let signed: BTreeSet<String> = self
            .conn
            .prepare("SELECT turn_id FROM model_turn_ceilings WHERE dispatch_id=?1")
            .and_then(|mut q| {
                q.query_map([dispatch], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()
            })
            .map_err(|e| store_err("read signed model turns", e))?;
        if signed.is_empty() {
            return Ok(signed);
        }

        // A generic effect reconciliation changes delivery state, not the
        // original metering evidence. A clean transport can also expressly
        // retain a NULL input/output meter. Neither is a known charge.
        // Receipt::finish samples wall time independently of the send;
        // a clock rollback cannot erase an earlier durable unknown outcome.
        let operations: Vec<(String, bool)> = self.conn.prepare(
            "WITH original AS (
               SELECT e.operation_id, (
                    e.state IN ('dispatched','unknown')
                    OR coalesce(e.evidence_ref='crash_after_dispatch',0)
                    OR EXISTS(SELECT 1 FROM events v
                        WHERE v.event_type='model.receipt' AND v.entity_id=e.operation_id
                          AND v.run_id IS NULL AND v.revision=1
                          AND CASE WHEN json_valid(v.projection_json) THEN
                            json(v.projection_json)=json_object('operationId',e.operation_id,'status','unknown')
                            ELSE 0 END)) AS uncertain_send,
                    e.state='confirmed' AND EXISTS(SELECT 1 FROM model_response_usage m
                        WHERE m.operation_id=e.operation_id AND m.dispatch_id=e.dispatch_id
                          AND (m.input_tokens IS NULL OR m.output_tokens IS NULL)) AS missing_meter
               FROM effects e WHERE e.dispatch_id=?1 AND e.kind='model.request'
             ) SELECT operation_id,uncertain_send FROM original
               WHERE uncertain_send OR missing_meter"
        ).and_then(|mut q| {
            q.query_map([dispatch], |r| Ok((r.get(0)?,r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()
        }).map_err(|e| store_err("read unmetered model requests", e))?;

        let mut held = BTreeSet::new();
        for (operation, uncertain_send) in operations {
            // Only a unique original send witness may separate this request
            // from the dispatch's other signed epochs. It was written in the
            // same writer transaction as the effect, with the pinned epoch.
            let (count, epoch, seq): (i64, Option<i64>, Option<i64>) = self.conn.query_row(
                "SELECT count(*),max(CASE WHEN
                    v.entity_id=e.dispatch_id AND v.run_id=e.run_id
                    AND d.task_id=e.task_id AND t.run_id=e.run_id
                    AND typeof(v.created_at)='integer' AND typeof(e.created_at)='integer'
                    AND v.created_at=e.created_at AND d.created_at<=e.created_at
                    AND typeof(v.revision)='integer' AND v.revision BETWEEN 1 AND d.epoch
                    AND json(v.projection_json)=json_object('operationId',e.operation_id)
                    AND EXISTS(SELECT 1 FROM dispatch_billing_pins p
                        WHERE p.dispatch_id=e.dispatch_id AND p.epoch=v.revision
                        AND p.profile_generation=v.generation
                        AND p.verified_at_ms<=e.created_at)
                    AND NOT EXISTS(SELECT 1 FROM model_response_usage m
                        WHERE m.operation_id=e.operation_id AND m.dispatch_id=e.dispatch_id
                          AND (m.input_tokens IS NULL OR m.output_tokens IS NULL)
                          AND (m.epoch!=v.revision OR m.profile_generation!=v.generation))
                    AND NOT EXISTS(SELECT 1 FROM events r WHERE r.event_type='model.receipt'
                        AND r.entity_id=e.operation_id AND r.run_id IS NULL AND r.revision=1
                        AND CASE WHEN json_valid(r.projection_json) THEN
                            json(r.projection_json)=json_object('operationId',e.operation_id,'status','unknown')
                            ELSE 0 END AND (r.seq<=v.seq OR r.generation!=v.generation))
                    THEN v.revision END),max(v.seq)
                 FROM effects e JOIN dispatches d ON d.id=e.dispatch_id
                 JOIN tasks t ON t.id=d.task_id
                 JOIN events v ON v.event_type='model.dispatched'
                   AND CASE WHEN json_valid(v.projection_json) THEN
                     json_extract(v.projection_json,'$.operationId')=e.operation_id
                     ELSE 0 END
                 WHERE e.dispatch_id=?1 AND e.operation_id=?2",
                params![dispatch, operation],
                |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
            ).map_err(|e| store_err("resolve unmetered model request epoch", e))?;
            let (1, Some(epoch), Some(seq)) = (count, epoch, seq) else {
                // An actual gap exists, but its turn cannot be distinguished.
                // Do not invent an epoch or release this dispatch's signed
                // reservations on that assumption.
                return Ok(signed);
            };
            let turn = if epoch == 1 {
                "turn-1".to_owned()
            } else {
                format!("resume-{epoch}")
            };
            if !signed.contains(&turn) {
                continue;
            }
            // An actual unknown send has no original completed response
            // identity. Only the existing full signed turn statement can
            // independently settle it. For a *confirmed* response without
            // counts, a later exact known log can prove its existing charge.
            if uncertain_send
                || !super::model_meter::known_missing_meter(
                    self,
                    dispatch,
                    &operation,
                    epoch,
                    seq,
                    &turn,
                    known_records,
                )?
            {
                held.insert(turn);
            }
        }
        Ok(held)
    }
}
