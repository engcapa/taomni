//! Reinspect one budget omission while the original owner is reviewing it.
//! The projection is reconstructed once. Only its count survives repacking.
use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Lookup {
    handoff_id: String,
    preview_hash: String,
    run_id: String,
    source_task_id: String,
    source_revision: String,
    target_thread: String,
    item_id: String,
}

fn ordinal(id: &str) -> Option<usize> {
    let index = id.strip_prefix("recent")?.parse::<usize>().ok()?;
    ((1..=32).contains(&index) && id == format!("recent{index}")).then_some(index)
}

pub(super) fn pick(projection: &portable_source::Projection, id: &str) -> Option<u16> {
    let item = projection.recent.get(ordinal(id)? - 1)?;
    let count = item
        .content
        .strip_prefix("reviewSent:")?
        .parse::<u16>()
        .ok()?;
    (item.item_id == id
        && (1..=256).contains(&count)
        && item.content == format!("reviewSent:{count}"))
    .then_some(count)
}

pub(super) fn matches(report: &portable_handoff::Report, id: &str, count: u16) -> bool {
    report.omitted_ranges.iter().any(|range| {
        range.item_id == id
            && range.reason == "budget_exceeded"
            && range.original_bytes == format!("reviewSent:{count}").len()
    })
}

pub(in crate::orchestration) fn read(
    store: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    host: &DispatchHostContext,
    now: i64,
) -> Result<(u64, Value, Option<&'static str>)> {
    let owner = Owner::current(actor, host)?;
    if req.command != "handoff.omitted" || !req.params.is_object() {
        return Err(invalid());
    }
    inspect(store, owner, &actor.subject, &req.params, now)
}

pub(super) fn inspect(
    store: &OrchestrationStore,
    owner: Owner<'_>,
    subject: &str,
    params: &Value,
    now: i64,
) -> Result<(u64, Value, Option<&'static str>)> {
    let query: Lookup = serde_json::from_value(params.clone()).map_err(|_| invalid())?;
    if ordinal(&query.item_id).is_none() {
        return Err(invalid());
    }

    // A delivery, rejection or replacement consumes the original review.
    // Require the untouched row and its sole preparation event in this generation.
    let (payload, revision, created, event): (String, i64, i64, String) = store.conn.query_row(
        "SELECT h.allowed_item_ids_json,h.source_revision,h.created_at,e.projection_json
         FROM handoffs h JOIN events e ON e.entity_id=h.id AND e.generation=?1
         WHERE h.id=?2 AND h.source_task_id=?3 AND h.target_thread=?4
           AND h.delivery_state='awaiting_confirmation' AND h.created_at=h.updated_at
           AND h.run_id IS NULL AND h.delivery_id IS NULL AND h.recipient_dispatch_id IS NULL
           AND h.recipient_ack_at IS NULL AND h.acked_by_principal IS NULL AND h.acked_consumer_generation IS NULL
           AND e.run_id=?5 AND e.event_type='handoff.prepared' AND e.revision=1 AND e.created_at=h.created_at
           AND NOT EXISTS(SELECT 1 FROM events x WHERE x.generation=?1 AND x.entity_id=h.id AND x.seq<>e.seq)
           AND NOT EXISTS(SELECT 1 FROM handoffs y WHERE y.source_task_id=h.source_task_id
             AND y.id<>h.id AND (y.rowid>h.rowid OR y.delivery_state IN ('awaiting_confirmation','pending')))",
        params![store.generation(), query.handoff_id, query.source_task_id, query.target_thread, query.run_id],
        |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
    ).map_err(|_| changed())?;
    let payload: Value = serde_json::from_str(&payload).map_err(|_| changed())?;
    let proof = &payload["review"];
    let omitted = proof["portable"]["omittedRanges"]
        .as_array()
        .ok_or_else(changed)?;
    let prepared: Value = serde_json::from_str(&event).map_err(|_| changed())?;
    if revision.to_string() != query.source_revision
        || payload["previewHash"] != query.preview_hash
        || proof["selection"]["portable"]["includeRecent"] != true
        || prepared
            != json!({"handoffId":query.handoff_id,"sourceTaskId":query.source_task_id,
            "targetThread":query.target_thread,"omittedCount":omitted.len()})
    {
        return Err(changed());
    }

    let current = store.authorization_now(now);
    let count = recheck(
        store,
        owner,
        subject,
        &query.run_id,
        &query.handoff_id,
        &query.source_task_id,
        revision,
        &query.target_thread,
        &payload,
        created,
        current,
        Some(&query.item_id),
    )?
    .ok_or_else(changed)?;
    let expires = proof["expiresAtMs"].as_i64().ok_or_else(changed)?;
    let seq = store.watermark_seq().map_err(|_| changed())?;
    // Walking signed history can take time. Check the target lease and the
    // original deadline again at the release boundary, without renewing either.
    let dispatch = proof["selection"]["targetDispatch"]
        .as_str()
        .ok_or_else(changed)?;
    let authority = crate::orchestration::handoff_release::target_authority(
        store,
        &query.run_id,
        &query.target_thread,
        dispatch,
        store.authorization_now(current),
    )
    .map_err(|_| changed())?;
    if authority != proof["targetAuthority"] || store.authorization_now(current) >= expires {
        return Err(changed());
    }
    Ok((
        seq,
        json!({
            "handoffId":query.handoff_id, "previewHash":query.preview_hash, "runId":query.run_id,
            "sourceTaskId":query.source_task_id, "sourceRevision":query.source_revision,
            "targetThread":query.target_thread, "itemId":query.item_id,
            "reviewSent":count, "originalBytes":format!("reviewSent:{count}").len(), "expiresAtMs":expires
        }),
        None,
    ))
}
