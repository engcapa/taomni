//! Exercise the production owner, scheduler, settlement and receipt paths.
//! No worker process, permission change or real provider runs here.
use super::*;
use crate::orchestration::{
    actor_io::ProcessExitProof, adapters::LivenessState, delegate_plan::subplan::unused::retire,
};

fn exit() -> ProcessExitProof {
    ProcessExitProof {
        pid: Some(70321),
        confirmed_exited: true,
        exit_code: Some(0),
        liveness: LivenessState::ExitedReclaimed,
    }
}

fn settle(f: &Fixture, d: &ClaimedDispatch, success: bool, proof: ProcessExitProof) {
    reported(f, d, success);
    f.owner
        .commit(|s| {
            let at = now_ms();
            let (_, seq) = s.confirm_stop(&d.dispatch_id, at)?;
            retire(s, d, &proof, seq, at)
        })
        .unwrap();
}

fn charged(limit: &str, cost: u128) -> (Fixture, ClaimedDispatch) {
    let f = setup("Codex", limit);
    f.accept();
    let branch = claim(&f.owner);
    charge(&f, &branch, cost);
    (f, branch)
}

fn closed(limit: &str, cost: u128) -> (Fixture, ClaimedDispatch) {
    let (f, d) = charged(limit, cost);
    settle(&f, &d, true, exit());
    (f, d)
}

fn approval(f: &Fixture) -> Value {
    let mut op = accept(f);
    op["spec"]["delegateUnder"]["reviewedUnusedAssignments"] = json!(true);
    op
}

#[test]
fn r1441_an_unused_assignment_retires_once_and_the_new_owner_grant_is_independent() {
    let (f, d) = closed("254", 14);
    let view = roster(&f, "main");
    assert!(roster(&f, "side").is_null());
    assert_eq!(view["committedNano"], "94", "{view}");
    assert_eq!(
        view["siblings"],
        json!([{
            "taskId":d.task_id,"state":"completed","settledNano":"14",
            "leaf":null,"unusedAssignment":true
        }])
    );
    for private in [
        &d.dispatch_id[..],
        "private-evidence",
        "delegated-private-session",
        "delegate.assignment.v1",
    ] {
        assert!(!view.to_string().contains(private));
    }
    let request = approval(&f);
    let result = call(&f.owner, "main", "task.create", request.clone());
    assert!(result.ok, "{:?}", result.error);
    assert!(!call(&f.owner, "main", "task.create", request).ok);
    assert_eq!(f.reserve(), "160");
    let (_, stale) = f.tokens(&d);
    assert!(!f.invoke(&stale, true, 'b', leaf(&d)).ok);
    let next = claim(&f.owner);
    let (_, lease) = f.tokens(&next);
    assert!(f.invoke(&lease, true, 'c', leaf(&next)).ok);
    assert_eq!(f.reserve(), "240");
}

#[test]
fn r1441_unused_slots_cannot_hide_a_missing_nano_or_invent_a_second_debit() {
    for (limit, cost, visible) in [("253", 14, false), ("254", 14, true), ("240", 0, true)] {
        let (f, _) = closed(limit, cost);
        let view = roster(&f, "main");
        assert_eq!(!view.is_null(), visible, "{view}");
        if visible {
            assert_eq!(view["siblings"][0]["settledNano"], cost.to_string());
            assert_eq!(view["committedNano"], (80 + cost).to_string());
        }
    }
}

#[test]
fn r1441_declaring_a_missing_child_or_acknowledging_a_pair_cannot_replace_owner_consent() {
    let (f, _) = closed("640", 14);
    for case in 0..7 {
        let mut request = approval(&f);
        let op = &mut request["spec"]["delegateUnder"];
        match case {
            0 => {
                op.as_object_mut()
                    .unwrap()
                    .remove("reviewedUnusedAssignments");
            }
            1 => op["reviewedSettlements"] = json!(false),
            2 => op["reviewedClosedBranches"] = json!(true),
            3 => op["review"]["siblings"][0]["unusedAssignment"] = json!(false),
            4 => op["reviewedUnusedAssignments"] = json!("true"),
            5 => op["review"]["siblings"][0]["settledNano"] = json!("0"),
            _ => {
                op["review"]["siblings"][0]["leaf"] = json!({"state":"completed","settledNano":"0"})
            }
        }
        assert!(!call(&f.owner, "main", "task.create", request).ok);
        assert_eq!(f.reserve(), "80");
    }
    let good = approval(&f);
    assert!(!call(&f.owner, "side", "task.create", good.clone()).ok);
    assert!(call(&f.owner, "main", "task.create", good).ok);
}

