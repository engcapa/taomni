//! In-memory selection tests. No repository, process or checkout operations.
use super::*;
use serde_json::{Value, json};

const RACE: &str = "race-123456abcdef";

pub(super) fn fixture() -> (OrchestrationStore, Vec<RaceContestant>) {
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    let members = seed(&store);
    (store, members)
}

pub(in crate::orchestration) fn seed(store: &OrchestrationStore) -> Vec<RaceContestant> {
    let db = &store.conn;
    db.execute_batch(
        "INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
          VALUES ('r','project','main','goal','human','Codex','v1','active',1),
                 ('other','project','main','another','human','Codex','v1','active',1);"
    ).unwrap();
    let mut members = Vec::new();
    for (n, task, agent) in [(1, "winner", "Codex"), (2, "other-task", "Claude Code")] {
        let branch = format!("race/123456/{n}-model");
        let key = format!("race:{RACE}:{n}-model");
        let tree = format!("wt-race-123456-{n}");
        let path = PathBuf::from("unmaterialized").join(&tree);
        let spec = json!({
            "raceId": RACE, "providerInstance": agent, "modelId": "model", "planOnly": false,
            "budgetScopeKey": key, "budgetLimitNano": "100", "objective": "goal"
        });
        db.execute(
            "INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
             VALUES (?1,'r','contestant',?2,?3,?4,'[\"worktree:read\",\"worktree:write\"]','ready',2,2)",
             params![task,agent,branch,spec.to_string()],
        ).unwrap();
        db.execute(
            "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,quarantined,created_at)
             VALUES (?1,'r',?2,'repo',?3,?4,'base',0,2)",
            params![tree,task,path.to_str().unwrap(),branch],
        ).unwrap();
        members.push(RaceContestant {
            task_id: task.into(),
            provider_instance: agent.into(),
            provider_default: false,
            model_id: "model".into(),
            branch,
            worktree_path: path,
            budget_scope_key: key,
            budget_limit_nano: "100".into(),
        });
    }
    db.execute(
        "INSERT INTO races(race_id,run_id,objective,contestants_json,created_at) VALUES (?1,'r','goal',?2,2)",
        params![RACE,serde_json::to_string(&members).unwrap()],
    ).unwrap();
    db.execute_batch(
        "UPDATE tasks SET state='completed',attempt_count=1 WHERE id='winner';
         INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,outcome,settled_at,created_at)
          VALUES ('d','winner',1,'Codex','local','wt','grant','settled','succeeded',9,3);
         INSERT INTO grants(id,run_id,dispatch_id,resource_version,actions_json,labels_json,destinations_json,expires_at,created_at)
          VALUES ('grant','r','d','v1','[\"worktree:read\",\"worktree:write\"]','[]','[]',80,3);"
    ).unwrap();
    members
}

fn unchanged(store: &OrchestrationStore) {
    let n: i64 = store.conn.query_row(
        "SELECT (SELECT COUNT(*) FROM races WHERE winner_task_id IS NOT NULL OR settled_at IS NOT NULL)
              + (SELECT COUNT(*) FROM events WHERE event_type='race.winner_selected')",
        [], |r| r.get(0)
    ).unwrap();
    assert_eq!(n, 0);
}

fn rejected(sql: &str) {
    let (mut store, members) = fixture();
    store.conn.execute_batch(sql).unwrap();
    assert!(
        select_race_winner(&mut store, RACE, "winner", &members, 10).is_err(),
        "{sql}"
    );
    unchanged(&store);
}

#[test]
fn r2581_no_old_success_substitution_or_unreleased_attempt() {
    for sql in [
        "UPDATE tasks SET attempt_count=2 WHERE id='winner'",
        "UPDATE tasks SET active_dispatch_id='d' WHERE id='winner'",
        "UPDATE dispatches SET slot_held=1",
        "UPDATE dispatches SET settled_at=NULL",
        "UPDATE dispatches SET fenced_at=7",
        "UPDATE dispatches SET agent_id='other'",
        "UPDATE grants SET run_id='other'",
        "UPDATE grants SET revoked_at=6",
        "UPDATE grants SET expires_at=9",
        "UPDATE grants SET expires_at='unknown'",
        "UPDATE dispatches SET settled_at='unknown'",
        "INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,outcome,settled_at,created_at)
          VALUES ('newer','winner',2,'Codex','local','wt2','grant2','settled','failed',10,9)",
    ] {
        rejected(sql);
    }
}

