//! One selected count, never a second delivery or a replayable receipt.
use super::*;

const READ: &str = "handoff.omitted";

fn lookup(preview: &Value, id: &str) -> Value {
    let selection = &preview["selection"];
    json!({"handoffId":preview["handoffId"],"previewHash":preview["previewHash"],
        "runId":selection["runId"],"sourceTaskId":selection["sourceTaskId"],
        "sourceRevision":selection["sourceRevision"],"targetThread":selection["targetThread"],
        "itemId":id})
}

fn preview(f: &Fixture, name: &str, budget: usize) -> Value {
    let reply = f.send(name, "handoff.prepare", request(f, budget));
    assert!(reply.ok, "{reply:?}");
    reply.result.unwrap()
}

fn unchanged(f: &Fixture) -> (u64, String, i64) {
    let store = f.svc.store_guard().unwrap();
    let (row, cached) = store.conn.query_row(
        "SELECT json_array(allowed_item_ids_json,omitted_ranges_json,delivery_state,created_at,updated_at,budget_bytes),
            (SELECT COUNT(*) FROM idempotency_keys WHERE command='handoff.omitted')
          FROM handoffs WHERE source_task_id=?1 ORDER BY rowid DESC LIMIT 1",
        [&f.source],|r| Ok((r.get(0)?,r.get(1)?)),
    ).unwrap();
    (store.watermark_seq().unwrap(), row, cached)
}

#[test]
fn r2626_one_exact_count_without_cache_mutation_or_delivery() {
    let f = plan("Claude Code", 35);
    let view = preview(&f, "review", 1000);
    assert_eq!(view["earlier"], 3);
    let entries = view["omittedRanges"].as_array().unwrap();
    assert!(entries.len() > 1);
    assert_eq!(entries.last().unwrap()["itemId"], "recent32");
    let before = unchanged(&f);
    let totals = f.counts();
    for entry in [entries.first().unwrap(), entries.last().unwrap()] {
        let params = lookup(&view, entry["itemId"].as_str().unwrap());
        let reply = f.send("same", READ, params.clone());
        assert!(reply.ok, "{reply:?}");
        assert_eq!(reply.request_id, "same");
        assert_eq!(reply.seq, Some(before.0.to_string()));
        assert!(reply.next.is_none());
        let mut expected = params;
        expected["reviewSent"] = json!(1);
        expected["originalBytes"] = json!(12);
        expected["expiresAtMs"] = view["expiresAtMs"].clone();
        assert_eq!(reply.result, Some(expected));
    }
    assert_eq!(before.2, 0);
    assert_eq!(unchanged(&f), before);
    assert_eq!(f.counts(), totals);
    assert!(f.confirm("send", &view, "native").ok);
    let pending = f.counts();
    assert_eq!(pending, (totals.0, totals.1 + 1, totals.2 + 1));
    let reply = f.send("same", READ, lookup(&view, "recent32"));
    assert!(!reply.ok && reply.result.is_none());
    assert_eq!(f.counts(), pending);
}

#[test]
fn r2627_no_arbitrary_history_included_item_or_supplied_batch_data() {
    let f = plan("ACP · Gemini", 12);
    let view = preview(&f, "review", 1000);
    let valid = lookup(&view, "recent12");
    assert!(f.send("probe", READ, valid.clone()).ok);
    for id in [
        "review",
        "summary",
        "earlier",
        "recent0",
        "recent01",
        "recent+1",
        "recent1",
        "recent13",
        "recent33",
        "recent12 ",
    ] {
        assert!(!f.send("probe", READ, lookup(&view, id)).ok, "{id}");
    }
    for (key, bad) in [
        ("handoffId", json!("other")),
        ("sourceTaskId", json!(f.target)),
        ("runId", json!("other")),
        ("previewHash", json!("other")),
        ("targetThread", json!(f.source)),
        ("sourceRevision", view["sourceRevision"].clone()),
        ("sourceRevision", json!("01")),
        ("reviewSent", json!(1)),
        ("originalBytes", json!(12)),
        ("batchId", json!("external")),
        ("targetDispatch", json!("new")),
        ("body", json!("untrusted")),
    ] {
        let mut params = valid.clone();
        params[key] = bad;
        let reply = f.send("probe", READ, params);
        assert!(!reply.ok && reply.result.is_none(), "{key}");
    }
    let next = preview(&f, "replacement", 64000);
    assert!(next["omittedRanges"].as_array().unwrap().is_empty());
    assert!(!f.send("probe", READ, valid).ok);
    assert!(!f.send("probe", READ, lookup(&next, "recent12")).ok);
    assert!(f.confirm("revoke", &next, "revoke").ok);
}

