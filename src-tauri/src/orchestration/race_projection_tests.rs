//! Membership and authority across the task list, private snapshot and event cursor.
use super::*;

fn task<'a>(rows: &'a Value, id: &str) -> &'a Value {
    rows.as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id)
        .unwrap()
}

#[test]
fn r2616_list_only_includes_registered_tasks_despite_mirroring_the_race_id() {
    let (mut store, members) = fixture();
    for write in [false, true] {
        let mut scope = vec!["worktree:read".into()];
        if write {
            scope.push("worktree:write".into());
        }
        let (shadow, _, _) = store
            .create_task(
                &CreateTaskParams {
                    run_id: "r".into(),
                    title: "[Race model] goal".into(),
                    agent_id: "Codex".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    branch: None,
                    spec: json!({"raceId":RACE,"planOnly":false}),
                    requested_scope: scope,
                },
                4,
            )
            .unwrap();
        for run in [None, Some("r")] {
            let mut rows = store.list_tasks_json(run).unwrap();
            assert_eq!(task(&rows, &shadow).get("openRaceId"), Some(&Value::Null));
            assert_eq!(task(&rows, "winner")["openRaceId"], RACE);
            assert_eq!(task(&rows, "other-task")["openRaceId"], RACE);
            assert!(
                rows.as_array()
                    .unwrap()
                    .iter()
                    .all(|row| row.get("raceDispatchId").is_none())
            );
            selection::project(&store, &mut rows);
            assert_eq!(task(&rows, "winner")["raceDispatchId"], "d");
            assert!(task(&rows, &shadow).get("raceDispatchId").is_none());
        }
        assert!(select_race_winner(&mut store, RACE, &shadow, &members, 10).is_err());
        unchanged(&store);
    }
    select_race_winner(&mut store, RACE, "winner", &members, 10).unwrap();
    let rows = store.list_tasks_json(None).unwrap();
    assert!(
        rows.as_array()
            .unwrap()
            .iter()
            .all(|row| row["openRaceId"].is_null())
    );
}

#[test]
fn r2617_bad_rosters_cannot_publish_partial_lists_or_break_unrelated_tasks() {
    let (mut store, members) = fixture();
    let duplicate = json!([members[0], members[0]]).to_string();
    let mut changed = members.clone();
    changed[1].task_id = "absent".to_owned();
    store.conn.execute_batch(
        "INSERT INTO races(race_id,run_id,objective,contestants_json,created_at)
         VALUES ('race-987654','other','goal','malformed',2);
         INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
         VALUES ('unrelated','other','separate','Codex','b','{\"raceId\":\"race-987654\"}','[]','ready',2,2);"
    ).unwrap();
    let rows = store.list_tasks_json(None).unwrap();
    assert_eq!(task(&rows, "winner")["openRaceId"], RACE);
    assert_eq!(
        task(&rows, "unrelated").get("openRaceId"),
        Some(&Value::Null)
    );
    for raw in [
        "{".to_owned(),
        "[true,false]".to_owned(),
        duplicate,
        json!(changed).to_string(),
    ] {
        store
            .conn
            .execute(
                "UPDATE races SET contestants_json=?1 WHERE race_id=?2",
                params![raw, RACE],
            )
            .unwrap();
        let mut rows = store.list_tasks_json(None).unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 3);
        selection::project(&store, &mut rows);
        for row in rows.as_array().unwrap() {
            assert_eq!(row.get("openRaceId"), Some(&Value::Null));
            assert!(row.get("raceDispatchId").is_none());
        }
        assert!(select_race_winner(&mut store, RACE, "winner", &members, 10).is_err());
        unchanged(&store);
    }
    store
        .conn
        .execute(
            "UPDATE races SET contestants_json=?1,settled_at=9 WHERE race_id=?2",
            params![json!(members).to_string(), RACE],
        )
        .unwrap();
    assert!(task(&store.list_tasks_json(None).unwrap(), "winner")["openRaceId"].is_null());
}

#[test]
fn r2618_original_worktree_scope_and_issued_grant_are_two_distinct_witnesses() {
    let (mut store, members) = fixture();
    let valid = r#"["worktree:write","worktree:read"]"#;
    for query in [
        "UPDATE grants SET actions_json=?1",
        "UPDATE tasks SET requested_scope_json=?1 WHERE id='winner'",
        "UPDATE tasks SET requested_scope_json=?1 WHERE id='other-task'",
    ] {
        for invalid in [
            "{",
            "[]",
            r#"["worktree:read"]"#,
            r#"["worktree:write","worktree:write"]"#,
            r#"["worktree:read","worktree:write","worktree:exec"]"#,
            r#"["worktree:read","worktree:write","worktree:read"]"#,
            r#"{"worktree:read":true,"worktree:write":true}"#,
        ] {
            store.conn.execute(query, [invalid]).unwrap();
            let mut rows =
                json!([{"runId":"r","id":"winner","openRaceId":RACE,"state":"completed"}]);
            selection::project(&store, &mut rows);
            assert!(rows[0].get("raceDispatchId").is_none(), "{query} {invalid}");
            assert!(select_race_winner(&mut store, RACE, "winner", &members, 10).is_err());
            unchanged(&store);
        }
        store.conn.execute(query, [valid]).unwrap();
        let mut rows = store.list_tasks_json(Some("r")).unwrap();
        selection::project(&store, &mut rows);
        assert_eq!(task(&rows, "winner")["raceDispatchId"], "d");
    }
    select_race_winner(&mut store, RACE, "winner", &members, 100).unwrap();
}

