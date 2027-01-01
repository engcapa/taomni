//! A mailbox lease can rotate after the owner's one-time decision. Authorize
//! the actual delivery again before releasing its frozen facts or recording
//! consumption. Never regenerate a delivery from the source's current state.
use super::{
    contract::{
        AckMailParams, AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest,
    },
    handoff::HandoffItem,
    handoff_rt::compute_handoff_hash,
    mailbox::MailDeliveryView,
    policy::SensitivityLabel,
    scheduler::store_err,
    store::OrchestrationStore,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[path = "handoff_release_target.rs"]
mod target;
#[cfg(test)]
#[path = "handoff_release_tests.rs"]
mod tests;
pub(super) use target::target_authority;

type Result<T> = std::result::Result<T, OrchestrationError>;

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Unauthorized,
        false,
        "orch.error.handoffRecipientMismatch",
    )
}

pub(super) fn envelope(id: &str, source: &str, payload: &Value) -> Value {
    json!({
        "handoffId": id,
        "sourceTaskId": source,
        "deliveryMode": "native",
        "deliveryState": "pending",
        "purpose":payload["review"]["selection"]["purpose"],
        "untrustedData":true,
        "items":payload["selectedItems"]
    })
}

struct Delivery {
    id: String,
    view: MailDeliveryView,
    consumer: i64,
    attempt: i64,
    lease_until: Option<i64>,
    acked_at: Option<i64>,
    pending: bool,
    dispatch: Option<String>,
    actor: Option<String>,
    confirmed_generation: Option<i64>,
    proof: Value,
    seq: i64,
    stored: String,
    preview_hash: String,
    lease: Option<Lease>,
}

// This is a receipt for a particular lease. Keep it outside both the
// approved review and the envelope. A token renewal leaves it unchanged.
#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Lease {
    dispatch: String,
    grant: String,
    principal: String,
    digest: String,
}

impl Lease {
    fn new(row: &Delivery, actor: &AuthenticatedPrincipal, grant: String, attempt: i64) -> Self {
        let mut lease = Self {
            dispatch: target::digest(json!(actor.dispatch_id)),
            principal: target::digest(json!([
                actor.subject,
                actor.run_id,
                actor.epoch,
                actor.audience
            ])),
            grant,
            digest: String::new(),
        };
        lease.digest = lease.reference(row, row.consumer as u64, attempt);
        lease
    }

    fn reference(&self, row: &Delivery, consumer: u64, attempt: i64) -> String {
        target::digest(json!([
            "taomni.handoff.lease.v1",
            row.id,
            row.preview_hash,
            row.view.delivery_id,
            row.view.message_id,
            row.view.mailbox_seq,
            consumer,
            attempt,
            self.dispatch,
            self.grant,
            self.principal
        ]))
    }
}

