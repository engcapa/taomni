//! Address binding for direct mail. Called under the command writer, including on replay.
use super::super::contract::SendMailParams;
use super::super::mailbox::MailDeliveryView;
use super::{OrchestrationError, OrchestrationStore, cross_run_denied, denied, store_err};
use rusqlite::OptionalExtension;
use unicode_normalization::UnicodeNormalization;

fn reserved_kind(kind: &str) -> Option<&'static str> {
    let normalized: String = kind.nfkc().collect();
    let name = normalized.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    ["plan.review", "handoff.summary"]
        .into_iter()
        .find(|&candidate| name.eq_ignore_ascii_case(candidate))
}

pub(crate) fn is_handoff(kind: &str) -> bool {
    reserved_kind(kind) == Some("handoff.summary")
}

pub(crate) fn verify_agent_kind(kind: &str) -> Result<(), OrchestrationError> {
    // Only the reviewed send paths in plans and handoff_rt own these durable types.
    if reserved_kind(kind).is_some() {
        return Err(denied());
    }
    Ok(())
}

fn verify_address(
    store: &OrchestrationStore,
    run: &str,
    address: &str,
) -> Result<(), OrchestrationError> {
    // Mailboxes are allocated lazily. Task/dispatch identities are reserved even
    // before their first message. Direct aliases still work within their own Run.
    let foreign: bool = store.conn.query_row(
        "SELECT EXISTS (
            SELECT 1 FROM mailboxes WHERE id=?1 AND (run_id<>?2 OR owner_id<>?1 OR address_kind<>'direct')
            UNION ALL SELECT 1 FROM tasks WHERE id=?1 AND run_id<>?2
            UNION ALL SELECT 1 FROM dispatches d JOIN tasks t ON d.task_id=t.id
                        WHERE d.id=?1 AND t.run_id<>?2
        )",
        [address, run], |r| r.get(0),
    ).map_err(|e| store_err("verify mailbox address", e))?;
    if foreign {
        return Err(cross_run_denied());
    }
    Ok(())
}

fn verify_mail_recipients_in_run(
    store: &OrchestrationStore,
    run: &str,
    mailbox_id: &str,
    recipients: &[String],
) -> Result<(), OrchestrationError> {
    if recipients.is_empty() {
        return verify_address(store, run, mailbox_id);
    }
    for target in recipients {
        verify_address(store, run, target)?;
    }
    Ok(())
}

pub(crate) fn verify_message(
    store: &OrchestrationStore,
    message: &SendMailParams,
) -> Result<(), OrchestrationError> {
    verify_mail_recipients_in_run(
        store,
        &message.run_id,
        &message.mailbox_id,
        &message.recipients,
    )?;
    if let Some(parent) = message.reply_to.as_deref() {
        let foreign: bool = store
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE id=?1 AND run_id<>?2)",
                [parent, &message.run_id],
                |r| r.get(0),
            )
            .map_err(|e| store_err("verify mail reply", e))?;
        if foreign {
            return Err(cross_run_denied());
        }
    }
    Ok(())
}

pub(crate) fn verify_inbox(
    store: &OrchestrationStore,
    run: &str,
    mailbox: &str,
) -> Result<(), OrchestrationError> {
    verify_address(store, run, mailbox)?;
    // A legacy mailbox can have a valid owner and a misrouted delivery.
    let foreign: bool = store
        .conn
        .query_row(
            "SELECT EXISTS(
            SELECT 1 FROM deliveries d JOIN messages m ON d.message_id=m.id
             WHERE d.mailbox_id=?1 AND d.acked_at IS NULL AND m.run_id<>?2
        )",
            [mailbox, run],
            |r| r.get(0),
        )
        .map_err(|e| store_err("verify inbox", e))?;
    if foreign {
        return Err(cross_run_denied());
    }
    Ok(())
}

/// A cached read can refer to rows already acknowledged since the original
/// lease. Validate the exact delivery and message, including redacted receipts.
pub(crate) fn verify_cached_inbox(
    store: &OrchestrationStore,
    run: &str,
    mailbox: &str,
    receipt: &serde_json::Value,
) -> Result<(), OrchestrationError> {
    if receipt.as_object().is_none_or(|obj| obj.len() != 1) {
        return Err(denied());
    }
    let mut check = store
        .conn
        .prepare(
            "SELECT d.mailbox_seq,m.message_type,m.sender_principal,m.payload_ref,
                d.consumer_generation,d.attempt
         FROM deliveries d JOIN messages m ON m.id=d.message_id
         JOIN mailboxes b ON b.id=d.mailbox_id AND b.run_id=m.run_id
         WHERE d.id=?1 AND m.id=?2 AND b.id=?3 AND m.run_id=?4
           AND d.consumer_generation=b.consumer_generation AND d.consumer_generation>0
           AND d.attempt>0 AND d.mailbox_seq>0 AND d.mailbox_seq<=b.next_seq",
        )
        .map_err(|e| store_err("prepare inbox replay", e))?;
    let mut prior = 0;
    for item in receipt["deliveries"].as_array().ok_or_else(denied)? {
        let delivery = item["deliveryId"].as_str().ok_or_else(denied)?;
        let message = item["messageId"].as_str().ok_or_else(denied)?;
        let view = check
            .query_row([delivery, message, mailbox, run], |row| {
                Ok(MailDeliveryView {
                    delivery_id: delivery.to_owned(),
                    message_id: message.to_owned(),
                    mailbox_seq: row.get(0)?,
                    message_type: row.get(1)?,
                    sender_principal: row.get(2)?,
                    payload: row.get(3)?,
                    consumer_generation: row.get::<_, i64>(4)? as u64,
                    redelivered: row.get::<_, i64>(5)? > 1,
                })
            })
            .optional()
            .map_err(|e| store_err("verify inbox replay", e))?
            .ok_or_else(cross_run_denied)?;
        if view.mailbox_seq <= prior {
            return Err(denied());
        }
        prior = view.mailbox_seq;
        let mut expected = serde_json::json!(view);
        // Retention clears the durable body and marks the corresponding
        // cached item as expired. Neither side can supply the old body.
        if view.payload.is_empty() && item.get("expired").is_some() {
            expected["expired"] = serde_json::json!(true);
        }
        if item != &expected {
            return Err(denied());
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "mail_authority_replay_tests.rs"]
mod replay_tests;
