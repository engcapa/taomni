//! Check the first-party event sequence, including ties in millisecond
//! timestamps. Never substitute the current recipient's latest completion.
use super::*;

// SQLite also recognizes the individual equality term used when loading
// one pending delivery. Keep both paths on the same partial index.
const RELEVANT: &str = "event_type='handoff.prepared' OR event_type='handoff.pending' OR event_type='handoff.injected'
    OR event_type='dispatch.claimed' OR event_type='dispatch.active' OR event_type='dispatch.stopping'
    OR event_type='dispatch.settled' OR event_type='task.cancel_requested' OR event_type='domain.session.operation'";

pub(in crate::orchestration) fn index_receipts(
    conn: &rusqlite::Connection,
) -> rusqlite::Result<()> {
    conn.execute(
        &format!("CREATE INDEX IF NOT EXISTS handoff_settlement_history ON events(entity_id,generation,seq)
                  WHERE {RELEVANT}"), [],
    )?;
    Ok(())
}

fn evidence_query() -> String {
    format!("SELECT seq,run_id,event_type,revision,projection_json,created_at FROM events
          WHERE generation=?1 AND entity_id IN (?2,?3,?4,?5) AND ({RELEVANT}) AND (
            (entity_id=?2 AND event_type IN ('handoff.prepared','handoff.pending','handoff.injected'))
            OR (entity_id=?3 AND event_type IN ('dispatch.claimed','dispatch.active','dispatch.stopping','dispatch.settled'))
            OR (entity_id=?4 AND event_type='task.cancel_requested' AND json_extract(projection_json,'$.activeDispatchId')=?3)
            OR (entity_id=?5 AND event_type='domain.session.operation' AND json_extract(projection_json,'$.operationId')=?6))
          ORDER BY seq LIMIT 10")
}

fn load(
    store: &OrchestrationStore,
    row: &Delivery,
    read: &Reading<'_>,
    recipient: &str,
    dispatch: &str,
) -> Option<BTreeMap<String, Event>> {
    let mut query = store.conn.prepare_cached(&evidence_query()).ok()?;
    let mut records = query
        .query(params![
            store.generation(),
            row.id,
            dispatch,
            recipient,
            read.dispatch,
            read.id
        ])
        .ok()?;
    let mut result = BTreeMap::new();
    let mut previous = 0;
    while let Some(r) = records.next().ok()? {
        let mut key: String = r.get(2).ok()?;
        let raw: String = r.get(4).ok()?;
        let event = Event {
            sequence: r.get(0).ok()?,
            revision: r.get(3).ok()?,
            at: r.get(5).ok()?,
            payload: serde_json::from_str(&raw).ok()?,
        };
        // The store writes complete compact JSON. Reject duplicate keys,
        // missing records, extra lifecycle transitions and clock rollback.
        if r.get::<_, String>(1).ok()? != row.proof["selection"]["runId"]
            || event.at < previous
            || event.sequence <= 0
            || event.revision <= 0
            || event.payload.to_string() != raw
        {
            return None;
        }
        previous = event.at;
        if key == "domain.session.operation" {
            key = match event.payload["state"].as_str()? {
                "reading" => "read.begin",
                state if state == read.reason => "read.end",
                _ => return None,
            }
            .to_owned();
        }
        if result.insert(key, event).is_some() {
            return None;
        }
    }
    // Two read events, three handoff events and four dispatch events.
    (result.len() == 9).then_some(result)
}

pub(super) fn check(
    store: &OrchestrationStore,
    row: &Delivery,
    read: &Reading<'_>,
    attempt: &Attempt,
) -> Option<(i64, i64)> {
    let proof = &row.proof;
    let selected = &proof["selection"];
    let task = selected["targetThread"].as_str()?;
    let dispatch = row.dispatch.as_deref()?;
    let events = load(store, row, read, task, dispatch)?;
    let start = events.get("read.begin")?;
    let end = events.get("read.end")?;
    let prepared = events.get("handoff.prepared")?;
    let pending = events.get("handoff.pending")?;
    let signed = events.get("handoff.injected")?;
    let claimed = events.get("dispatch.claimed")?;
    let active = events.get("dispatch.active")?;
    let settled = events.get("dispatch.settled")?;
    let id = &row.id;
    let delivery = &row.view.delivery_id;
    let message = &row.view.message_id;
    let read_body = |state: &str| json!({"operationId":read.id,"state":state,"action":read.action});
    let preview = json!({"handoffId":id,"sourceTaskId":selected["sourceTaskId"],"targetThread":task,"omittedCount":0});
    let sent = json!({"handoffId":id,"targetThread":task,"deliveryState":"pending","deliveryId":delivery,
                      "messageId":message,"deliveryIds":[delivery]});
    let acknowledgment = json!({"handoffId":id,"targetThread":task,"deliveryId":delivery,
                      "consumerGeneration":row.view.consumer_generation,"ackedBy":row.actor,"deliveryState":"injected"});
    let claim = json!({"dispatchId":dispatch,"taskId":task,"attemptSeq":attempt.number,
                       "branch":attempt.branch,"slotHeld":true});
    if !start.precedes(end)
        || !end.precedes(prepared)
        || !prepared.precedes(pending)
        || !pending.precedes(signed)
        || !claimed.precedes(active)
        || !active.precedes(signed)
        || start.at != read.started
        || end.at != read.ended
        || !start.matches(read.epoch, read_body("reading"))
        || !end.matches(read.epoch, read_body(read.reason))
        || prepared.at != proof["createdAtMs"].as_i64()?
        || pending.at >= proof["expiresAtMs"].as_i64()?
        || pending.sequence != row.seq
        || signed.at != row.acked_at?
        || !prepared.matches(1, preview)
        || !pending.matches(2, sent)
        || !signed.matches(3, acknowledgment)
        || claimed.at != attempt.created
        || claimed.payload != claim
        || !active.matches(1, json!({"dispatchId":dispatch,"taskId":task}))
    {
        return None;
    }
    // A first claim follows the owner's confirmation. An already-active
    // recipient predates the preview. A takeover must be a later attempt.
    let revision = selected["targetRevision"].as_str()?.parse::<i64>().ok()?;
    let original = proof["targetAuthority"]["attempt"].as_i64()?;
    let matches_origin = match selected["targetDispatch"].as_str()? {
        "new" => {
            original == 0
                && pending.precedes(claimed)
                && (attempt.number > 1 || claimed.revision == revision.checked_add(1)?)
        }
        prior if prior == dispatch => {
            original == attempt.number && active.precedes(prepared) && claimed.revision <= revision
        }
        _ => original > 0 && attempt.number > original && pending.precedes(claimed),
    };
    if !matches_origin || revision <= 0 {
        return None;
    }
    let (state, stop) = match attempt.outcome.as_str() {
        "succeeded" | "failed" => {
            let stop = events.get("dispatch.stopping")?;
            let reported = json!({
                "status":"reportAccepted","taskId":task,"dispatchId":dispatch,"outcome":attempt.outcome
            });
            if stop.revision <= claimed.revision || stop.payload != reported {
                return None;
            }
            (
                if attempt.outcome == "succeeded" {
                    "completed"
                } else {
                    "failed"
                },
                stop,
            )
        }
        "cancelled" => {
            let cancel = events.get("task.cancel_requested")?;
            if !cancel.matches(1, json!({"taskId":task,"activeDispatchId":dispatch})) {
                return None;
            }
            ("cancelled", cancel)
        }
        _ => return None,
    };
    let promoted = settled.payload["promotedTasks"].as_array()?;
    let mut distinct = BTreeSet::new();
    if !signed.precedes(stop)
        || !stop.precedes(settled)
        || settled.at != attempt.settled
        || (state != "completed" && !promoted.is_empty())
        || promoted.iter().any(|v| {
            v.as_str()
                .is_none_or(|s| s.is_empty() || s == task || !distinct.insert(s))
        })
        || !settled.matches(
            2,
            json!({"dispatchId":dispatch,"taskId":task,"taskState":state,"promotedTasks":promoted}),
        )
    {
        return None;
    }
    Some((signed.sequence, settled.sequence))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r2826_receipt_lookup_indexes_only_lifecycle_events_in_new_and_existing_ledgers() {
        let store = OrchestrationStore::open_in_memory("g").unwrap();
        let conn = &store.conn;
        let check = || {
            let mut statement = conn
                .prepare(&format!("EXPLAIN QUERY PLAN {}", evidence_query()))
                .unwrap();
            let plan = statement
                .query_map(["g", "h", "d", "task", "source", "op"], |r| {
                    r.get::<_, String>(3)
                })
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            assert!(
                plan.iter()
                    .any(|s| s.contains("SEARCH events USING INDEX handoff_settlement_history")),
                "{plan:?}"
            );
            let pending: String = conn.query_row(
                "EXPLAIN QUERY PLAN SELECT seq FROM events WHERE entity_id=?1 AND generation=?2 AND event_type='handoff.pending'",
                ["h", "g"], |r| r.get(3),
            ).unwrap();
            assert!(pending.contains("handoff_settlement_history"), "{pending}");
        };
        check();
        conn.execute("DROP INDEX handoff_settlement_history", [])
            .unwrap();
        store
            .append_event(Some("run"), "h", 2, "handoff.pending", &json!({}), 1)
            .unwrap();
        store
            .append_event(Some("run"), "h", 3, "irrelevant", &json!({}), 2)
            .unwrap();
        index_receipts(conn).unwrap();
        index_receipts(conn).unwrap();
        check();
        let selected: i64 = conn.query_row(&format!(
            "SELECT COUNT(*) FROM events INDEXED BY handoff_settlement_history WHERE {RELEVANT}"), [], |r| r.get(0),
        ).unwrap();
        assert_eq!(selected, 1);
        assert_eq!(store.watermark_seq().unwrap(), 2);
    }
}
