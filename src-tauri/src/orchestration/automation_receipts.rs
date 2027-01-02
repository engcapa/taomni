//! One authorized Webhook registration, current persisted state per delivery.
//! The primary key is the delivery ID. A legitimate redelivery can change
//! the state of that same row; it must not contribute another count.
use rusqlite::{Connection, params};
use serde_json::{Value, json};

pub(super) fn review(
    db: &Connection,
    owner: &str,
    generation: &str,
    request: &Value,
    now: i64,
) -> Option<Value> {
    let target = &request["webhookReceipts"];
    let id = target["triggerId"].as_str()?;
    let project = target["projectId"].as_str()?;
    let enabled = target["enabled"].as_bool()?;
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        || project.trim().is_empty()
        || generation.is_empty()
        || now <= 0
        || request
            != &json!({"webhookReceipts":{
                "triggerId":id, "projectId":project, "enabled":enabled, "generation":generation
            }})
    {
        return None;
    }
    // LEFT JOIN distinguishes a known, empty registration from an unknown
    // or changed target. Receipts pre-dating payload binding were migrated
    // with a default 'fired' state. They prove no particular outcome.
    let counts = db
        .query_row(
            "WITH receipts AS (
           SELECT t.id,d.trigger_id,
             CASE WHEN typeof(d.received_at_ms)='integer' AND d.received_at_ms BETWEEN 1 AND ?5
                AND typeof(d.delivery_id)='text' AND length(d.delivery_id) BETWEEN 1 AND 128
                AND length(CAST(d.delivery_id AS BLOB))=length(d.delivery_id)
                AND d.delivery_id NOT GLOB '*[^a-zA-Z0-9_-]*'
                AND typeof(d.payload_sha256)='text' AND length(d.payload_sha256)=64
                AND length(CAST(d.payload_sha256 AS BLOB))=64
                AND d.payload_sha256 NOT GLOB '*[^0-9a-f]*'
                AND (t.enabled=1 OR d.state NOT IN ('blocked_credentials','blocked_budget'))
                  THEN d.state END AS status
           FROM automation_triggers t LEFT JOIN webhook_deliveries d ON d.trigger_id=t.id
           WHERE t.id=?1 AND t.project_id=?2 AND t.owner=?3 AND t.kind='webhook' AND t.enabled=?4
         )
         SELECT count(trigger_id),
                count(CASE WHEN status='blocked_credentials' THEN 1 END),
                count(CASE WHEN status='blocked_budget' THEN 1 END),
                count(CASE WHEN status='skipped_overlap' THEN 1 END),
                count(CASE WHEN status='fired' THEN 1 END),
                count(CASE WHEN status='expired' THEN 1 END)
         FROM receipts GROUP BY id",
            params![id, project, owner, enabled, now],
            |row| {
                Ok([
                    row.get::<_, i64>(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ])
            },
        )
        .ok()?;
    let [total, credentials, budget, overlap, fired, expired] = counts;
    let unverified = total - credentials - budget - overlap - fired - expired;
    if total > i64::from(u32::MAX) || unverified < 0 {
        return None;
    }
    Some(json!({
        "triggerId":id, "projectId":project, "generation":generation, "enabled":enabled,
        "checkedAtMs":now, "total":total,
        "counts":{"blockedCredentials":credentials, "blockedBudget":budget,
            "skippedOverlap":overlap,"fired":fired,"expired":expired,"unverified":unverified}
    }))
}

#[cfg(test)]
#[path = "automation_receipt_tests.rs"]
mod tests;
