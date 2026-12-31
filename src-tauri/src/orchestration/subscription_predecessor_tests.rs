//! Use the actual funded rollover, mandatory account reservation and
//! receipt verification. Store-level dates keep the tests deterministic.
use super::*;
use crate::orchestration::{
    budget_cycles::restricted::{Funding, Member},
    contract::AuthenticatedPrincipal,
};

const PREVIOUS: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

// The run must acquire its initial restriction before the billable
// dispatch exists. Installing a policy after an uncovered actor would
// require recovery, even after a confirmed process exit.
pub(super) fn first_cycle(
    s: &mut OrchestrationStore,
    identity: Identity,
    participant: &Value,
    end: i64,
) -> Result<(String, String), OrchestrationError> {
    let (run, _) = s
        .create_run(
            "desktop-human",
            &CreateRunParams {
                project_id: "project".into(),
                base_ref: "main".into(),
                objective: "fixture".into(),
                lead_agent: "Claude Code".into(),
                policy_ref: None,
            },
            100,
        )
        .unwrap();
    let scope = format!("run:{run}");
    s.set_budget_policy(&scope, 200, Some(102), 101)?;
    s.set_budget_policy(SCOPE, 100, Some(200), 101)?;
    let operation = issue_test_limit(s, &run, identity.clone(), participant, end, 101, "250")?;
    s.pin_login_witness(&identity, &"a".repeat(64), 101)?;
    let member = Member::bind(s, &identity, &run, end, "250", &operation)?;
    let previous = Funding::new(
        s,
        PREVIOUS.into(),
        &scope,
        102,
        200,
        "200".into(),
        vec![member],
    );
    let owner = AuthenticatedPrincipal::desktop_human("main", 103);
    s.renew_funded_cycle(&owner, &scope, 102, 200, 200, 103, None, Some(&previous))?;
    previous.record(s, &scope, 103)?;

    // Seed the historical dispatch only. Both holds and their pairing,
    // reconciliation and subsequent authorizations use the real ledger.
    let task = s.create_task(&CreateTaskParams {
        run_id: run.clone(), title:"fixture".into(), agent_id:"Claude Code".into(),
        parent_task_id:None, depends_on:vec![], branch:None,
        spec:json!({"estimatedTurnNano":"20","turnMode":"strict","accountScope":"verified-a"}),
        requested_scope:vec!["worktree:read".into()],
    }, 103).unwrap().0;
    let dispatch = "dispatch-first";
    let cap = build_budget_scope_key("verified-a", "claude-code", "local", &run, Some(end));
    s.reserve_budget_turn(&cap, dispatch, "turn-1", Some(20), true, 104)?;
    assert_eq!(s.query_budget_status(&cap)?.reserved_nano, "20");
    with_test_claim(dispatch, identity.clone(), "a".repeat(64), || {
        s.reserve_budget_turn(&scope, dispatch, "turn-1", Some(20), true, 104)
    })?;
    s.reserve_budget_turn(SCOPE, dispatch, "turn-1", Some(20), true, 104)?;
    s.conn
        .execute(
            "INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,
           grant_set_id,epoch,state,submission,created_at,fenced_at)
           VALUES(?1,?2,1,'Claude Code','local','wt','grant',1,'fenced','accepted',104,105)",
            params![dispatch, task],
        )
        .unwrap();
    s.conn.execute(
        "UPDATE tasks SET state='failed',active_dispatch_id=?1,attempt_count=1,updated_at=105 WHERE id=?2",
        params![dispatch,task],
    ).unwrap();
    s.bind_billing_identity(dispatch, "claude-code", "session", Some(&identity), 104)?;
    s.conn.execute(
        "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
         VALUES('session-first',?1,'claude-code','fixture','verified-a','session','worktree',104)",
        [dispatch],
    ).unwrap();
    s.record_reservation_request_link(
        dispatch,
        "turn-1",
        Some("turn-1"),
        Some("native"),
        Some("request"),
        104,
    )?;
    s.fence_stopped_actor(dispatch, Some(1), &exit(true), 106)?;
    Ok((run, dispatch.to_owned()))
}

