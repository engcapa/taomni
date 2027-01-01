//! review.send owns the batch and immediately follows mail.sent in the
//! writer transaction. An ordinary message with the same type proves nothing.
use super::*;
use serde::Deserialize;
use std::collections::BTreeSet;

pub(super) struct History {
    pub items: Vec<HandoffItem>,
    pub earlier: u32,
    pub proof: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Batch {
    batch_id: String,
    snapshot_id: String,
    ids: Vec<String>,
}

const WINDOW: usize = 32;

pub(super) fn read(
    store: &OrchestrationStore,
    run: &str,
    source: &str,
    settled_seq: i64,
    now: i64,
) -> Result<History> {
    let mut statement=store.conn.prepare(
        "SELECT e.seq,e.created_at,m.id,d.id,d.mailbox_id,m.payload_ref,
             json_extract(e.projection_json,'$.snapshotId')
         FROM events e JOIN events s ON s.seq=e.seq-1 AND s.generation=e.generation
             AND s.run_id=e.run_id AND s.created_at=e.created_at AND s.event_type='mail.sent' AND s.revision=1
         JOIN messages m ON m.id=s.entity_id AND m.run_id=e.run_id AND m.created_at=e.created_at
             AND m.message_type='plan.review' AND m.sender_principal='desktop-human' AND m.reply_to IS NULL
         JOIN deliveries d ON d.message_id=m.id AND d.created_at=e.created_at
         JOIN mailboxes b ON b.id=d.mailbox_id AND b.run_id=e.run_id AND b.owner_id=b.id AND b.address_kind='direct'
         WHERE e.run_id=?1 AND e.entity_id=?2 AND e.generation=?3 AND e.revision=1
           AND e.event_type='review.send' AND e.created_at BETWEEN 1 AND ?4
           AND json_extract(e.projection_json,'$.taskId')=?2
           AND json_extract(s.projection_json,'$.messageId')=m.id
           AND json_extract(s.projection_json,'$.deliveryIds')=json_array(d.id)
           AND NOT EXISTS (SELECT 1 FROM deliveries other WHERE other.message_id=m.id AND other.id<>d.id)
           AND ((e.seq<?5 AND d.mailbox_id=?2) OR (e.seq>?5 AND d.mailbox_id<>?2))
         ORDER BY e.seq DESC"
    ).map_err(|_|stale())?;
    let mut rows = statement
        .query(params![run, source, store.generation(), now, settled_seq])
        .map_err(|_| stale())?;
    let mut verify=store.conn.prepare(
        "SELECT EXISTS(SELECT 1 FROM idempotency_keys k
             WHERE k.command='review.send' AND k.principal_id='desktop:main:desktop-human'
               AND k.generation=?1 AND k.entity_ref=?2 AND k.created_at=?3 AND k.args_hash=?4
               AND k.state='committed' AND json_extract(k.receipt_json,'$.taskId')=?2)
           AND (?5=?2 OR EXISTS(SELECT 1 FROM tasks t JOIN revision_origins o ON o.task_id=t.id
               WHERE t.id=?5 AND t.run_id=?6 AND t.parent_task_id=?2 AND o.origin_id=?2
                 AND t.created_at=?3 AND json_extract(t.spec_json,'$.kind')='review_revision'
                 AND json_extract(t.spec_json,'$.originRunId')=?6 AND json_extract(t.spec_json,'$.originTaskId')=?2
                 AND json_extract(t.spec_json,'$.batchId')=?7 AND json_extract(t.spec_json,'$.snapshotId')=?8))
           AND (SELECT COUNT(*) FROM reviews WHERE batch_id=?7)=json_array_length(?9)
           AND (SELECT COUNT(*) FROM json_each(?9) i JOIN reviews r ON r.id=i.value
                WHERE r.task_id=?2 AND r.batch_id=?7 AND r.snapshot_id=?8 AND r.created_at<=?3
                  AND r.state IN ('sent','resolved')
                  AND ((r.file_path='plan.json' AND r.base_blob=?8 AND r.reviewed_blob=?8)
                    OR EXISTS (SELECT 1 FROM review_snapshots f WHERE f.task_id=?2 AND f.snapshot_id=?8
                      AND f.file_path=r.file_path AND f.base_blob=r.base_blob AND f.reviewed_blob=r.reviewed_blob)))
               =json_array_length(?9)"
    ).map_err(|_|stale())?;
    let mut items = Vec::new();
    let mut earlier = 0u32;
    let mut proof = Sha256::new();
    while let Some(row) = rows.next().map_err(|_| stale())? {
        let read = |n| row.get::<_, String>(n).map_err(|_| stale());
        let seq: i64 = row.get(0).map_err(|_| stale())?;
        let sent: i64 = row.get(1).map_err(|_| stale())?;
        let recipient = read(4)?;
        let Ok(batch) = serde_json::from_str::<Batch>(&read(5)?) else {
            continue;
        };
        let count = batch.ids.len();
        if !(1..=256).contains(&count)
            || batch.ids.iter().collect::<BTreeSet<_>>().len() != count
            || batch.snapshot_id != read(6)?
            || !uuid::Uuid::parse_str(&batch.batch_id)
                .is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == batch.batch_id)
        {
            continue;
        }
        let args = digest(json!({"taskId":source,"snapshotId":batch.snapshot_id,"ids":batch.ids}));
        let valid: bool = verify
            .query_row(
                params![
                    store.generation(),
                    source,
                    sent,
                    args,
                    recipient,
                    run,
                    batch.batch_id,
                    batch.snapshot_id,
                    json!(batch.ids).to_string()
                ],
                |r| r.get(0),
            )
            .map_err(|_| stale())?;
        if !valid {
            continue;
        }
        // Bind even the older confirmed batches without retaining their bodies.
        proof.update(
            digest(json!([
                seq,
                sent,
                read(2)?,
                read(3)?,
                recipient,
                args,
                batch.batch_id
            ]))
            .as_bytes(),
        );
        if items.len() < WINDOW {
            items.push(item(
                &format!("recent{}", items.len() + 1),
                "message",
                &format!("reviewSent:{count}"),
                1,
            ));
        } else {
            earlier = earlier.checked_add(1).ok_or_else(stale)?;
        }
    }
    Ok(History {
        items,
        earlier,
        proof: hex::encode(proof.finalize()),
    })
}
