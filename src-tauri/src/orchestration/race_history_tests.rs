//! Reconstruct a prior selection in a new private snapshot. No Git access.
use super::*;

fn chosen() -> OrchestrationStore {
    let (mut store, members) = fixture();
    select_race_winner(&mut store, RACE, "winner", &members, 10).unwrap();
    store
}

fn view(store: &OrchestrationStore) -> Value {
    let mut rows = store.list_tasks_json(Some("r")).unwrap();
    selection::project(store, &mut rows);
    rows.as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "winner")
        .unwrap()
        .clone()
}

#[test]
fn r2661_only_the_private_winner_row_recovers_a_decision_after_refresh() {
    let store = chosen();
    let plain = store.list_tasks_json(None).unwrap();
    assert!(
        plain
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row.get("raceSelection").is_none())
    );
    let mut rows = plain.clone();
    selection::project(&store, &mut rows);
    let selected = view(&store);
    assert_eq!(
        selected["raceSelection"],
        json!({
            "raceId":RACE,"dispatchId":"d","selectedAtMs":10,"eventSeq":"1",
            "contestantCount":2,"preservedLosingWorktreeCount":0
        })
    );
    assert_eq!(
        rows.as_array()
            .unwrap()
            .iter()
            .filter(|r| r.get("raceSelection").is_some())
            .count(),
        1
    );
    assert!(selected["openRaceId"].is_null() && selected.get("raceDispatchId").is_none());
    assert_eq!(store.list_tasks_json(None).unwrap(), plain);
}

#[test]
fn r2662_missing_or_ambiguous_evidence_clears_existing_results() {
    for sql in [
        "DELETE FROM events",
        "UPDATE events SET generation='other'",
        "UPDATE events SET run_id='other'",
        "UPDATE events SET revision=3",
        "UPDATE events SET created_at=9",
        "UPDATE races SET settled_at=11",
        "UPDATE events SET created_at=8; UPDATE races SET settled_at=8",
        "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
          SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events",
    ] {
        let store = chosen();
        let mut rows = json!([view(&store)]);
        assert_eq!(rows[0]["raceSelection"]["dispatchId"], "d");
        store.conn.execute_batch(sql).unwrap();
        selection::project(&store, &mut rows);
        assert!(rows[0].get("raceSelection").is_none(), "{sql}");
    }
}

#[test]
fn r2663_closed_result_never_rebinds_to_a_changed_attempt_or_grant() {
    for sql in [
        "UPDATE tasks SET attempt_count=2 WHERE id='winner'",
        "UPDATE dispatches SET outcome='failed'",
        "UPDATE worktrees SET quarantined=1 WHERE task_id='winner'",
        "UPDATE worktrees SET base_commit='later' WHERE task_id='other-task'",
        "UPDATE grants SET revoked_at=9",
        "UPDATE runs SET state='frozen' WHERE id='r'",
    ] {
        let store = chosen();
        assert_eq!(view(&store)["raceSelection"]["raceId"], RACE);
        store.conn.execute_batch(sql).unwrap();
        assert!(view(&store).get("raceSelection").is_none(), "{sql}");
    }
}

#[test]
fn r2664_historical_paths_malformed_counts_and_inconsistent_ids_are_not_projected() {
    for (key, value) in [
        ("preservedLosingWorktrees", json!(["private/path"])),
        ("winnerTaskId", json!("other-task")),
        ("winnerDispatchId", json!("old")),
        ("raceId", json!("other")),
        ("preservedLosingWorktreeCount", json!("1")),
        ("preservedLosingWorktreeCount", json!(2)),
        ("preservedLosingWorktreeCount", json!(-1)),
    ] {
        let store = chosen();
        assert_eq!(view(&store)["raceSelection"]["contestantCount"], 2);
        store
            .conn
            .execute(
                "UPDATE events SET projection_json=json_set(projection_json,?1,json(?2))",
                params![format!("$.{key}"), value.to_string()],
            )
            .unwrap();
        assert!(view(&store).get("raceSelection").is_none(), "{key}");
    }
}

#[test]
fn r2665_selection_evidence_keeps_the_original_count_and_large_decimal_cursor() {
    let store = chosen();
    store
        .conn
        .execute(
            "UPDATE events SET seq=9007199254740993,
        projection_json=json_set(projection_json,'$.preservedLosingWorktreeCount',1)",
            [],
        )
        .unwrap();
    let selected = view(&store);
    assert_eq!(selected["raceSelection"]["eventSeq"], "9007199254740993");
    assert_eq!(selected["raceSelection"]["preservedLosingWorktreeCount"], 1);
    assert!(
        !selected["raceSelection"]
            .to_string()
            .contains("unmaterialized")
    );
    assert_eq!(view(&store), selected);
}
