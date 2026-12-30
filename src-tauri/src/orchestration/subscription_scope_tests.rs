use super::*;
use crate::orchestration::{automation_budget, store::snapshot::Directory};

#[path = "subscription_group_tests.rs"]
mod group_tests;
#[path = "subscription_trigger_tests.rs"]
mod trigger_tests;

fn direct(trigger: bool, settle: bool) -> (Data, String) {
    funded(trigger, settle, None)
}

fn funded(trigger: bool, settle: bool, composite: Option<&str>) -> (Data, String) {
    funded_policy(trigger, settle, composite, false)
}

fn funded_policy(
    trigger: bool,
    settle: bool,
    composite: Option<&str>,
    all_runs: bool,
) -> (Data, String) {
    funded_with_account(trigger, settle, composite, all_runs, false)
}

fn funded_with_account(
    trigger: bool,
    settle: bool,
    composite: Option<&str>,
    all_runs: bool,
    extra_exact: bool,
) -> (Data, String) {
    funded_with_period(trigger, settle, composite, all_runs, extra_exact, None)
}

fn funded_with_period(
    trigger: bool,
    settle: bool,
    composite: Option<&str>,
    all_runs: bool,
    extra_exact: bool,
    period_end: Option<i64>,
) -> (Data, String) {
    let f = Fixture::new();
    let folder = tempfile::tempdir().unwrap();
    let profile = folder.path().canonicalize().unwrap().join("profile");
    Directory::create(&profile).unwrap();
    let owner = OrchestrationService::open_persistent(&profile, "generation-a").unwrap();
    let mut scope = String::new();
    let mut run = String::new();
    let dispatch=owner.commit(|s|{
        let (id,epoch)=seed_with_policy(s,&f,true,"session",false,|s,actual|{
            s.conn.execute("UPDATE runs SET coordinator_principal='desktop-human' WHERE id=?1",[actual]).unwrap();
            if trigger{
                run=s.create_run("desktop-human",&CreateRunParams{
                    project_id:"project".into(),base_ref:"main".into(),objective:"schedule".into(),
                    lead_agent:"Claude Code".into(),policy_ref:None,
                },101).unwrap().0;
                let schedule=format!("cron-{run}");
                scope=format!("trigger:{schedule}");
                let cfg=json!({"leadAgent":"Claude Code","templateObjective":"review","baseRef":"main",
                    "estimatedTurnNano":"20","turnMode":"strict","budgetScopeKey":scope,"requiredCredentialKey":null});
                s.conn.execute(
                    "INSERT INTO automation_triggers(id,kind,owner,project_id,timezone,schedule,config_json,enabled,updated_at_ms)
                    VALUES(?1,'cron','desktop-human','project','UTC','* * * * *',?2,1,101)",params![schedule,cfg.to_string()]).unwrap();
                automation_budget::record_binding(s,actual,&schedule,&cfg).unwrap();
            }else{
                run=actual.into();
                scope=match composite{
                    Some(name)=>build_budget_scope_key(name,"claude-code","local",if all_runs{"*"}else{actual},Some(200)),
                    None=>format!("run:{run}"),
                };
            }
            s.set_budget_policy(&scope,100,Some(200),101).unwrap();
            if extra_exact {
                assert_eq!(scope,format!("run:{actual}"));
                let account=build_budget_scope_key("verified-a","claude-code","local",actual,Some(200));
                s.set_budget_policy(&account,50000,Some(200),101).unwrap();
            }
        });
        s.fence_stopped_actor(&id,Some(epoch),&exit(true),106)?;
        Ok(id)
    }).unwrap();
    assert_eq!(
        owner
            .store_guard()
            .unwrap()
            .query_budget_status(&scope)
            .unwrap()
            .unknown_nano,
        "20"
    );
    let previous = report(&f, &dispatch);
    let mut next = previous.clone();
    next["cycleStartMs"] = json!(200);
    next["cycleEndMs"] = json!(period_end.unwrap_or_else(|| now_ms() + 600000));
    next["observedAtMs"] = json!(230);
    next["issuedAtMs"] = json!(231);
    next["reportId"] = json!("following");
    if settle {
        invoice(&owner, &f, &dispatch, 1, 7);
    }
    let d = Data {
        f,
        owner,
        run,
        scope,
        previous,
        next,
        _folder: folder,
    };
    d.pair();
    (d, dispatch)
}

fn decision(d: &Data) -> Value {
    let mut p = d.params();
    p.as_object_mut().unwrap().remove("inheritComposite");
    p
}

#[test]
fn r250_run_and_cron_require_real_signed_turns_without_implicit_composite_inheritance() {
    for trigger in [false, true] {
        let (d, id) = direct(trigger, false);
        assert!(d.offer()["boundary"].is_null());
        invoice(&d.owner, &d.f, &id, 1, 7);
        let p = decision(&d);
        assert!(!d.send("detached", "budget.set", p.clone()).ok);
        let mut inherit = p.clone();
        inherit["inheritComposite"] = json!(true);
        assert!(!d.send("main", "budget.set", inherit).ok);
        d.original();
        let closed = d.send("main", "budget.set", p.clone());
        assert!(closed.ok, "{closed:?}");
        let body = closed.result.unwrap();
        assert_eq!(
            body["subscriptionBoundaryReview"],
            p["subscriptionBoundary"]["review"]
        );
        assert_eq!(body["resetAtMs"], d.next["cycleEndMs"]);
        assert_eq!(body["historicalSettledNano"], "10");
        assert_eq!(body["limitNano"], "49");
        assert!(!d.send("main", "budget.set", p).ok);
    }
}

#[test]
fn r250_run_dates_reject_unsigned_other_plans_sessions_and_unrelated_turns() {
    let (d, id) = direct(false, false);
    let mut raw = d.f.invoice(&id);
    raw["subscription"] = json!({"planId":"other","coveredNano":"7"});
    raw["totalNano"] = json!("10");
    d.owner
        .store_guard()
        .unwrap()
        .import_statement(
            &AuthenticatedPrincipal::desktop_human("main", 110),
            &json!({"statement":d.f.sign(trust::INVOICE_DOMAIN,&raw)}),
            false,
            110,
        )
        .unwrap();
    assert!(d.offer()["boundary"].is_null());
    d.original();
    let (d, _) = direct(false, true);
    assert!(d.offer()["boundary"].is_object());
    d.owner
        .store_guard()
        .unwrap()
        .reserve_budget_turn(&d.scope, "unattributed", "turn-1", Some(10), true, 118)
        .unwrap();
    assert!(d.offer()["boundary"].is_null());
    d.original();
    let (d, id) = direct(false, true);
    let request = decision(&d);
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE sessions SET native_session_ref='changed' WHERE dispatch_id=?1",
            [&id],
        )
        .unwrap();
    assert!(!d.send("main", "budget.set", request).ok);
    d.original();
}

