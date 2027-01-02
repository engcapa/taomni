//! A confirmed response with a missing meter can be covered by an already
//! authoritative canonical log. Never derive a new charge or assign usage.
use super::{OrchestrationError, OrchestrationStore};
use crate::orchestration::scheduler::store_err;
use rusqlite::{OptionalExtension, params};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

#[allow(clippy::too_many_arguments)]
pub(super) fn known_missing_meter(
    store: &OrchestrationStore,
    dispatch: &str,
    operation: &str,
    epoch: i64,
    send_seq: i64,
    turn: &str,
    known_records: &HashMap<String, String>,
) -> Result<bool, OrchestrationError> {
    let bound: Option<(String, String, String, String)> = store.conn.query_row(
        "SELECT m.provider,e.target_ref,m.response_ref,b.native_session_ref
         FROM model_response_usage m
         JOIN effects e ON e.operation_id=m.operation_id AND e.dispatch_id=m.dispatch_id
         JOIN dispatch_billing_pins p ON p.dispatch_id=m.dispatch_id AND p.epoch=m.epoch
         JOIN billing_identities b ON b.dispatch_id=m.dispatch_id
         WHERE m.operation_id=?1 AND m.dispatch_id=?2 AND m.epoch=?3
           AND m.profile_generation=p.profile_generation
           AND b.profile_generation=m.profile_generation AND b.identity_json=p.identity_json
           AND m.provider IN ('claude-code','codex')
           AND CASE WHEN json_valid(b.identity_json) THEN
                 json_extract(b.identity_json,'$.provider')=m.provider ELSE 0 END
           AND e.kind='model.request' AND e.state='confirmed'
           AND (m.input_tokens IS NULL OR m.output_tokens IS NULL)
           AND (SELECT count(*) FROM events r WHERE r.entity_id=m.operation_id
               AND r.event_type='model.receipt' AND r.run_id IS NULL AND r.revision=1
               AND r.generation=m.profile_generation AND r.seq>?4
               AND CASE WHEN json_valid(r.projection_json) THEN
                 json(r.projection_json)=json_object('operationId',m.operation_id,'status','confirmed')
                 ELSE 0 END)=1",
        params![operation,dispatch,epoch,send_seq],
        |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
    ).optional().map_err(|e|store_err("verify missing model meter identity",e))?;
    let Some((provider, model, expected_ref, native_session)) = bound else {
        return Ok(false);
    };
    if known_records.is_empty() {
        return Ok(false);
    }
    let mut stmt = store
        .conn
        .prepare(
            "SELECT u.record_key,u.source_kind,u.account_scope,u.session_id,u.request_id,
            (EXISTS(SELECT 1 FROM reservation_request_links l
                WHERE l.dispatch_id=u.dispatch_id AND l.reservation_turn_id=?5
                AND ((l.provider_request_id!='' AND l.provider_request_id=u.request_id)
                     OR (l.native_turn_id!='' AND l.native_turn_id=u.turn_id)
                     OR (l.local_turn_id!='' AND l.local_turn_id=u.turn_id)))
             OR EXISTS(SELECT 1 FROM reservation_turn_links l
                WHERE l.dispatch_id=u.dispatch_id AND l.reservation_turn_id=?5
                AND ((l.native_request_id!='' AND l.native_request_id=u.request_id)
                     OR (l.native_turn_id!='' AND l.native_turn_id=u.turn_id)))) AS linked
         FROM usage_records u WHERE u.dispatch_id=?1 AND u.provider_instance=?2
          AND u.model=?3 AND u.session_id=?4 AND u.category='primary'
          AND u.source_kind IN ('claude_jsonl','codex_jsonl')
          AND EXISTS(SELECT 1 FROM sessions s WHERE s.dispatch_id=u.dispatch_id
              AND s.provider=u.provider_instance AND s.native_session_ref=u.session_id
              AND s.profile_ref=u.account_scope)
         LIMIT 257",
        )
        .map_err(|e| store_err("read original response log keys", e))?;
    let mut rows = stmt
        .query(params![dispatch, provider, model, native_session, turn])
        .map_err(|e| store_err("query original response log keys", e))?;
    let mut matched = false;
    let mut count = 0;
    while let Some(row) = rows
        .next()
        .map_err(|e| store_err("read original response log", e))?
    {
        count += 1;
        if count > 256 {
            return Ok(false);
        }
        let key: String = row
            .get(0)
            .map_err(|e| store_err("decode original response key", e))?;
        let source: String = row
            .get(1)
            .map_err(|e| store_err("decode original response source", e))?;
        let account: String = row
            .get(2)
            .map_err(|e| store_err("decode original response account", e))?;
        let session: String = row
            .get(3)
            .map_err(|e| store_err("decode original response session", e))?;
        let request: Option<String> = row
            .get(4)
            .map_err(|e| store_err("decode original response request", e))?;
        let Some(response) = original_response_id(
            &provider,
            &source,
            &key,
            &account,
            &session,
            request.as_deref(),
        ) else {
            // An untyped or ambiguous canonical key cannot establish
            // complete response coverage for this signed turn.
            return Ok(false);
        };
        let reference = hex::encode(Sha256::digest(
            json!(["taomni.model.usage.v1", provider, response]).to_string(),
        ));
        if reference != expected_ref {
            continue;
        }
        // Duplicate or differently attributed matches never validate an
        // additional charge. The prior common cost fold must already have
        // accepted this exact canonical record and reservation turn.
        let linked: bool = row
            .get(5)
            .map_err(|e| store_err("decode original response turn link", e))?;
        if matched || !linked || known_records.get(&key).is_none_or(|known| known != turn) {
            return Ok(false);
        }
        matched = true;
    }
    Ok(matched)
}

// Mirror only the unambiguous, delimiter-free canonical scanner tuples.
// Claude's raw message ID is not a separate ledger field; never infer it
// from an alternate, fallback, inherited, or ambiguous record key.
fn original_response_id<'a>(
    provider: &str,
    source: &str,
    key: &'a str,
    account: &str,
    session: &str,
    request: Option<&str>,
) -> Option<&'a str> {
    if account.is_empty() || session.is_empty() || account.contains(':') || session.contains(':') {
        return None;
    }
    let pieces: Vec<_> = key.split(':').take(6).collect();
    let response = match (provider, source, pieces.as_slice()) {
        ("claude-code", "claude_jsonl", ["claude", a, s, message, r])
            if *a == account && *s == session && *r == request.unwrap_or("") =>
        {
            *message
        }
        ("codex", "codex_jsonl", ["codex", a, s, response])
            if *a == account && *s == session && Some(*response) == request =>
        {
            *response
        }
        _ => return None,
    };
    if response.is_empty()
        || response.len() > 256
        || response.bytes().any(|b| !b.is_ascii_graphic())
        || provider == "codex"
            && response
                .bytes()
                .any(|b| !b.is_ascii_alphanumeric() && !matches!(b, b'_' | b'-' | b'.'))
    {
        return None;
    }
    Some(response)
}