impl Delivery {
    fn load(store: &OrchestrationStore, mailbox: &str, delivery: &str) -> Result<Option<Self>> {
        let (message_type, links): (String, i64) = store
            .conn
            .query_row(
                "SELECT m.message_type,(SELECT count(*) FROM handoffs h WHERE h.delivery_id=d.id)
             FROM deliveries d JOIN messages m ON m.id=d.message_id
             WHERE d.id=?1 AND d.mailbox_id=?2",
                params![delivery, mailbox],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|e| store_err("check handoff membership", e))?;
        if links == 0 && !super::authority::mail::is_handoff(&message_type) {
            return Ok(None);
        }
        if links != 1 || message_type != "handoff.summary" {
            return Err(denied());
        }
        let (mut row,raw,run,source,revision,created):(Self,String,String,String,i64,i64)=store.conn.query_row(
            "SELECT h.id,h.allowed_item_ids_json,h.run_id,h.source_task_id,h.source_revision,h.created_at,
                m.id,m.sender_principal,m.payload_ref,d.mailbox_seq,d.attempt,d.consumer_generation,
                d.lease_until,d.acked_at,b.consumer_generation,h.delivery_state,h.recipient_dispatch_id,
                h.acked_by_principal,h.acked_consumer_generation,e.seq
             FROM handoffs h JOIN deliveries d ON d.id=h.delivery_id AND d.mailbox_id=h.target_thread
             JOIN messages m ON m.id=d.message_id AND m.run_id=h.run_id
             JOIN mailboxes b ON b.id=d.mailbox_id AND b.run_id=h.run_id
             JOIN tasks t ON t.id=h.source_task_id AND t.run_id=h.run_id
             JOIN events e ON e.entity_id=h.id AND e.run_id=h.run_id AND e.generation=?3
                  AND e.event_type='handoff.pending' AND e.revision=2 AND e.created_at=m.created_at
             WHERE h.delivery_id=?1 AND h.target_thread=?2 AND h.source_task_id!=?2
               AND h.delivery_state IN ('pending','injected') AND h.omitted_ranges_json='[]' AND h.budget_bytes=256
               AND h.created_at<=m.created_at AND d.created_at=m.created_at AND m.reply_to IS NULL
               AND NOT EXISTS(SELECT 1 FROM deliveries other WHERE other.message_id=m.id AND other.id!=d.id)
               AND json_extract(e.projection_json,'$.handoffId')=h.id
               AND json_extract(e.projection_json,'$.targetThread')=h.target_thread
               AND json_extract(e.projection_json,'$.messageId')=m.id
               AND json_extract(e.projection_json,'$.deliveryId')=d.id
               AND json_extract(e.projection_json,'$.deliveryState')='pending'",
            params![delivery,mailbox,store.generation()],
            |r|{
                let attempt:i64=r.get(10)?;
                let view=MailDeliveryView{
                    delivery_id:delivery.to_owned(),message_id:r.get(6)?,mailbox_seq:r.get(9)?,
                    message_type,sender_principal:r.get(7)?,payload:r.get(8)?,
                    consumer_generation:u64::try_from(r.get::<_,i64>(11)?).unwrap_or_default(),
                    redelivered:attempt>1,
                };
                Ok((Self{
                    id:r.get(0)?,view,attempt,lease_until:r.get(12)?,acked_at:r.get(13)?,
                    consumer:r.get(14)?,pending:r.get::<_,String>(15)?=="pending",
                    dispatch:r.get(16)?,actor:r.get(17)?,confirmed_generation:r.get(18)?,
                    proof:Value::Null,seq:r.get(19)?,stored:String::new(),preview_hash:String::new(),lease:None,
                },r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))
            },
        ).map_err(|_|denied())?;
        let payload: Value = serde_json::from_str(&raw).map_err(|_| denied())?;
        let proof = &payload["review"];
        let selected = &proof["selection"];
        let items: Vec<HandoffItem> =
            serde_json::from_value(payload["selectedItems"].clone()).map_err(|_| denied())?;
        if revision <= 0
            || row.attempt < 0
            || row.consumer < 1
            || row.view.consumer_generation == 0
            || row.view.consumer_generation > row.consumer as u64
            || selected["runId"] != run
            || selected["sourceTaskId"] != source
            || selected["sourceRevision"] != revision.to_string()
            || proof["createdAtMs"] != created
            || proof["owner"].as_str().is_none_or(str::is_empty)
            || proof
                .get("sender")
                .is_some_and(|v| v != &row.view.sender_principal)
            || !(1..=5).contains(&items.len())
            || selected["fields"] != json!(items.iter().map(|i| &i.item_id).collect::<Vec<_>>())
            || items.iter().any(|i| {
                i.label != SensitivityLabel::Internal
                    || !matches!(i.kind.as_str(), "task_fact" | "read_receipt")
            })
            || payload["selectedItems"] != json!(items)
            || payload["previewHash"]
                != compute_handoff_hash(
                    &row.id,
                    &source,
                    revision as u64,
                    mailbox,
                    &items,
                    Some(proof),
                )
            || row.view.payload != envelope(&row.id, &source, &payload).to_string()
        {
            return Err(denied());
        }
        row.stored = raw;
        row.preview_hash = payload["previewHash"]
            .as_str()
            .ok_or_else(denied)?
            .to_owned();
        row.proof = proof.clone();
        if let Some(value) = payload.get("leaseBinding") {
            let lease: Lease = serde_json::from_value(value.clone()).map_err(|_| denied())?;
            if row.attempt < 1
                || lease.digest != lease.reference(&row, row.view.consumer_generation, row.attempt)
            {
                return Err(denied());
            }
            row.lease = Some(lease);
        } else if row.attempt > 0 && proof.get("targetAuthority").is_some() {
            return Err(denied());
        }
        Ok(Some(row))
    }

    fn grant(
        &self,
        store: &OrchestrationStore,
        principal: &AuthenticatedPrincipal,
        mailbox: &str,
        now: i64,
    ) -> Result<String> {
        target::verify(
            store,
            principal,
            mailbox,
            self.consumer,
            &self.proof,
            self.seq,
            now,
        )
    }

    fn authorize(
        &self,
        store: &OrchestrationStore,
        principal: &AuthenticatedPrincipal,
        mailbox: &str,
        now: i64,
    ) -> Result<()> {
        let grant = self.grant(store, principal, mailbox, now)?;
        // Legacy injected rows have a durable recipient identity. Pending
        // leases without an authority receipt must be checked out again.
        if self.lease.is_none() && !self.pending && self.proof.get("targetAuthority").is_none() {
            return Ok(());
        }
        if self.lease.as_ref() != Some(&Lease::new(self, principal, grant, self.attempt)) {
            return Err(denied());
        }
        Ok(())
    }