#[test]
fn r1441_only_a_confirmed_original_process_exit_with_a_successful_initial_charge_can_close_unused()
{
    for case in 0..8 {
        let f = setup("Codex", "640");
        f.accept();
        let mut d = claim(&f.owner);
        let mut proof = exit();
        if case != 7 {
            charge(&f, &d, 10);
        }
        match case {
            0 => proof.pid = None,
            1 => proof.confirmed_exited = false,
            2 => proof.liveness = LivenessState::Unverifiable,
            3 => d.resumed = true,
            4 => d.epoch = 2,
            5 => d.run_id = "unrelated".to_string(),
            _ => {}
        }
        settle(&f, &d, case != 6, proof);
        assert!(roster(&f, "main").is_null(), "{case}");
    }
}

#[test]
fn r1441_missing_overwritten_or_duplicate_receipts_never_downgrade_to_an_empty_slot() {
    for mutation in [
        "DELETE FROM settings WHERE key LIKE 'delegate.assignment.v1.%'",
        "UPDATE settings SET updated_at=0 WHERE key LIKE 'delegate.assignment.v1.%'",
        "DELETE FROM audit_log WHERE policy='delegate.assignment.v1'",
        "UPDATE audit_log SET decision='assigned' WHERE policy='delegate.assignment.v1'",
        "UPDATE audit_log SET actor='desktop:main' WHERE policy='delegate.assignment.v1'",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE policy='delegate.assignment.v1'",
        "UPDATE events SET seq=seq+1000 WHERE event_type='dispatch.settled'",
    ] {
        let(f,_)=closed("640",14);
        let prior=approval(&f);
        f.mutate(mutation);
        assert!(roster(&f,"main").is_null(),"{mutation}");
        assert!(!call(&f.owner,"main","task.create",prior).ok);
        assert_eq!(f.reserve(),"80");
    }
}

#[test]
fn r1441_rejecting_the_assignment_write_rolls_back_the_child_and_allows_one_retry() {
    let f = setup("Codex", "640");
    f.accept();
    let d = claim(&f.owner);
    let (_, lease) = f.tokens(&d);
    f.mutate(
        "CREATE TEMP TRIGGER interrupt_assignment BEFORE INSERT ON audit_log
      WHEN NEW.policy='delegate.assignment.v1' BEGIN SELECT RAISE(ABORT,'interrupt');END;",
    );
    assert!(!f.invoke(&lease, true, 'a', leaf(&d)).ok);
    assert_eq!(f.reserve(), "160");
    f.mutate("DROP TRIGGER interrupt_assignment");
    assert!(f.invoke(&lease, true, 'b', leaf(&d)).ok);
    assert_eq!(f.reserve(), "240");
    assert!(!f.invoke(&lease, true, 'c', leaf(&d)).ok);
    let saved = roster(&f, "main");
    assert_eq!(saved["siblings"][0]["leaf"]["state"], "ready");
    f.mutate("DELETE FROM audit_log WHERE policy='delegate.assignment.v1'");
    assert!(roster(&f, "main").is_null());
}

#[test]
fn r1441_a_failed_optional_unused_receipt_keeps_the_stop_without_fabricating_a_review() {
    let (f, d) = charged("640", 10);
    f.mutate(
        "CREATE TEMP TRIGGER prevent_retirement BEFORE INSERT ON audit_log
        WHEN NEW.policy='delegate.assignment.v1' BEGIN SELECT RAISE(ABORT,'interrupt'); END;",
    );
    settle(&f, &d, true, exit());
    assert_eq!(f.reserve(), "80");
    assert!(roster(&f, "main").is_null());
    let owner = f.owner.store_guard().unwrap();
    let valid:bool=owner.conn.query_row(
        "SELECT json_type(value_json,'$.issued')='text' FROM settings WHERE key LIKE 'delegate.assignment.v1.%'",
        [],|r|r.get(0)).unwrap();
    assert!(valid);
}

#[test]
fn r1441_repricing_or_changing_a_receipt_inside_the_final_transaction_invalidates_review() {
    let (f, _) = closed("640", 14);
    let old = approval(&f);
    f.mutate("UPDATE usage_records SET correction_reason='different attribution'");
    let current = approval(&f);
    assert_ne!(old, current);
    assert!(!call(&f.owner, "main", "task.create", old).ok);
    f.mutate(
        "CREATE TEMP TRIGGER change_slot AFTER INSERT ON audit_log
      WHEN NEW.policy='delegate.subCoordinator.v1' BEGIN
      DELETE FROM audit_log WHERE policy='delegate.assignment.v1';END;",
    );
    assert!(!call(&f.owner, "main", "task.create", current.clone()).ok);
    assert_eq!(f.reserve(), "80");
    f.mutate("DROP TRIGGER change_slot");
    assert!(call(&f.owner, "main", "task.create", current).ok);
}