#[test]
fn r2619_winner_receipts_and_owner_holds_are_private_but_keep_each_event_cursor() {
    let (mut store, members) = fixture();
    let hold = "gate-main-0123456789abcdef0123456789abcdef";
    store.insert_gate(hold, "r", "other-task", None, 4).unwrap();
    store
        .resolve_gate(hold, 1, "allow", "desktop-human", None, 5)
        .unwrap();
    let (ordinary, _) = store.create_gate("r", "other-task", None, 6).unwrap();
    store
        .resolve_gate(&ordinary, 1, "allow", "human", None, 7)
        .unwrap();
    // Old committed winner events may have stored the paths themselves.
    store
        .append_event(
            Some("r"),
            "legacy",
            2,
            "race.winner_selected",
            &json!({"winnerTaskId":"prior","preservedLosingWorktrees":["private/path"]}),
            8,
        )
        .unwrap();
    select_race_winner(&mut store, RACE, "winner", &members, 10).unwrap();
    let raw = store.events_since("g", 0, 20).unwrap();
    assert_eq!(raw.len(), 6);
    assert_eq!(
        raw[4].projection["preservedLosingWorktrees"][0],
        "private/path"
    );
    assert_eq!(raw[5].projection["winnerDispatchId"], "d");
    let mut observer = raw.clone();
    store.redact_main_only_events(&mut observer).unwrap();
    assert_eq!(
        observer
            .iter()
            .map(|event| event.event_type.as_str())
            .collect::<Vec<_>>(),
        [
            "projection.invalidated",
            "projection.invalidated",
            "gate.opened",
            "gate.resolved",
            "projection.invalidated",
            "projection.invalidated"
        ]
    );
    assert_eq!(&observer[2..4], &raw[2..4]);
    assert_eq!(observer[2].projection["gateId"], ordinary);
    assert_eq!(observer[3].projection["state"], "approved");
    for index in [0, 1, 4, 5] {
        let event = &observer[index];
        assert_eq!(event.seq, raw[index].seq);
        assert!(event.entity_id.is_empty() && event.run_id.is_none());
        assert!(event.projection.is_null());
        assert_eq!(event.revision, "0");
    }
    assert_eq!(store.events_since("g", 0, 20).unwrap(), raw);
}

#[test]
fn r2620_owner_can_close_the_original_roster_after_a_normal_task_names_the_same_race() {
    use crate::orchestration::{
        contract::{AuthenticatedPrincipal, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest},
        service::OrchestrationService,
        store::now_ms,
    };
    let service = OrchestrationService::open_in_memory("g").unwrap();
    service.commit(|store| Ok(seed(store))).unwrap();
    let main = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let execute = |id: &str, command: &str, params: Value| {
        service
            .execute(
                &main,
                OrchestrationRequest {
                    protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                    request_id: id.into(),
                    command: command.into(),
                    params,
                },
            )
            .result
            .unwrap()
    };
    let created = execute(
        "extra",
        "task.create",
        json!({
            "runId":"r","title":"ordinary","agentId":"Codex","requestedScope":["worktree:read"],
            "spec":{"raceId":RACE,"planOnly":false}
        }),
    );
    let ordinary = created["taskId"].as_str().unwrap();
    let visible = service.subscribe("detached").unwrap();
    assert!(
        task(&visible.tasks, "winner")
            .get("raceDispatchId")
            .is_none()
    );
    let before = service.subscribe("main").unwrap();
    assert_eq!(
        task(&before.tasks, ordinary).get("openRaceId"),
        Some(&Value::Null)
    );
    assert_eq!(task(&before.tasks, "winner")["raceDispatchId"], "d");
    assert_eq!(task(&before.tasks, "other-task")["openRaceId"], RACE);
    let request = json!({"runId":"r","generation":before.generation,"raceId":RACE,
        "winnerTaskId":"winner","expectedDispatchId":"d"});
    let result = execute("pick", "race.select", request.clone());
    assert_eq!(
        result,
        json!({"raceId":RACE,"winnerTaskId":"winner","winnerDispatchId":"d",
        "preservedLosingWorktrees":[]})
    );
    assert_eq!(execute("pick", "race.select", request.clone()), result);
    let after = service.subscribe("main").unwrap();
    assert_ne!(before.subscription_id, after.subscription_id);
    for id in [ordinary, "winner", "other-task"] {
        let row = task(&after.tasks, id);
        assert_eq!(row.get("openRaceId"), Some(&Value::Null));
        assert!(row.get("raceDispatchId").is_none());
    }

    // A committed key must not vouch for a decision whose authority changed.
    service
        .commit(|store| {
            store
                .conn
                .execute("UPDATE grants SET revoked_at=9 WHERE id='grant'", [])
                .unwrap();
            Ok(())
        })
        .unwrap();
    let stale = service.execute(
        &main,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "pick".into(),
            command: "race.select".into(),
            params: request,
        },
    );
    assert!(stale.result.is_none() && stale.error.is_some());
    service
        .commit(|store| {
            let count: i64 = store
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM events WHERE event_type='race.winner_selected'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(count, 1);
            Ok(())
        })
        .unwrap();
}
