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

fn replay_pair() -> (Value, Value) {
    (
        json!({"raceId": RACE, "winnerTaskId": "winner", "expectedDispatchId": "d", "runId": "r", "generation": "g"}),
        json!({"raceId": RACE, "winnerTaskId": "winner", "winnerDispatchId": "d", "preservedLosingWorktrees": []}),
    )
}

#[test]
fn r2706_replay_needs_a_unique_committed_decision_even_for_the_owner() {
    let (req, receipt) = replay_pair();
    let (open, _) = fixture();
    assert!(selection::replay(&open, &req, &receipt).is_err());
    for sql in [
        "DELETE FROM events",
        "UPDATE events SET run_id='other'",
        "UPDATE events SET generation='old'",
        "UPDATE events SET projection_json='{}'",
        "UPDATE events SET created_at=11",
        "UPDATE events SET revision=1",
        "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
           SELECT generation,run_id,entity_id,revision,event_type,'{}',created_at FROM events",
    ] {
        let store = chosen();
        selection::replay(&store, &req, &receipt).unwrap();
        store.conn.execute_batch(sql).unwrap();
        assert!(selection::replay(&store, &req, &receipt).is_err(), "{sql}");
    }
}

#[test]
fn r2707_replay_revalidates_the_roster_settlement_and_authority() {
    let (req, receipt) = replay_pair();
    for sql in [
        "UPDATE tasks SET attempt_count=2 WHERE id='winner'",
        "UPDATE dispatches SET outcome='failed'",
        "UPDATE worktrees SET quarantined=1 WHERE task_id='winner'",
        "UPDATE worktrees SET base_commit='changed' WHERE task_id='other-task'",
        "UPDATE grants SET revoked_at=9",
        "UPDATE runs SET state='frozen' WHERE id='r'",
    ] {
        let store = chosen();
        store.conn.execute_batch(sql).unwrap();
        assert!(selection::replay(&store, &req, &receipt).is_err(), "{sql}");
    }
}

#[test]
fn r2708_full_and_legacy_requests_must_name_the_same_committed_winner() {
    let store = chosen();
    let (req, receipt) = replay_pair();
    let legacy = json!({"raceId":RACE,"winnerTaskId":"winner"});
    for params in [&legacy, &req] {
        selection::replay(&store, params, &receipt).unwrap();
    }
    for key in [
        "raceId",
        "winnerTaskId",
        "runId",
        "generation",
        "expectedDispatchId",
    ] {
        let mut bad = req.clone();
        bad[key] = json!("other");
        assert!(selection::replay(&store, &bad, &receipt).is_err(), "{key}");
        bad.as_object_mut().unwrap().remove(key);
        assert!(selection::replay(&store, &bad, &receipt).is_err(), "{key}");
    }
    for key in ["raceId", "winnerTaskId", "winnerDispatchId", "extra"] {
        let mut bad = receipt.clone();
        bad[key] = json!("other");
        assert!(selection::replay(&store, &req, &bad).is_err(), "{key}");
    }
}

#[test]
fn r2709_only_the_registered_losing_paths_can_be_replayed_without_new_disk_access() {
    let store = chosen();
    let (req, mut receipt) = replay_pair();
    let members = load_race_contestants(&store, RACE).unwrap();
    let original = json!([members[1].worktree_path]);
    receipt["preservedLosingWorktrees"] = original.clone();
    assert!(selection::replay(&store, &req, &receipt).is_err());
    store.conn.execute(
        "UPDATE events SET projection_json=json_set(projection_json,'$.preservedLosingWorktreeCount',1)",
        [],
    ).unwrap();
    selection::replay(&store, &req, &receipt).unwrap();
    for invalid in [
        json!([]),
        json!([members[0].worktree_path]),
        json!(["other/path"]),
        json!([null]),
        json!(null),
        json!([original[0], original[0]]),
    ] {
        receipt["preservedLosingWorktrees"] = invalid;
        assert!(selection::replay(&store, &req, &receipt).is_err());
    }
    assert_eq!(view(&store)["raceSelection"]["eventSeq"], "1");
}

#[test]
fn r2726_provider_defaults_remain_defaults_on_first_launch_and_resume() {
    use crate::orchestration::provider_label::parse;
    let labels = ["Claude Code", "Codex", "ACP · Gemini"].map(str::to_owned);
    let resolved = models::resolve(&labels).unwrap();
    assert_eq!(resolved.len(), 3);
    for (model, original) in resolved.iter().zip(&labels) {
        let spec = model.spec(RACE, "goal", "budget", 9007199254740993);
        assert_eq!(spec["providerInstance"], model.provider());
        assert_eq!(spec["raceDefault"], original.as_str());
        assert_eq!(spec["budgetLimitNano"], "9007199254740993");
        assert!(spec.get("modelId").is_none());
        assert!(model.is_default());
        let after = parse(model.provider(), spec["modelId"].as_str()).unwrap();
        assert_eq!(after, parse(original, None).unwrap());
        assert!(after.model.is_none());
    }
}