#[test]
fn r771_an_exited_uncovered_dispatch_cannot_be_retroactively_financed() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("generation-a").unwrap();
    let mut scope = String::new();
    let (id, epoch) = seed_with_policy(&mut s, &f, true, "session", false, |_, run| {
        scope = format!("run:{run}")
    });
    s.fence_stopped_actor(&id, Some(epoch), &exit(true), 106)
        .unwrap();
    s.set_budget_policy(&scope, 200, Some(120), 110).unwrap();
    let owner = AuthenticatedPrincipal::desktop_human("main", 121);
    let error = s
        .renew_budget_policy(&owner, &scope, 120, 200, 200, 121)
        .unwrap_err();
    assert_eq!(error.message_key, "orch.error.budgetActorRecoveryRequired");
    assert_eq!(
        s.query_budget_status(&scope).unwrap().reset_at_ms,
        Some(120)
    );
}

fn recheck(d: &Data) -> Value {
    let mut op = begin_read(d);
    op["type"] = json!("recheck");
    op["previousFunding"] = json!(PREVIOUS);
    op
}

fn request(d: &Data, amount: u128) -> Value {
    let mut op = super::amount(d, amount);
    op["type"] = json!("recheck");
    op["previousFunding"] = json!(PREVIOUS);
    op
}

fn compare_only(d: &Data) -> Value {
    done(d, read(d, recheck(d)).unwrap()).unwrap()
}

#[test]
fn r771_sole_original_payer_can_fund_one_more_period_without_renewing_the_personal_cap() {
    for turns in [1, 2] {
        let (d, cap) = seed_paid(turns, true);
        let before = status(&d);
        assert_eq!(before["restrictedFunding"]["review"], PREVIOUS);
        let view = compare_only(&d);
        assert_eq!(view["previousFunding"], PREVIOUS);
        assert_eq!(view["allCurrent"], true);
        assert_eq!(view["accounts"].as_array().unwrap().len(), 1);
        assert_eq!(view["accounts"][0]["state"], "current");
        assert_eq!(view["turns"], turns);
        assert_eq!(status(&d), before);
        let max = (250 - turns * 10) as u128;
        assert!(inspect(&d, request(&d, max + 1)).is_err());
        assert!(inspect(&d, amount(&d, max)).is_err());
        let preview = inspect(&d, request(&d, max)).unwrap();
        assert_eq!(preview["previousFunding"], PREVIOUS);
        assert_eq!(preview["consents"][0]["type"], "continue");
        assert_eq!(preview["consents"][0]["turns"], turns);
        assert_eq!(preview["consents"][0]["remainingNano"], max.to_string());
        let mut forged = confirm(&preview);
        forged["consents"][0]["turns"] = json!(0);
        assert!(renewal(&d, forged).is_err());
        let mut forged = confirm(&preview);
        forged["previousFunding"] = json!("e".repeat(64));
        assert!(renewal(&d, forged.clone()).is_err());
        forged.as_object_mut().unwrap().remove("previousFunding");
        assert!(renewal(&d, forged).is_err());
        let receipt = activate(&d, &preview);
        assert_eq!(receipt["previousFunding"], PREVIOUS);
        assert_eq!(
            receipt["budget"]["historicalSettledNano"],
            (10 * turns).to_string()
        );
        assert_eq!(
            receipt["budget"]["closedPeriods"].as_array().unwrap().len(),
            2
        );
        assert_ne!(receipt["budget"]["restrictedFunding"]["review"], PREVIOUS);
        let mut s = d.owner.store_guard().unwrap();
        let current = s.query_budget_status(&cap).unwrap();
        assert_eq!(current.limit_nano, "250");
        assert_eq!(current.settled_nano, (10 * turns).to_string());
        reserve(
            &mut s,
            &d.scope,
            &cap,
            "next-turn",
            account(&d),
            &"a".repeat(64),
            max,
        )
        .unwrap();
        assert_eq!(
            s.query_budget_status(&cap).unwrap().total_committed_nano,
            "250"
        );
    }
}

