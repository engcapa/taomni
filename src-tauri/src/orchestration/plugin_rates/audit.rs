//! Append a redacted order fence, never an approval, rate, token, subscriber
//! or reusable result. A persisted row alone cannot reconstruct a Ticket.
use super::{ACTION, Actor, Error, Input, Owner, Phase, Request, Ticket, Uuid, WIRE, lost, now_ms};
use crate::orchestration::{
    admission::authorize,
    domain_auth::{authorize_domain_action, resolve_caller_grant_and_root},
    policy::SensitivityLabel,
    scheduler::IdempotencyCheck,
    store::OrchestrationStore as Store,
};
use rusqlite::params;
use serde_json::json;
use sha2::{Digest, Sha256};

const POLICY: &str = "plugin.calculator.rates.0.1.2.read_data";
const REQUESTED: &str = "review-requested";
const APPROVED: &str = "approved-once";
const OBSERVED: &str = "verified-local-read";
const CANCEL: &str = "discard-requested";

pub(super) fn admit(
    owner: &Owner,
    actor: &Actor,
    request: &Request,
    input: &Input<'_>,
    epoch: u64,
) -> Result<u64, Error> {
    owner.commit_admitted(WIRE, epoch, |store| {
        owner.with_owner_subscription(input.subscriber, || Ok(()))?;
        record(store, actor, request, input, epoch, now_ms())
    })
}

pub(super) fn record(
    store: &Store,
    actor: &Actor,
    request: &Request,
    input: &Input<'_>,
    epoch: u64,
    now: i64,
) -> Result<u64, Error> {
    authorize(store, actor, request)?;
    let (grant, _) = resolve_caller_grant_and_root(store, actor, ACTION, None, epoch, false, now)?;
    authorize_domain_action(
        store,
        &grant,
        ACTION,
        &[SensitivityLabel::Internal],
        "local:desktop",
        None,
        epoch,
        now,
    )?;
    let principal = format!("{}:{}", actor.channel, actor.subject);
    if !matches!(
        store.idempotency_check(&principal, WIRE, &request.request_id, &request.params, now)?,
        IdempotencyCheck::Proceed
    ) {
        return Err(lost());
    }
    let decision = match input.phase {
        Phase::Review => REQUESTED,
        Phase::Confirm(_) => APPROVED,
        Phase::Cancel => CANCEL,
    };
    let seq = append(store, input.operation, input.subscriber, decision, now)?;
    store.idempotency_commit(
        &principal,
        WIRE,
        &request.request_id,
        POLICY,
        &json!({"domainReceiptRedacted":true}),
    )?;
    Ok(seq)
}

pub(super) fn observed(owner: &Owner, ticket: &Ticket) -> Result<u64, Error> {
    owner.commit_admitted(WIRE, ticket.epoch, |store| {
        owner.with_owner_subscription(&ticket.subscriber, || Ok(()))?;
        if ticket.stop.is_cancelled() {
            return Err(lost());
        }
        append(
            store,
            ticket.operation,
            &ticket.subscriber,
            OBSERVED,
            now_ms(),
        )
    })
}

fn append(
    store: &Store,
    operation: Uuid,
    subscriber: &str,
    decision: &str,
    now: i64,
) -> Result<u64, Error> {
    let id = format!(
        "plugin-rates-{}",
        hex::encode(Sha256::digest(
            format!("{subscriber}:{operation}").as_bytes()
        ))
    );
    let mut stmt = store
        .conn
        .prepare(
            "SELECT decision,policy FROM audit_log
            WHERE operation_id=?1 AND actor='desktop-human' ORDER BY id LIMIT 4",
        )
        .map_err(|_| lost())?;
    // A version change must not make an earlier cancellation disappear.
    // An old review cannot approve, resume or start the same operation.
    let rows = stmt
        .query_map(params![id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|_| lost())?;
    let mut history = Vec::new();
    for row in rows {
        let (step, policy) = row.map_err(|_| lost())?;
        if policy != POLICY {
            return Err(lost());
        }
        history.push(step);
    }
    let allowed = match decision {
        REQUESTED => history.is_empty(),
        APPROVED => history == [REQUESTED],
        OBSERVED => history == [REQUESTED, APPROVED],
        // Cancellation is also a tombstone for a racing, not-yet-started
        // review. It never certifies that a wire operation did not run.
        CANCEL => {
            history.is_empty()
                || history == [REQUESTED]
                || history == [REQUESTED, APPROVED]
                || history == [REQUESTED, APPROVED, OBSERVED]
        }
        _ => false,
    };
    if !allowed {
        return Err(lost());
    }
    store
        .conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
        VALUES (?1,'desktop-human',?2,?3,'redacted',?4)",
            params![id, POLICY, decision, now],
        )
        .map_err(|_| lost())?;
    store.watermark_seq().map_err(|_| lost())
}