    fn bind(
        &self,
        store: &OrchestrationStore,
        principal: &AuthenticatedPrincipal,
        grant: String,
        now: i64,
    ) -> Result<bool> {
        let Some(next) = self.attempt.checked_add(1) else {
            return Ok(false);
        };
        let lease = Lease::new(self, principal, grant, next);
        if let Some(prior) = &self.lease {
            // A grant substitution is never a renewal. Only a verified
            // takeover or resume may rotate the consuming principal.
            if (prior.dispatch == lease.dispatch && prior.grant != lease.grant)
                || ((prior.dispatch != lease.dispatch || prior.principal != lease.principal)
                    && self.view.consumer_generation >= self.consumer as u64)
            {
                return Ok(false);
            }
        }
        let changed=store.conn.execute(
            "UPDATE handoffs SET allowed_item_ids_json=json_set(allowed_item_ids_json,'$.leaseBinding',json(?1))
             WHERE id=?2 AND delivery_id=?3 AND delivery_state='pending' AND allowed_item_ids_json=?4
               AND EXISTS(SELECT 1 FROM deliveries d JOIN mailboxes b ON b.id=d.mailbox_id
                 WHERE d.id=?3 AND d.message_id=?5 AND d.attempt=?6 AND d.consumer_generation=?7
                   AND d.acked_at IS NULL AND (d.lease_until IS NULL OR d.lease_until<=?8)
                   AND b.consumer_generation=?9)",
            params![json!(lease).to_string(),self.id,self.view.delivery_id,self.stored,self.view.message_id,
                self.attempt,self.view.consumer_generation as i64,now,self.consumer],
        ).map_err(|e|store_err("bind handoff lease",e))?;
        if changed != 1 {
            return Err(denied());
        }
        Ok(true)
    }

    fn consumed(&self, principal: &AuthenticatedPrincipal, generation: u64) -> bool {
        self.attempt > 0
            && self.acked_at.is_some()
            && self.view.consumer_generation == generation
            && generation == self.consumer as u64
            && (self.pending
                || (self.dispatch == principal.dispatch_id
                    && self.actor.as_deref() == Some(&principal.subject)
                    && self.confirmed_generation == Some(self.consumer)))
    }
}

/// Run before incrementing attempt, rotating consumer_generation or starting
/// a lease. An untrusted sender cannot block the rest of a mixed mailbox by
/// choosing the reserved type or replaying another delivery's message.
pub(super) fn can_lease(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    mailbox: &str,
    view: &MailDeliveryView,
    now: i64,
) -> Result<bool> {
    let row = match Delivery::load(store, mailbox, &view.delivery_id) {
        Ok(None) => return Ok(true),
        Ok(Some(row)) => row,
        Err(e) if e.code == ErrorCode::Unauthorized => return Ok(false),
        Err(e) => return Err(e),
    };
    let mut expected = row.view.clone();
    expected.consumer_generation = row.consumer as u64;
    expected.redelivered = row.attempt > 0;
    if !row.pending || row.acked_at.is_some() || expected != *view {
        return Ok(false);
    }
    let Ok(grant) = row.grant(store, principal, mailbox, now) else {
        return Ok(false);
    };
    row.bind(store, principal, grant, now)
}

/// Both ack commands share the same release decision. This is called inside
/// the writer transaction after ack_mail so a failed check rolls it back.
pub(super) fn validate_ack(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    p: &AckMailParams,
    now: i64,
) -> Result<()> {
    if let Some(row) = Delivery::load(store, &p.mailbox_id, &p.delivery_id)? {
        if !row.consumed(principal, p.consumer_generation) {
            return Err(denied());
        }
        row.authorize(store, principal, &p.mailbox_id, now)?;
    }
    Ok(())
}

pub(super) fn confirm_consumption(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    handoff: &str,
    mailbox: &str,
    delivery: &str,
    generation: u64,
    now: i64,
) -> Result<()> {
    let row = Delivery::load(store, mailbox, delivery)?.ok_or_else(denied)?;
    if row.id != handoff || !row.consumed(principal, generation) {
        return Err(denied());
    }
    row.authorize(store, principal, mailbox, now)
}

/// The generic cache key contains the task principal, not the dispatch or
/// epoch. A successor must obtain its own lease, even for a known request ID.
pub(super) fn validate_replay(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    receipt: &Value,
    now: i64,
) -> Result<()> {
    let argument = |name: &str| req.params[name].as_str().ok_or_else(denied);
    match req.command.as_str() {
        "mail.check" => {
            let mailbox = argument("mailboxId")?;
            for entry in receipt["deliveries"].as_array().ok_or_else(denied)? {
                let delivery = entry["deliveryId"].as_str().ok_or_else(denied)?;
                if let Some(row) = Delivery::load(store, mailbox, delivery)? {
                    if !row.pending
                        || row.acked_at.is_some()
                        || row.attempt < 1
                        || row.lease_until.is_none_or(|lease| lease <= now)
                        || row.view.consumer_generation != row.consumer as u64
                        || entry != &json!(row.view)
                    {
                        return Err(denied());
                    }
                    row.authorize(store, principal, mailbox, now)?;
                } else if entry["messageType"]
                    .as_str()
                    .is_some_and(super::authority::mail::is_handoff)
                {
                    return Err(denied());
                }
            }
        }
        "mail.ack" => {
            let p: AckMailParams =
                serde_json::from_value(req.params.clone()).map_err(|_| denied())?;
            validate_ack(store, principal, &p, now)?;
        }
        "handoff.ack" => confirm_consumption(
            store,
            principal,
            argument("handoffId")?,
            argument("recipientThread")?,
            argument("deliveryId")?,
            req.params["consumerGeneration"]
                .as_u64()
                .ok_or_else(denied)?,
            now,
        )?,
        _ => {}
    }
    Ok(())
}