#[test]
fn r771_wrong_prior_plain_renewal_or_incomplete_original_approval_cannot_admit_a_single_account() {
    let (d, _) = seed_paid(1, true);
    let initial = status(&d);
    let ordinary = read(&d, begin_read(&d)).unwrap();
    assert_eq!(ordinary["status"], "absent");
    let mut changed = request(&d, 50);
    changed["previousFunding"] = json!("a".repeat(64));
    assert!(inspect(&d, changed).is_err());
    let decode = |operation: Value| {
        serde_json::from_value::<crate::orchestration::billing_receipts::entitlement::Request>(
            json!({"generation":"generation-a","action":{"type":"restrictedRenewal","operation":operation}}),
        )
    };
    assert!(decode(request(&d, 1)).is_ok());
    for invalid in [Value::Null, json!([]), json!({})] {
        let mut wrong = request(&d, 1);
        wrong["previousFunding"] = invalid;
        assert!(decode(wrong).is_err());
    }
    for invalid in ["", "ABC", &"C".repeat(64)] {
        let mut wrong = request(&d, 1);
        wrong["previousFunding"] = json!(invalid);
        assert!(renewal(&d, wrong).is_err());
    }
    let preview = inspect(&d, request(&d, 40)).unwrap();
    {
        let s = d.owner.store_guard().unwrap();
        assert_eq!(
            s.conn
                .execute("DELETE FROM audit_log WHERE policy=?1", [DECISION])
                .unwrap(),
            1
        );
    }
    assert!(renewal(&d, confirm(&preview)).is_err());
    assert!(inspect(&d, request(&d, 40)).is_err());
    assert_eq!(status(&d), initial);
    let (other, _) = paid(1);
    assert!(inspect(&other, request(&other, 40)).is_err());
}

#[test]
fn r771_confirmation_rechecks_both_rows_and_does_not_spend_a_missing_or_changed_turn() {
    for actor in [false, true] {
        let (d, cap) = seed_paid(2, true);
        let preview = inspect(&d, request(&d, 200)).unwrap();
        let scope = if actor { &d.scope } else { &cap };
        let s = d.owner.store_guard().unwrap();
        assert_eq!(s.conn.execute(
            "UPDATE budget_reservations SET reserved_nano='21' WHERE scope_key=?1 AND turn_id='turn-2'",
            [scope],
        ).unwrap(),1);
        drop(s);
        assert!(renewal(&d, confirm(&preview)).is_err());
        assert!(renewal(&d, confirm(&preview)).is_err());
        assert_eq!(status(&d)["restrictedFunding"]["review"], PREVIOUS);
    }
}

#[test]
fn r771_cancelled_continuation_keeps_the_expired_run_and_cannot_be_replayed_as_a_multi_account_request()
 {
    let (d, _) = seed_paid(1, true);
    let initial = status(&d);
    let page = renewal(&d, request(&d, 10)).unwrap();
    assert_eq!(page["status"], "scanning");
    assert_eq!(page["turns"], 1);
    assert!(next(&d, &page).is_err());
    let cancel = json!({"type":"cancel","ticket":page["ticket"]});
    assert_eq!(renewal(&d, cancel.clone()).unwrap()["status"], "cancelled");
    assert!(renewal(&d, cancel).is_err());
    assert!(renewal(&d, advance_limit(&page)).is_err());
    assert_eq!(status(&d), initial);
}

#[path = "subscription_repeated_funding_tests.rs"]
mod repeated;

#[path = "subscription_group_continuation_tests.rs"]
mod joint;