#[test]
fn r2727_explicit_models_are_forwarded_once_without_overwriting_the_provider() {
    use crate::orchestration::provider_label::parse;
    let inputs = [
        "claude-code:claude-sonnet-4-5",
        "codex:Codex",
        "acp:gemini-2.5-pro",
    ]
    .map(str::to_owned);
    for (item, label) in models::resolve(&inputs).unwrap().iter().zip(&inputs) {
        let spec = item.spec(RACE, "goal", "budget", 10);
        assert!(!item.is_default());
        assert!(spec.get("raceDefault").is_none());
        assert_eq!(spec["modelId"], label.split_once(':').unwrap().1);
        assert_eq!(
            parse(item.provider(), spec["modelId"].as_str()).unwrap(),
            parse(label, None).unwrap()
        );
    }
    assert!(models::resolve(&["codex:m1", "codex:m2"].map(str::to_owned)).is_ok());
    for pair in [
        ["Codex", "codex:m2"],
        ["ACP · Gemini", "gemini:m1"],
        ["claude:m", "claude-code:M"],
    ] {
        assert!(models::resolve(&pair.map(str::to_owned)).is_err());
    }
}

#[test]
fn r2728_an_accounting_alias_never_downgrades_a_pinned_peer_or_opens_a_private_plan() {
    for name in [
        "acp-v2",
        "ACP-V2:review",
        "acp-v2-preview",
        "DeepSeek API",
        "pty:aider",
        "Taomni Built-in",
        "acp:--extra",
    ] {
        assert!(
            models::resolve(&[String::from("Codex"), name.to_owned()]).is_err(),
            "{name}"
        );
    }
}

fn default_entry() -> (OrchestrationStore, Vec<RaceContestant>) {
    let (store, mut members) = fixture();
    let m = &mut members[0];
    m.provider_default = true;
    m.model_id = "Codex".into();
    m.provider_instance = "codex".into();
    store
        .conn
        .execute(
            "UPDATE races SET contestants_json=?1",
            [serde_json::to_string(&members).unwrap()],
        )
        .unwrap();
    store.conn.execute_batch("UPDATE tasks SET agent_id='codex',
        spec_json=json_set(json_remove(spec_json,'$.modelId'),'$.raceDefault','Codex','$.providerInstance','codex') WHERE id='winner';
        UPDATE dispatches SET agent_id='codex' WHERE id='d';").unwrap();
    (store, members)
}

#[test]
fn r2729_default_registration_survives_history_but_an_explicit_substitute_cannot_win() {
    let (mut store, members) = default_entry();
    select_race_winner(&mut store, RACE, "winner", &members, 10).unwrap();
    assert_eq!(view(&store)["raceSelection"]["dispatchId"], "d");
    for change in [
        "json_set(spec_json,'$.modelId','Codex')",
        "json_set(json_remove(spec_json,'$.raceDefault'),'$.modelId','Codex')",
        "json_set(spec_json,'$.modelId',null)",
        "json_set(spec_json,'$.raceDefault','Claude Code')",
        "json_remove(spec_json,'$.raceDefault')",
    ] {
        let (mut store, members) = default_entry();
        store
            .conn
            .execute(
                &format!("UPDATE tasks SET spec_json={change} WHERE id='winner'"),
                [],
            )
            .unwrap();
        assert!(
            select_race_winner(&mut store, RACE, "winner", &members, 10).is_err(),
            "{change}"
        );
        unchanged(&store);
    }
}

#[test]
fn r2730_legacy_rows_are_not_reinterpreted_as_defaults() {
    let (store, members) = fixture();
    let raw = serde_json::to_value(&members).unwrap();
    assert!(raw[0].get("providerDefault").is_none());
    assert_eq!(load_race_contestants(&store, RACE).unwrap(), members);
    let (store, _) = default_entry();
    assert_eq!(view(&store)["raceDispatchId"], "d");
    store.conn.execute("UPDATE races SET contestants_json=json_remove(contestants_json,'$[0].providerDefault')",[]).unwrap();
    assert!(view(&store).get("raceDispatchId").is_none());
}