#[test]
fn r250_changed_trigger_owner_occurrence_or_configuration_cannot_reuse_renewal() {
    for update in [
        "UPDATE automation_triggers SET enabled=0",
        "UPDATE automation_triggers SET schedule='0 1 * * *'",
        "UPDATE automation_triggers SET owner='other'",
        "UPDATE automation_run_budgets SET trigger_id='other'",
        "UPDATE automation_run_budgets SET scope_key='run:other'",
        "UPDATE dispatches SET environment_id='other'",
        "UPDATE runs SET project_id='other' WHERE objective='schedule'",
    ] {
        let (d, _) = direct(true, true);
        let p = decision(&d);
        d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute(update, [])
            .unwrap();
        assert!(!d.send("main", "budget.set", p).ok, "{update}");
        d.original();
    }
}

#[test]
fn r250_equal_net_invoice_correction_requires_new_signed_dates_and_manual_confirmation() {
    let (d, id) = direct(false, true);
    let p = decision(&d);
    invoice(&d.owner, &d.f, &id, 2, 7);
    let fresh = decision(&d);
    assert_ne!(
        p["subscriptionBoundary"]["review"],
        fresh["subscriptionBoundary"]["review"]
    );
    assert!(!d.send("main", "budget.set", p).ok);
    d.original();
    assert!(d.send("main", "budget.set", fresh).ok);
}

#[test]
fn r250_signed_dates_do_not_restrict_manual_renewal_or_grant_access_to_another_owner() {
    let (d, _) = direct(false, true);
    let p = decision(&d);
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute("UPDATE runs SET coordinator_principal='other'", [])
        .unwrap();
    assert!(!d.send("main", "budget.set", p).ok);
    d.original();
    let (d, _) = direct(false, true);
    let mut p = decision(&d);
    p.as_object_mut().unwrap().remove("subscriptionBoundary");
    p["resetAtMs"] = json!(now_ms() + 99999);
    let result = d.send("main", "budget.set", p);
    assert!(result.ok, "{result:?}");
    assert!(
        result
            .result
            .unwrap()
            .get("subscriptionBoundaryReview")
            .is_none()
    );
}