fn check_drift(conn: &rusqlite::Connection, created: i64, read: impl Fn(i64) -> bool) {
    assert!(read(created));
    assert!(!read(created - 1));
    assert!(!read(created + 120_000));
    for sql in [
        "UPDATE handoffs SET omitted_ranges_json='[]'",
        "UPDATE handoffs SET budget_bytes=budget_bytes+1",
        "UPDATE handoffs SET delivery_id='other'",
        "UPDATE handoffs SET updated_at=updated_at+1",
        "UPDATE handoffs SET allowed_item_ids_json=json_set(allowed_item_ids_json,'$.review.portable.earlier',0)",
        "UPDATE handoffs SET allowed_item_ids_json=json_set(allowed_item_ids_json,'$.review.portable.fingerprint','other')",
        "UPDATE events SET projection_json='{}' WHERE event_type='handoff.prepared'",
        "UPDATE idempotency_keys SET args_hash='other' WHERE command='run.approve'",
        "UPDATE reviews SET state='outdated' WHERE rowid=(SELECT MIN(rowid) FROM reviews)",
        "UPDATE reviews SET state='outdated' WHERE rowid=(SELECT MAX(rowid) FROM reviews)",
        "UPDATE grants SET revoked_at=created_at WHERE dispatch_id IN(SELECT id FROM dispatches WHERE state='active')",
        "UPDATE grants SET epoch=epoch+1 WHERE dispatch_id IN(SELECT id FROM dispatches WHERE state='active')",
        "UPDATE worktree_artifacts SET tree_oid='other'",
        "UPDATE tasks SET revision=revision+1 WHERE state='completed'",
        "UPDATE tasks SET revision=revision+1 WHERE state='running'",
    ] {
        conn.execute_batch("SAVEPOINT omission").unwrap();
        assert!(conn.execute(sql, []).unwrap() > 0, "{sql}");
        assert!(!read(created), "{sql}");
        conn.execute_batch("ROLLBACK TO omission; RELEASE omission")
            .unwrap();
    }
    assert!(read(created));
}

#[test]
fn r2628_rechecks_plan_grant_source_and_entire_omission_marker_window() {
    let f = plan("Claude Code", 35);
    let view = preview(&f, "review", 1000);
    let query = lookup(&view, "recent32");
    let owner = Owner {
        instance: f.svc.instance_id(),
        vault: f.svc.vault_epoch(),
        diagnostic_read: None,
    };
    let store = f.svc.store_guard().unwrap();
    let created = view["expiresAtMs"].as_i64().unwrap() - TTL;
    check_drift(&store.conn, created, |now| {
        omitted::inspect(&store, owner, &f.human.subject, &query, now).is_ok()
    });
}

#[test]
fn r2629_original_owner_cannot_replay_after_replacement_revocation_or_vault_change() {
    let f = plan("ACP · Gemini", 12);
    let view = preview(&f, "review", 1000);
    let input = lookup(&view, "recent12");
    assert!(f.send("repeat", READ, input.clone()).ok);
    for other in [
        AuthenticatedPrincipal::desktop_human("detached", now_ms()),
        viewer(&f),
    ] {
        let denied = invoke(&f.svc, &other, "repeat", READ, input.clone());
        assert!(!denied.ok && denied.result.is_none());
    }
    assert!(f.confirm("cancel", &view, "revoke").ok);
    assert!(!f.send("repeat", READ, input).ok);
    let next = preview(&f, "replacement", 1000);
    let fresh = lookup(&next, "recent12");
    assert!(f.send("repeat", READ, fresh.clone()).ok);
    f.svc.on_vault_locked(now_ms()).unwrap();
    assert!(!f.send("repeat", READ, fresh.clone()).ok);
    f.svc.on_vault_unlocked();
    assert!(!f.send("repeat", READ, fresh).ok);
    assert_eq!(unchanged(&f).2, 0);
}

#[test]
fn r2630_only_canonical_sent_counts_in_the_verified_source_range() {
    let f = plan("Claude Code", 1);
    let store = f.svc.store_guard().unwrap();
    let mut original =
        portable_source::collect(&store, &f.run, &f.source, &f.target, now_ms()).unwrap();
    for n in [1, 9, 10, 99, 100, 256] {
        original.recent[0].content = format!("reviewSent:{n}");
        assert_eq!(omitted::pick(&original, "recent1"), Some(n));
    }
    for invalid in [
        "reviewSent:0",
        "reviewSent:+1",
        "reviewSent:01",
        "reviewSent:257",
        "reviewSent:256\n",
        "private",
    ] {
        original.recent[0].content = invalid.into();
        assert!(omitted::pick(&original, "recent1").is_none());
    }
}