#[test]
fn r2582_binds_the_roster_including_each_losing_checkout() {
    for sql in [
        "UPDATE runs SET state='archived'",
        "UPDATE tasks SET run_id='other' WHERE id='winner'",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.raceId','wrong') WHERE id='other-task'",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.modelId','alias') WHERE id='winner'",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.budgetScopeKey','another') WHERE id='winner'",
        "UPDATE worktrees SET branch='detached' WHERE task_id='winner'",
        "UPDATE worktrees SET owner_dispatch_id='another' WHERE task_id='winner'",
        "UPDATE worktrees SET quarantined=1 WHERE task_id='winner'",
        "UPDATE worktrees SET worktree_path='other' WHERE task_id='other-task'",
        "UPDATE worktrees SET base_commit='split' WHERE task_id='other-task'",
        "UPDATE races SET contestants_json=json_remove(contestants_json,'$[1]')",
        "UPDATE tasks SET role='coordinator' WHERE id='winner'",
    ] {
        rejected(sql);
    }
    let (mut store, mut members) = fixture();
    store
        .conn
        .execute_batch("UPDATE races SET settled_at=6")
        .unwrap();
    assert!(select_race_winner(&mut store, RACE, "winner", &members, 10).is_err());
    let before: i64 = store
        .conn
        .query_row(
            "SELECT settled_at FROM races WHERE winner_task_id IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(before, 6);
    store
        .conn
        .execute_batch("UPDATE races SET settled_at=NULL")
        .unwrap();
    members[1].worktree_path = "wrong-directory".into();
    assert!(select_race_winner(&mut store, RACE, "winner", &members, 10).is_err());
    unchanged(&store);
}

