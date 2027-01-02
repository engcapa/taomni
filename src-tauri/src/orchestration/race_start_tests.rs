//! Wire review and projection only. These tests do not open a repository.
use super::*;

fn root() -> &'static str {
    if cfg!(windows) {
        r"C:\unmaterialized"
    } else {
        "/unmaterialized"
    }
}

fn fixture() -> (OrchestrationStore, Value) {
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    store.conn.execute(
        "INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
         VALUES ('run',?1,'main','compare','human','Codex','v1','active',1)",[root()]).unwrap();
    store.conn.execute(
        "INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
         VALUES ('source','run','task','Codex','work',?1,?2,'ready',2,2)",
        params![json!({"planOnly":false}).to_string(), json!(["worktree:write"]).to_string()]).unwrap();
    (
        store,
        json!({"runId":"run","repoRoot":root(),"baseRef":"main","objective":"compare",
        "models":["Codex","Claude Code"],"perModelBudgetNano":"9007199254740993",
        "generation":"g","sourceTaskId":"source","sourceRevision":"1","humanConfirmed":true}),
    )
}

#[test]
fn r2676_all_models_are_required_and_invalid_amounts_have_no_fallback() {
    let (store, params) = fixture();
    let request = Start::review(&store, &params).unwrap();
    assert_eq!(request.models, ["Codex", "Claude Code"]);
    assert_eq!(request.limit, 9007199254740993);
    for bad in [
        json!(["Codex", false, "Claude Code"]),
        json!(["Codex", "Claude Code", null]),
        json!(["Codex", "codex"]),
        json!(["Codex", " Claude Code"]),
        json!(["Codex", ""]),
        json!(["a", "b", "c", "d"]),
        json!(["a", "b\nc"]),
        json!(["a", "x".repeat(201)]),
    ] {
        let mut input = params.clone();
        input["models"] = bad;
        assert!(Start::review(&store, &input).is_err());
    }
    for amount in [
        json!("0"),
        json!("+1"),
        json!("1.0"),
        json!("01"),
        json!(1),
        json!(null),
        json!("340282366920938463463374607431768211456"),
    ] {
        let mut input = params.clone();
        input["perModelBudgetNano"] = amount;
        assert!(Start::review(&store, &input).is_err());
    }
    assert_eq!(store.watermark_seq().unwrap(), 0);
}

#[test]
fn r2677_owner_fields_are_indivisible_and_cannot_authorize_a_replacement() {
    let (store, params) = fixture();
    for key in [
        "generation",
        "sourceTaskId",
        "sourceRevision",
        "humanConfirmed",
        "baseRef",
        "perModelBudgetNano",
    ] {
        let mut missing = params.clone();
        missing.as_object_mut().unwrap().remove(key);
        assert!(Start::review(&store, &missing).is_err(), "{key}");
    }
    for (key, bad) in [
        ("generation", json!("other")),
        ("repoRoot", json!(format!("{}/child", root()))),
        ("objective", json!("substitute")),
        ("baseRef", json!("HEAD")),
        ("humanConfirmed", json!(false)),
        ("sourceTaskId", json!("another")),
        ("sourceRevision", json!(1)),
        ("sourceRevision", json!("01")),
        ("agent", json!("other")),
    ] {
        let mut input = params.clone();
        input[key] = bad;
        assert!(Start::review(&store, &input).is_err(), "{key}");
    }
    assert_eq!(store.watermark_seq().unwrap(), 0);
}

#[test]
fn r2678_recheck_the_run_revision_scope_and_latest_checkout_before_replay() {
    for change in [
        "UPDATE runs SET state='frozen'",
        "UPDATE runs SET lead_agent='Taomni Built-in'",
        "UPDATE tasks SET revision=revision+1",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.planOnly',1)",
        "UPDATE tasks SET requested_scope_json='[]'",
    ] {
        let (store, params) = fixture();
        assert!(Start::review(&store, &params).is_ok());
        store.conn.execute_batch(change).unwrap();
        assert!(Start::review(&store, &params).is_err(), "{change}");
    }
    let (store, mut params) = fixture();
    store.conn.execute_batch(
        "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,created_at)
         VALUES('w','run','source','project','checkout','work','pin',3)").unwrap();
    assert!(Start::review(&store, &params).is_err());
    params["baseRef"] = json!("pin");
    assert!(Start::review(&store, &params).is_ok());
    store
        .conn
        .execute_batch("UPDATE worktrees SET quarantined=1")
        .unwrap();
    assert!(Start::review(&store, &params).is_err());
    store
        .conn
        .execute_batch("UPDATE worktrees SET quarantined=0,run_id='other'")
        .unwrap();
    assert!(Start::review(&store, &params).is_err());
}

#[test]
fn r2679_legacy_run_inputs_cannot_switch_the_root_or_expand_an_invalid_request() {
    let (store, _) = fixture();
    let mut legacy = json!({"runId":"run","repoRoot":root(),"objective":"alternative",
        "models":["Codex","Claude Code"]});
    let request = Start::review(&store, &legacy).unwrap();
    assert!(request.source.is_none());
    assert_eq!(request.limit, 1_000_000_000);
    for (key, bad) in [
        ("baseRef", json!("--alternate")),
        ("baseRef", json!("other")),
        ("perModelBudgetNano", json!(null)),
        ("humanConfirmed", json!(true)),
    ] {
        let mut input = legacy.clone();
        input[key] = bad;
        assert!(Start::review(&store, &input).is_err());
    }
    legacy["repoRoot"] = json!("relative");
    assert!(Start::review(&store, &legacy).is_err());
}

#[test]
fn r2680_bound_receipt_exposes_the_requested_order_and_limit_without_paths() {
    let (store, params) = fixture();
    let start = Start::review(&store, &params).unwrap();
    let contestants = (0..2)
        .map(|i| RaceContestant {
            task_id: format!("task-{i}"),
            provider_instance: "internal".into(),
            provider_default: true,
            model_id: "normalized".into(),
            branch: "sensitive".into(),
            worktree_path: "private".into(),
            budget_scope_key: "internal".into(),
            budget_limit_nano: start.limit.to_string(),
        })
        .collect();
    let race = CreatedRace {
        race_id: "race".into(),
        run_id: "run".into(),
        contestants,
    };
    assert_eq!(
        start.receipt(&race).unwrap(),
        json!({"raceId":"race","runId":"run","sourceTaskId":"source",
        "sourceRevision":"1","contestants":[
            {"taskId":"task-0","inputModel":"Codex","budgetLimitNano":"9007199254740993"},
            {"taskId":"task-1","inputModel":"Claude Code","budgetLimitNano":"9007199254740993"}]})
    );
    let legacy = Start::review(
        &store,
        &json!({"runId":"run","repoRoot":root(),
        "objective":"compare","models":["Codex","Claude Code"]}),
    )
    .unwrap();
    let stored = serde_json::to_value(&race).unwrap();
    assert_eq!(stored["contestants"][0]["providerDefault"], true);
    let receipt = legacy.receipt(&race).unwrap();
    assert!(receipt["contestants"][0].get("providerDefault").is_none());
    assert_eq!(receipt["contestants"][0]["modelId"], "normalized");
}

#[test]
fn r2680_service_denies_other_actors_and_lock_before_creating_a_checkout() {
    use crate::orchestration::contract::{
        AuthenticatedPrincipal, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
    };
    use crate::orchestration::service::OrchestrationService;
    let service = OrchestrationService::open_in_memory("g").unwrap();
    let request = || OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        command: "race.create".into(),
        request_id: "never-admit".into(),
        params: json!({"models":[false,"Codex","Claude Code"]}),
    };
    let main = AuthenticatedPrincipal::desktop_human("main", 5);
    let mut other = main.clone();
    other.device_id = None;
    for actor in [other, AuthenticatedPrincipal::desktop_human("other", 5)] {
        let reply = service.execute(&actor, request());
        assert_eq!(reply.error.unwrap().code, ErrorCode::Unauthorized);
    }
    assert_eq!(
        service.execute(&main, request()).error.unwrap().code,
        ErrorCode::InvalidInput
    );
    service.on_vault_locked(6).unwrap();
    assert_eq!(
        service.execute(&main, request()).error.unwrap().code,
        ErrorCode::VaultLocked
    );
}
