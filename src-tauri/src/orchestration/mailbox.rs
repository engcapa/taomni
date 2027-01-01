//! Questions (O3, T2) and Mailboxes with consumer generation & delivery leases (O4).

use super::contract::{
    AckMailParams, AnswerQuestionParams, AskQuestionParams, ErrorCode, OrchestrationError,
    SendMailParams,
};
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MailDeliveryView {
    pub delivery_id: String,
    pub message_id: String,
    pub mailbox_seq: i64,
    pub message_type: String,
    pub sender_principal: String,
    pub payload: String,
    pub consumer_generation: u64,
    pub redelivered: bool,
}

impl OrchestrationStore {
    /// Worker asks a question while active. Does NOT release the execution slot (§4.2 / O3).
    pub fn ask_question(
        &mut self,
        params: &AskQuestionParams,
        now: i64,
    ) -> Result<(String, u64), OrchestrationError> {
        if params.body.trim().is_empty() || params.deadline_ms.is_some_and(|ms| ms <= now) {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidQuestion",
            ));
        }
        let disp: Option<(String, String, String)> = self
            .conn
            .query_row(
                "SELECT d.state, d.task_id, t.run_id
                 FROM dispatches d JOIN tasks t ON t.id = d.task_id WHERE d.id = ?1",
                params![params.dispatch_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| store_err("ask lookup dispatch failed", e))?;
        let Some((disp_state, task_id, run_id)) = disp else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.dispatchNotFound",
            ));
        };
        if disp_state != "active" {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.dispatchNotActive",
            ));
        }

        // If same questionId already exists and is open, return it idempotently.
        if let Some(qid) = params.question_id.as_deref() {
            let existing: Option<String> = self
                .conn
                .query_row(
                    "SELECT id FROM questions WHERE id = ?1 AND dispatch_id = ?2",
                    params![qid, params.dispatch_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| store_err("lookup existing question failed", e))?;
            if let Some(existing_id) = existing {
                let seq = self.watermark_seq().map_err(|e| store_msg_err(&e))?;
                return Ok((existing_id, seq));
            }
        }

        let has_open: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM questions WHERE dispatch_id = ?1 AND status = 'open'",
                params![params.dispatch_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("check open question failed", e))?;
        if has_open.is_some() {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.concurrentQuestionOpen",
            ));
        }

        let qid = params
            .question_id
            .clone()
            .unwrap_or_else(|| format!("q-{}", Uuid::new_v4().simple()));
        let responders = serde_json::to_string(&params.allowed_responders)
            .unwrap_or_else(|_| "[\"human\",\"coordinator\"]".into());
        self.conn
            .execute(
                "INSERT INTO questions
                 (id, dispatch_id, body, allowed_responders_json, deadline_at, status, revision, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'open', 1, ?6, ?6)",
                params![
                    qid,
                    params.dispatch_id,
                    params.body,
                    responders,
                    params.deadline_ms,
                    now
                ],
            )
            .map_err(|e| store_err("insert question failed", e))?;
        self.conn
            .execute(
                "UPDATE tasks SET state = 'waiting_input', revision = revision + 1, updated_at = ?2 WHERE id = ?1",
                params![task_id, now],
            )
            .map_err(|e| store_err("mark task waiting_input failed", e))?;
        let seq = self
            .append_event(
                Some(&run_id),
                &qid,
                1,
                "question.asked",
                &json!({
                    "questionId": qid,
                    "dispatchId": params.dispatch_id,
                    "taskId": task_id,
                    "body": params.body
                }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((qid, seq))
    }

    /// Answer an open question. If dispatch still holds slot (early answer), wake waits for real idle.
    /// If dispatch is already idle (slot_held = 0), immediately enqueues resume_queue.
    pub fn answer_question(
        &mut self,
        responder: &str,
        params: &AnswerQuestionParams,
        now: i64,
    ) -> Result<(Value, u64), OrchestrationError> {
        if params.body.trim().is_empty() {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidAnswer",
            ));
        }
        let expected_rev: i64 = params.revision.parse().map_err(|_| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidRevision")
        })?;
        let row: Option<(String, i64, String, String, String, i64, i64)> = self
            .conn
            .query_row(
                "SELECT q.status, q.revision, q.allowed_responders_json, d.state, t.run_id, d.slot_held, d.epoch
                 FROM questions q
                 JOIN dispatches d ON d.id = q.dispatch_id
                 JOIN tasks t ON t.id = d.task_id
                 WHERE q.id = ?1 AND q.dispatch_id = ?2 AND t.active_dispatch_id=d.id
                 AND (q.deadline_at IS NULL OR q.deadline_at > ?3)",
                params![params.question_id, params.dispatch_id, now],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| store_err("answer lookup question failed", e))?;
        let Some((status, rev, allowed_json, disp_state, run_id, slot_held, epoch)) = row else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.questionNotFound",
            ));
        };
        if status != "open" || disp_state != "active" {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.questionNotOpen",
            ));
        }
        if rev != expected_rev {
            return Err(OrchestrationError::new(
                ErrorCode::StaleRevision,
                false,
                "orch.error.staleRevision",
            ));
        }
        let allowed: Vec<String> = serde_json::from_str(&allowed_json).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.invalidResponders",
            )
        })?;
        if !allowed.is_empty() && !allowed.iter().any(|r| r == responder) {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.responderNotAllowed",
            ));
        }

        let answer_msg_id = format!("msg-{}", Uuid::new_v4().simple());
        self.conn
            .execute(
                "UPDATE questions SET status = 'answered', answer_message_id = ?2, answer_body = ?3,
                 revision = revision + 1, updated_at = ?4 WHERE id = ?1",
                params![params.question_id, answer_msg_id, params.body, now],
            )
            .map_err(|e| store_err("update question answered failed", e))?;

        let wake_id = format!("wake-{}", Uuid::new_v4().simple());
        let wake_status = if slot_held == 0 {
            "queued"
        } else {
            "pending_idle"
        };
        self.conn
            .execute(
                "INSERT OR IGNORE INTO question_wakes(id, dispatch_id, question_id, wake_generation, status, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![wake_id, params.dispatch_id, params.question_id, epoch, wake_status, now],
            )
            .map_err(|e| store_err("insert question wake failed", e))?;

        if slot_held == 0 {
            let task_id: String = self
                .conn
                .query_row(
                    "SELECT task_id FROM dispatches WHERE id = ?1",
                    params![params.dispatch_id],
                    |r| r.get(0),
                )
                .map_err(|e| store_err("lookup task for resume enqueue", e))?;
            self.conn
                .execute(
                    "INSERT OR IGNORE INTO resume_queue(run_id, task_id, dispatch_id, wake_generation, enqueued_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![run_id, task_id, params.dispatch_id, epoch, now],
                )
                .map_err(|e| store_err("enqueue resume on late answer", e))?;
        }

        let result = json!({
            "questionId": params.question_id,
            "state": "answered",
            "wake": wake_status
        });
        let seq = self
            .append_event(
                Some(&run_id),
                &params.question_id,
                rev + 1,
                "question.answered",
                &result,
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((result, seq))
    }

    /// Provider reached real foreground idle (§4.2): release slot; if an answer wake is pending, enqueue resume.
    pub fn on_provider_idle(
        &mut self,
        dispatch_id: &str,
        now: i64,
    ) -> Result<(bool, u64), OrchestrationError> {
        let row: Option<(String, String, String, i64)> = self
            .conn
            .query_row(
                "SELECT d.task_id, t.run_id, d.state, d.epoch
                 FROM dispatches d JOIN tasks t ON t.id = d.task_id WHERE d.id = ?1
                 AND NOT EXISTS(SELECT 1 FROM sessions s WHERE s.dispatch_id=d.id
                   AND s.context_generation=d.epoch AND s.foreground_state IN ('waiting_background','reconnecting'))",
                params![dispatch_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(|e| store_err("idle lookup failed", e))?;
        let Some((task_id, run_id, state, epoch)) = row else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.dispatchNotFound",
            ));
        };
        if state != "active" {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.dispatchNotActive",
            ));
        }
        // Release foreground slot.
        self.conn
            .execute(
                "UPDATE dispatches SET slot_held = 0 WHERE id = ?1",
                params![dispatch_id],
            )
            .map_err(|e| store_err("release slot on idle failed", e))?;

        // Check if there is a pending_idle wake (early answer already recorded).
        let pending_wake: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM question_wakes WHERE dispatch_id = ?1 AND status = 'pending_idle'",
                params![dispatch_id],
                |r| r.get(0),
            )
            .map_err(|e| store_err("check pending wakes failed", e))?;
        let mut enqueued = false;
        if pending_wake > 0 {
            self.conn
                .execute(
                    "UPDATE question_wakes SET status = 'queued' WHERE dispatch_id = ?1 AND status = 'pending_idle'",
                    params![dispatch_id],
                )
                .map_err(|e| store_err("mark wakes queued failed", e))?;
            self.conn
                .execute(
                    "INSERT OR IGNORE INTO resume_queue(run_id, task_id, dispatch_id, wake_generation, enqueued_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![run_id, task_id, dispatch_id, epoch, now],
                )
                .map_err(|e| store_err("enqueue resume on idle failed", e))?;
            enqueued = true;
        }
        let seq = self
            .append_event(
                Some(&run_id),
                dispatch_id,
                epoch,
                "dispatch.idle",
                &json!({ "dispatchId": dispatch_id, "slotHeld": false, "resumeEnqueued": enqueued }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((enqueued, seq))
    }

    pub fn ensure_mailbox(
        &mut self,
        run_id: &str,
        mailbox_id: &str,
        address_kind: &str,
        owner_id: &str,
    ) -> Result<(), OrchestrationError> {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO mailboxes(id, run_id, address_kind, owner_id, consumer_generation, next_seq)
                 VALUES (?1, ?2, ?3, ?4, 1, 0)",
                params![mailbox_id, run_id, address_kind, owner_id],
            )
            .map_err(|e| store_err("ensure mailbox failed", e))?;
        Ok(())
    }

    /// Send a message to a frozen set of recipient mailboxes (O4).
    pub fn send_mail(
        &mut self,
        sender_principal: &str,
        params: &SendMailParams,
        now: i64,
    ) -> Result<(String, Vec<String>, u64), OrchestrationError> {
        super::authority::mail::verify_message(self, params)?;
        let msg_id = format!("msg-{}", Uuid::new_v4().simple());
        self.conn
            .execute(
                "INSERT INTO messages(id, run_id, sender_principal, message_type, reply_to, payload_ref, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    msg_id,
                    params.run_id,
                    sender_principal,
                    params.message_type,
                    params.reply_to,
                    params.body,
                    now
                ],
            )
            .map_err(|e| store_err("insert message failed", e))?;

        let recipients = if params.recipients.is_empty() {
            vec![params.mailbox_id.clone()]
        } else {
            params.recipients.clone()
        };
        let mut delivery_ids = Vec::new();
        for mb_id in recipients {
            self.ensure_mailbox(&params.run_id, &mb_id, "direct", &mb_id)?;
            let (next_seq, consumer_gen): (i64, i64) = self
                .conn
                .query_row(
                    "SELECT next_seq + 1, consumer_generation FROM mailboxes WHERE id = ?1",
                    params![mb_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(|e| store_err("read mailbox seq failed", e))?;
            self.conn
                .execute(
                    "UPDATE mailboxes SET next_seq = ?2 WHERE id = ?1",
                    params![mb_id, next_seq],
                )
                .map_err(|e| store_err("bump mailbox seq failed", e))?;
            let delivery_id = format!("del-{}", Uuid::new_v4().simple());
            self.conn
                .execute(
                    "INSERT INTO deliveries(id, mailbox_id, message_id, mailbox_seq, consumer_generation, attempt, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)",
                    params![delivery_id, mb_id, msg_id, next_seq, consumer_gen, now],
                )
                .map_err(|e| store_err("insert delivery failed", e))?;
            delivery_ids.push(delivery_id);
        }
        let seq = self
            .append_event(
                Some(&params.run_id),
                &msg_id,
                1,
                "mail.sent",
                &json!({ "messageId": msg_id, "deliveryIds": delivery_ids }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok((msg_id, delivery_ids, seq))
    }

    pub(super) fn check_mail_for(
        &mut self,
        principal: &super::contract::AuthenticatedPrincipal,
        mailbox_id: &str,
        lease_ms: i64,
        now: i64,
    ) -> Result<Vec<MailDeliveryView>, OrchestrationError> {
        self.lease_mail(mailbox_id, lease_ms, now, |store, view| {
            super::handoff_release::can_lease(store, principal, mailbox_id, view, now)
        })
    }

    #[cfg(test)]
    pub fn check_mail(
        &mut self,
        mailbox_id: &str,
        lease_ms: i64,
        now: i64,
    ) -> Result<Vec<MailDeliveryView>, OrchestrationError> {
        self.lease_mail(mailbox_id, lease_ms, now, |_, _| Ok(true))
    }

    /// Lease authorized deliveries in FIFO order. A withheld item stays pending,
    /// without starting a lease or consuming an attempt on the new generation.
    fn lease_mail(
        &mut self,
        mailbox_id: &str,
        lease_ms: i64,
        now: i64,
        can_lease: impl Fn(&Self, &MailDeliveryView) -> Result<bool, OrchestrationError>,
    ) -> Result<Vec<MailDeliveryView>, OrchestrationError> {
        let consumer_gen: i64 = self
            .conn
            .query_row(
                "SELECT consumer_generation FROM mailboxes WHERE id = ?1",
                params![mailbox_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("check_mail mailbox lookup failed", e))?
            .unwrap_or(1);
        let mut stmt = self
            .conn
            .prepare(
                "SELECT d.id, d.message_id, d.mailbox_seq, m.message_type, m.sender_principal, m.payload_ref, d.attempt
                 FROM deliveries d JOIN messages m ON m.id = d.message_id
                 WHERE d.mailbox_id = ?1 AND d.acked_at IS NULL
                   AND (d.lease_until IS NULL OR d.lease_until <= ?2)
                 ORDER BY d.mailbox_seq ASC",
            )
            .map_err(|e| store_err("prepare check_mail failed", e))?;
        let rows: Vec<(String, String, i64, String, String, String, i64)> = stmt
            .query_map(params![mailbox_id, now], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })
            .map_err(|e| store_err("query check_mail failed", e))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);

        let mut out = Vec::with_capacity(rows.len());
        let lease_until = now + lease_ms.max(1_000);
        for (delivery_id, message_id, mailbox_seq, message_type, sender, payload, prev_attempt) in
            rows
        {
            let view = MailDeliveryView {
                delivery_id,
                message_id,
                mailbox_seq,
                message_type,
                sender_principal: sender,
                payload,
                consumer_generation: consumer_gen as u64,
                redelivered: prev_attempt > 0,
            };
            if !can_lease(self, &view)? {
                continue;
            }
            let leased = self.conn
                .execute(
                    "UPDATE deliveries SET attempt = attempt + 1, consumer_generation = ?2, lease_until = ?3
                     WHERE id = ?1 AND mailbox_id = ?4 AND message_id = ?5 AND attempt = ?6
                       AND acked_at IS NULL AND (lease_until IS NULL OR lease_until <= ?7)
                       AND EXISTS (SELECT 1 FROM mailboxes WHERE id = ?4 AND consumer_generation = ?2)",
                    params![view.delivery_id, consumer_gen, lease_until, mailbox_id, view.message_id, prev_attempt, now],
                )
                .map_err(|e| store_err("lease delivery failed", e))?;
            if leased != 1 {
                // Roll back the proof binding and every earlier lease in this transaction.
                return Err(OrchestrationError::new(
                    ErrorCode::StaleRevision,
                    false,
                    "orch.error.staleConsumerGeneration",
                ));
            }
            out.push(view);
        }
        Ok(out)
    }

    /// Bump consumer generation when a new worker/coordinator takes over a mailbox.
    pub fn bump_mailbox_generation(&mut self, mailbox_id: &str) -> Result<u64, OrchestrationError> {
        self.conn
            .execute(
                "UPDATE mailboxes SET consumer_generation = consumer_generation + 1 WHERE id = ?1",
                params![mailbox_id],
            )
            .map_err(|e| store_err("bump mailbox generation failed", e))?;
        let generation: i64 = self
            .conn
            .query_row(
                "SELECT consumer_generation FROM mailboxes WHERE id = ?1",
                params![mailbox_id],
                |r| r.get(0),
            )
            .map_err(|e| store_err("read bumped generation failed", e))?;
        Ok(generation as u64)
    }

    /// R5-05: Production lifecycle hook invoked on consumer disconnect/abandon, hibernation,
    /// reconnect/resume, and retry takeover. Atomically invokes `bump_mailbox_generation` and
    /// clears unacked delivery leases so the succeeding consumer receives redeliveries immediately
    /// under the new generation while the old consumer is fenced off.
    pub fn rotate_mailbox_consumer(
        &mut self,
        mailbox_id: &str,
    ) -> Result<Option<u64>, OrchestrationError> {
        let exists: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM mailboxes WHERE id = ?1)",
                params![mailbox_id],
                |r| r.get(0),
            )
            .map_err(|e| store_err("check mailbox existence failed", e))?;
        if !exists {
            return Ok(None);
        }
        let next_gen = self.bump_mailbox_generation(mailbox_id)?;
        self.conn
            .execute(
                "UPDATE deliveries SET lease_until = NULL WHERE mailbox_id = ?1 AND acked_at IS NULL",
                params![mailbox_id],
            )
            .map_err(|e| store_err("release unacked leases on consumer rotation failed", e))?;
        Ok(Some(next_gen))
    }

    /// Commit the handoff with authenticated mail consumption. Explicit
    /// confirmation from the same consumer remains idempotent.
    pub(super) fn complete_consumed_handoff(
        &mut self,
        principal: &super::contract::AuthenticatedPrincipal,
        p: &AckMailParams,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let pending: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM handoffs WHERE delivery_id=?1 AND delivery_state='pending'",
                [&p.delivery_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("find pending handoff", e))?;
        if let Some(id) = pending {
            self.acknowledge_handoff_delivery(
                principal,
                &id,
                &p.mailbox_id,
                &p.delivery_id,
                p.consumer_generation,
                now,
            )?;
        }
        Ok(())
    }

    /// Ack a delivery only if mailbox + delivery + consumer_generation match and the delivery was
    /// leased under that generation. Duplicate ack is idempotent.
    pub fn ack_mail(
        &mut self,
        params: &AckMailParams,
        now: i64,
    ) -> Result<bool, OrchestrationError> {
        let mb_gen: Option<i64> = self
            .conn
            .query_row(
                "SELECT consumer_generation FROM mailboxes WHERE id = ?1",
                params![params.mailbox_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("ack mailbox lookup failed", e))?;
        let Some(current_gen) = mb_gen else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.mailboxNotFound",
            ));
        };
        if current_gen as u64 != params.consumer_generation {
            return Err(OrchestrationError::new(
                ErrorCode::StaleRevision,
                false,
                "orch.error.staleConsumerGeneration",
            ));
        }
        let existing_delivery: Option<(Option<i64>, i64, i64)> = self
            .conn
            .query_row(
                "SELECT acked_at, attempt, consumer_generation FROM deliveries WHERE id = ?1 AND mailbox_id = ?2",
                params![params.delivery_id, params.mailbox_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| store_err("ack delivery lookup failed", e))?;
        let Some((acked_at, attempt, del_gen)) = existing_delivery else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.deliveryNotFound",
            ));
        };
        if acked_at.is_some() {
            return Ok(false);
        }
        if attempt <= 0 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.deliveryNotLeased",
            ));
        }
        if del_gen as u64 != params.consumer_generation {
            return Err(OrchestrationError::new(
                ErrorCode::StaleRevision,
                false,
                "orch.error.staleConsumerGeneration",
            ));
        }
        self.conn
            .execute(
                "UPDATE deliveries SET acked_at = ?2 WHERE id = ?1 AND mailbox_id = ?3 AND acked_at IS NULL",
                params![params.delivery_id, now, params.mailbox_id],
            )
            .map_err(|e| store_err("ack delivery update failed", e))?;
        Ok(true)
    }
}