fn effect(state: &str) -> String {
    format!("INSERT INTO effects(operation_id,run_id,task_id,dispatch_id,request_id,kind,target_ref,state,created_at,updated_at)
          VALUES ('op','r','winner','d','req','write','target','{state}',5,6)")
}

#[test]
fn r2583_only_final_effects_from_the_same_lineage() {
    for state in ["prepared", "dispatched", "unknown", "unexpected"] {
        rejected(&effect(state));
    }
    for sql in [
        "UPDATE effects SET run_id='other'",
        "UPDATE effects SET task_id='other-task'",
        "UPDATE effects SET dispatch_id='bad'",
    ] {
        rejected(&format!("{};{sql}", effect("confirmed")));
    }
    for state in ["failed", "confirmed"] {
        let (mut store, members) = fixture();
        store.conn.execute_batch(&effect(state)).unwrap();
        // Grant lifetime ended after settlement. Historical selection confers no new grant.
        let receipt = select_race_winner(&mut store, RACE, "winner", &members, 100).unwrap();
        assert_eq!(receipt.winner_dispatch_id, "d");
        assert!(select_race_winner(&mut store, RACE, "winner", &members, 101).is_err());
    }
}

#[test]
fn r2584_event_failure_does_not_settle_a_race() {
    rejected("CREATE TRIGGER reject_winner BEFORE INSERT ON events WHEN NEW.event_type='race.winner_selected'
       BEGIN SELECT RAISE(ABORT,'event unavailable'); END;");
}

#[test]
fn r2585_choice_must_match_the_latest_projection_and_original_generation() {
    let (mut store, _) = fixture();
    let mut rows = json!([
        {"runId":"r","id":"winner","openRaceId":RACE,"state":"completed"},
        {"runId":"other","id":"winner","openRaceId":RACE,"state":"completed","raceDispatchId":"stale"},
        {"runId":"r","id":"other-task","openRaceId":RACE,"state":"ready"}
    ]);
    selection::project(&store, &mut rows);
    assert_eq!(rows[0]["raceDispatchId"], "d");
    assert!(rows[1].get("raceDispatchId").is_none());
    assert!(rows[2].get("raceDispatchId").is_none());
    let decision = json!({"runId":"r","expectedDispatchId":"d","generation":"g"});
    for key in ["runId", "expectedDispatchId", "generation"] {
        for missing in [true, false] {
            let mut stale = decision.clone();
            if missing {
                stale.as_object_mut().unwrap().remove(key);
            } else {
                stale[key] = json!("replaced");
            }
            let error =
                selection::select(&mut store, RACE, "winner", None, Some(&stale), 10).unwrap_err();
            assert_eq!(error.code, ErrorCode::PreviewStale);
            unchanged(&store);
        }
    }
    store
        .conn
        .execute_batch("UPDATE worktrees SET owner_dispatch_id='d' WHERE task_id='winner'")
        .unwrap();
    let receipt = selection::select(&mut store, RACE, "winner", None, Some(&decision), 10).unwrap();
    assert_eq!(receipt.winner_dispatch_id, "d");
    let event: String = store
        .conn
        .query_row(
            "SELECT projection_json FROM events WHERE event_type='race.winner_selected'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let event: Value = serde_json::from_str(&event).unwrap();
    assert_eq!(event["preservedLosingWorktreeCount"], 0);
    assert!(event.get("preservedLosingWorktrees").is_none());
    selection::project(&store, &mut rows);
    assert!(rows[0].get("raceDispatchId").is_none());
}

#[test]
fn r2585_current_grant_and_effect_changes_remove_offer_before_publication() {
    for sql in [
        effect("prepared"),
        "UPDATE grants SET revoked_at=8".to_string(),
        "UPDATE worktrees SET quarantined=1 WHERE task_id='winner'".to_string(),
    ] {
        let (store, _) = fixture();
        let mut rows = json!([{"runId":"r","id":"winner","openRaceId":RACE,"state":"completed"}]);
        selection::project(&store, &mut rows);
        assert_eq!(rows[0]["raceDispatchId"], "d");
        store.conn.execute_batch(&sql).unwrap();
        selection::project(&store, &mut rows);
        assert!(rows[0].get("raceDispatchId").is_none());
        unchanged(&store);
    }
}

#[path = "race_history_tests.rs"]
mod history;

#[path = "race_projection_tests.rs"]
mod projection;

#[test]
fn r2585_private_owner_and_vault_access_apply_before_cached_results() {
    use crate::orchestration::{
        contract::{AuthenticatedPrincipal, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest},
        service::OrchestrationService,
        store::now_ms,
    };
    let service = OrchestrationService::open_in_memory("g").unwrap();
    let main = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let detached = AuthenticatedPrincipal::desktop_human("other", now_ms());
    let mut device = main.clone();
    device.device_id = Some("second".into());
    let request = OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: "replay".into(),
        command: "race.select".into(),
        params: json!({"raceId":RACE,"winnerTaskId":"winner"}),
    };
    let private = PathBuf::from("unmaterialized").join("wt-race-123456-2");
    let receipt = json!({"raceId":RACE,"winnerTaskId":"winner","winnerDispatchId":"d","preservedLosingWorktrees":[private]});
    service
        .commit(|store| {
            let members = seed(store);
            select_race_winner(store, RACE, "winner", &members, 10)?;
            store.conn.execute(
                "UPDATE events SET projection_json=json_set(projection_json,'$.preservedLosingWorktreeCount',1)
                 WHERE event_type='race.winner_selected'",
                [],
            ).unwrap();
            for actor in [&main, &detached] {
                let key = format!("{}:{}", actor.channel, actor.subject);
                store.idempotency_check(
                    &key,
                    &request.command,
                    &request.request_id,
                    &request.params,
                    now_ms(),
                )?;
                store.idempotency_commit(
                    &key,
                    &request.command,
                    &request.request_id,
                    RACE,
                    &receipt,
                )?;
            }
            Ok(())
        })
        .unwrap();
    let advertised = |label| {
        service
            .subscribe(label)
            .unwrap()
            .capabilities
            .iter()
            .any(|cap| cap == "race.select")
    };
    assert!(advertised("main"));
    assert!(!advertised("other"));
    for actor in [&detached, &device] {
        let denied = service.execute(actor, request.clone());
        assert!(denied.result.is_none());
        assert_eq!(denied.error.unwrap().code, ErrorCode::Unauthorized);
    }
    assert_eq!(
        service.execute(&main, request.clone()).result,
        Some(receipt)
    );
    service.on_vault_locked(now_ms()).unwrap();
    assert!(!advertised("main"));
    assert!(service.execute(&main, request).result.is_none());
}
